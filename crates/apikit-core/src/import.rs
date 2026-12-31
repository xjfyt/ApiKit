//! Turn a document into an isolated project preview. Parsing never opens
//! attachments, follows remote references, runs scripts or writes to the store.
mod openapi;
mod postman;
#[cfg(test)]
mod tests;

use crate::{Environment, Project, Request, Row, id, store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ITEMS: usize = 5_000;

#[derive(Serialize, Deserialize)]
struct Package {
    format: String,
    version: u32,
    project: Project,
}

/// Parse an ApiKit v1 package, OpenAPI 3.0/3.1 JSON or Postman v2.1 collection.
/// The caller must show the warnings and save the project only after confirmation.
pub fn parse(input: &str) -> Result<(Project, Vec<String>), String> {
    if input.len() > MAX_BYTES {
        return Err("项目文件超过 16 MiB，请拆分后导入".into());
    }
    let doc: Value = serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("无效的 JSON，检查第 {} 行第 {} 列", e.line(), e.column()))?;
    let mut draft = if doc["format"] == "apikit" {
        unpack(doc)?
    } else if let Some(version) = doc["openapi"].as_str() {
        if !version.starts_with("3.0.") && !version.starts_with("3.1.") {
            return Err("仅支持 OpenAPI 3.0 和 3.1 JSON".into());
        }
        openapi::convert(&doc)?
    } else if doc["item"].is_array() && doc["info"].is_object() {
        postman::convert(&doc)?
    } else {
        return Err("请选择 ApiKit 项目包、OpenAPI 3.0/3.1 或 Postman 2.1 JSON".into());
    };
    if draft.project.requests.is_empty()
        && draft.project.models.is_empty()
        && draft.project.documents.is_empty()
        && draft.project.modules.is_empty()
        && draft.project.datasets.is_empty()
        && draft.project.scenarios.is_empty()
        && draft.project.suites.is_empty()
    {
        draft.warn("项目中没有可导入的接口、模型、文档或测试资源");
    }
    let mut safe = portable(&draft.project);
    if safe != draft.project {
        draft.warn("已移除历史、报告、私密值或文件路径，运行前请检查并重新绑定");
    }
    if safe
        .requests
        .iter()
        .any(|r| r.body_kind == "binary" || r.form.iter().any(|v| v.file))
    {
        draft.warn("包含文件上传，运行前请重新选择本地文件");
    }
    if safe.name.trim().is_empty() {
        safe.name = "导入的项目".into();
    }
    check_size(&safe)?;
    Ok((safe, draft.notes))
}

/// Export only portable definitions. The JSON contains examples and unmarked
/// user fields, so it still needs review before sharing outside the project.
pub fn export(project: &Project) -> Result<String, String> {
    let package = Package {
        format: "apikit".into(),
        version: 1,
        project: portable(project),
    };
    validate(&package.project)?;
    let json = serde_json::to_string_pretty(&package).map_err(|_| "项目序列化失败")?;
    if json.len() > MAX_BYTES {
        return Err("导出超过 16 MiB，请拆分项目后重试".into());
    }
    Ok(json)
}

fn portable(p: &Project) -> Project {
    let mut clean = store::sanitized(p);
    clean.revision = 0;
    clean.history.clear();
    clean.reports.clear();
    for req in &mut clean.requests {
        if req.body_kind.eq_ignore_ascii_case("binary") {
            req.body.clear();
        }
        for row in req.form.iter_mut().filter(|f| f.file) {
            row.value.clear();
        }
    }
    clean
}

fn check_size(p: &Project) -> Result<(), String> {
    if [
        p.requests.len(),
        p.scenarios.len(),
        p.suites.len(),
        p.models.len(),
        p.modules.len(),
        p.documents.len(),
        p.datasets.len(),
        p.model_modules.len(),
        p.folders.len() + p.modules.iter().map(|m| m.folders.len()).sum::<usize>(),
        p.environments.len(),
    ]
    .into_iter()
    .any(|n| n > MAX_ITEMS)
    {
        return Err(format!("项目单类对象超过 {MAX_ITEMS} 个，请拆分后导入"));
    }
    Ok(())
}

fn ids<'a>(
    values: impl Iterator<Item = &'a String>,
    kind: &str,
) -> Result<BTreeSet<&'a String>, String> {
    let mut unique = BTreeSet::new();
    for key in values {
        if key.trim().is_empty() || !unique.insert(key) {
            return Err(format!("{kind} ID 缺失或重复"));
        }
    }
    Ok(unique)
}

/// Validate the resource graph independently of its local or remote project ID.
pub(crate) fn validate(p: &Project) -> Result<(), String> {
    check_size(p)?;
    let requests = ids(p.requests.iter().map(|r| &r.id), "请求")?;
    let modules = ids(p.modules.iter().map(|m| &m.id), "模块")?;
    let datasets = ids(p.datasets.iter().map(|d| &d.id), "数据集")?;
    let envs = ids(p.environments.iter().map(|e| &e.id), "环境")?;
    ids(p.documents.iter().map(|d| &d.id), "文档")?;
    let scenarios = ids(p.scenarios.iter().map(|s| &s.id), "场景")?;
    ids(p.suites.iter().map(|s| &s.id), "测试套件")?;
    if p.requests
        .iter()
        .map(|r| &r.module_id)
        .chain(p.documents.iter().map(|d| &d.module_id))
        .chain(p.model_modules.values())
        .any(|id| !id.is_empty() && !modules.contains(id))
    {
        return Err("项目资源引用了不存在的模块".into());
    }
    if p.model_modules
        .keys()
        .any(|key| !p.models.contains_key(key))
    {
        return Err("模块归属表引用了不存在的数据模型".into());
    }
    let mut total_steps = 0;
    for s in &p.scenarios {
        if !s.dataset_id.is_empty() && !datasets.contains(&s.dataset_id) {
            return Err("场景引用了不存在的数据集".into());
        }
        total_steps += s.steps.len();
        if total_steps > 100_000 {
            return Err("项目引用超过 100,000 步，请拆分".into());
        }
        if s.steps.iter().any(|r| !requests.contains(r)) {
            return Err("场景引用了不存在的接口，请先修复源项目".into());
        }
        crate::runner::validate_options(s)?;
    }
    let mut names = BTreeSet::new();
    for suite in &p.suites {
        let name = suite.name.trim();
        if name.is_empty() || !names.insert(name) {
            return Err("测试套件名称不能为空或重复".into());
        }
        if suite.scene_ids.len() > 100 {
            return Err("单个测试套件最多包含 100 个场景".into());
        }
        let mut seen = BTreeSet::new();
        for key in &suite.scene_ids {
            if !scenarios.contains(key) {
                return Err("测试套件引用了不存在的场景".into());
            }
            if !seen.insert(key) {
                return Err("测试套件不能重复引用同一场景".into());
            }
        }
    }
    if !p.active_env.is_empty() && !envs.contains(&p.active_env) {
        return Err("项目引用了不存在的活动环境".into());
    }
    Ok(())
}

fn unpack(doc: Value) -> Result<Draft, String> {
    if doc["version"] != 1 {
        return Err("当前仅支持 ApiKit 项目包 v1".into());
    }
    if !doc["project"]["requests"].is_array() || !doc["project"]["name"].is_string() {
        return Err("项目包缺少项目名称或请求列表".into());
    }
    let mut p = serde_json::from_value::<Package>(doc)
        .map_err(|_| "项目包字段类型不正确")?
        .project;
    validate(&p)?;
    p.id = id();
    // Rebuild the reference graph for the copy. The default module has an
    // empty ID, and model names stay stable for local JSON Schema $refs.
    let modules = rekey(p.modules.iter_mut().map(|m| &mut m.id));
    let datasets = rekey(p.datasets.iter_mut().map(|d| &mut d.id));
    let requests = rekey(p.requests.iter_mut().map(|r| &mut r.id));
    let scenes = rekey(p.scenarios.iter_mut().map(|s| &mut s.id));
    for owner in p
        .requests
        .iter_mut()
        .map(|r| &mut r.module_id)
        .chain(p.documents.iter_mut().map(|d| &mut d.module_id))
        .chain(p.model_modules.values_mut())
    {
        if !owner.is_empty() {
            *owner = modules.get(owner).ok_or("模块引用缺失")?.clone();
        }
    }
    for doc in &mut p.documents {
        doc.id = id();
    }
    for s in &mut p.scenarios {
        if !s.dataset_id.is_empty() {
            s.dataset_id = datasets.get(&s.dataset_id).ok_or("数据集引用缺失")?.clone();
        }
        for r in &mut s.steps {
            *r = requests.get(r).ok_or("接口引用缺失")?.clone();
        }
    }
    for suite in &mut p.suites {
        suite.id = id();
        for scene in &mut suite.scene_ids {
            *scene = scenes.get(scene).ok_or("场景引用缺失")?.clone();
        }
    }
    let old_active = std::mem::take(&mut p.active_env);
    for e in &mut p.environments {
        let active = e.id == old_active;
        e.id = id();
        if active {
            p.active_env = e.id.clone();
        }
    }
    Ok(Draft {
        project: p,
        ..Default::default()
    })
}

fn rekey<'a>(values: impl Iterator<Item = &'a mut String>) -> BTreeMap<String, String> {
    values
        .map(|key| (std::mem::replace(key, id()), key.clone()))
        .collect()
}

#[derive(Default)]
struct Draft {
    project: Project,
    notes: Vec<String>,
    bytes: usize,
    folders: BTreeSet<String>,
}

impl Draft {
    fn new(name: &str) -> Self {
        Self {
            project: Project {
                id: id(),
                name: name.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }
    // Use fixed wording only. A source document can contain credentials and
    // repeated warnings from inherited settings would hide actionable issues.
    fn warn(&mut self, message: &'static str) {
        if !self.notes.iter().any(|note| note == message) {
            self.notes.push(message.into());
        }
    }
    fn environment(&mut self, name: &str, vars: Vec<Row>) {
        let env = Environment {
            id: id(),
            name: name.into(),
            vars,
        };
        if self.project.active_env.is_empty() {
            self.project.active_env = env.id.clone();
        }
        self.project.environments.push(env);
    }
    fn push(&mut self, mut r: Request) -> Result<(), String> {
        if self.project.requests.len() >= MAX_ITEMS {
            return Err(format!("接口数量超过 {MAX_ITEMS} 个，请拆分后导入"));
        }
        if r.name.is_empty() {
            r.name = format!("请求 {}", self.project.requests.len() + 1);
        }
        if !r.folder.is_empty() && self.folders.insert(r.folder.clone()) {
            self.project.folders.push(r.folder.clone());
        }
        self.bytes += serde_json::to_vec(&r).map_err(|_| "请求解析失败")?.len();
        if self.bytes > MAX_BYTES * 2 {
            return Err("引用展开后数据量过大，请拆分导入".into());
        }
        self.project.requests.push(r);
        Ok(())
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn literal(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn append_query(url: &mut String, key: &str, value: &str) {
    let pair = url::form_urlencoded::Serializer::new(String::new())
        .append_pair(key, value)
        .finish();
    url.push(if url.contains('?') { '&' } else { '?' });
    url.push_str(&pair);
}
