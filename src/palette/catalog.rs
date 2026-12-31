use super::{
    Page, Scope, commands,
    matching::{private_value, safe_path},
};
use crate::{automation, ui::A, workbench::Work};
use apikit_core::{Project, Request};
use indexmap::IndexSet;
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
pub(super) enum Target {
    Tab(usize),
    Request(usize),
    Project(String),
    Module(String),
    Folder(String, String),
    Resource(Page),
    Test(Test),
    Setting(usize),
    Command(usize),
}

#[derive(Clone)]
pub(super) enum Test {
    Scene(String),
    Suite(String),
    Dataset(String),
    Report(String),
}

impl Test {
    pub fn resolve(&self, p: &Project) -> Result<A, String> {
        match self {
            Self::Scene(id) => p.scenarios.iter().position(|s| &s.id == id).map(A::Scene),
            Self::Suite(id) => p
                .suites
                .iter()
                .position(|s| &s.id == id)
                .map(|i| A::Suites(crate::suites::Action::Select(i))),
            Self::Dataset(id) => p
                .datasets
                .iter()
                .position(|d| &d.id == id)
                .map(|i| A::Auto(automation::Action::Dataset(i))),
            Self::Report(id) => p.reports.iter().position(|r| &r.id == id).map(A::Report),
        }
        .ok_or_else(|| "测试资源已移除".into())
    }
}

pub(super) struct Entry {
    pub scope: Scope,
    pub title: String,
    pub detail: String,
    pub tags: String,
    pub target: Target,
    pub method: Option<String>,
    pub icon: &'static str,
    pub label: &'static str,
}

impl Entry {
    pub fn includes(&self, scope: Scope) -> bool {
        (scope == Scope::All && !matches!(self.target, Target::Resource(Page::Endpoint(_))))
            || self.scope == scope
            || (scope == Scope::Tabs && matches!(self.target, Target::Tab(_)))
    }
}

// Names imported from API descriptions can themselves be URLs.
pub(super) fn label(name: &str) -> String {
    let text = name.lines().next().unwrap_or("").trim();
    let text = &text[..text.floor_char_boundary(text.len().min(512))];
    if text.contains("://")
        || text.starts_with('/')
        || text.contains(['?', '#', '@', '='])
        || text.starts_with("{{")
    {
        safe_path(text)
    } else if text.split_whitespace().any(private_value)
        || text
            .split_once(':')
            .is_some_and(|(key, _)| apikit_core::store::sensitive(key))
    {
        "…".into()
    } else {
        text.to_owned()
    }
}

fn request(
    req: &Request,
    target: Target,
    badge: &'static str,
    local_only: bool,
    module: &str,
) -> Entry {
    let method = match req.method.as_str() {
        "GET" | "POST" | "PATCH" | "PUT" | "DELETE" | "HEAD" | "OPTIONS" | "CONNECT" | "TRACE" => {
            &req.method
        }
        _ => "HTTP",
    };
    let title = label(&req.name);
    let detail = if local_only {
        "临时媒体请求".into()
    } else {
        let folder = label(&req.folder);
        let path = safe_path(&req.url);
        match (folder.is_empty(), path.is_empty()) {
            (true, true) => "尚未填写路径".into(),
            (true, false) => path,
            (false, true) => folder,
            (false, false) => format!("{folder}   ·   {path}"),
        }
    };
    let (scope, untitled, kind) = if req.quick {
        (Scope::Quick, "快捷请求", "快捷请求 quick")
    } else {
        (Scope::Requests, "新建 HTTP 接口", "接口 api")
    };
    Entry {
        scope,
        title: if title.is_empty() {
            untitled.into()
        } else {
            title
        },
        detail: if local_only {
            detail
        } else {
            format!("{module}   ·   {detail}")
        },
        tags: format!("{method} {badge} {kind} 请求 request"),
        target,
        icon: "api",
        method: Some(method.to_owned()),
        label: badge,
    }
}

const SETTINGS: &[(&str, &str)] = &[
    ("项目名称与信息", "general project"),
    ("环境变量与 Cookie", "environment session"),
    ("导入、导出与本地数据", "import export data"),
    ("主题、深浅色、玻璃与动效", "theme dark light motion"),
    ("工作台与请求操作", "keyboard shortcuts"),
    ("网络连接和自定义证书", "network proxy tls"),
    ("配对、推送与拉取项目", "cloud sync"),
];

fn modules(p: &Project) -> HashMap<&str, String> {
    std::iter::once(("", "默认模块".to_owned()))
        .chain(p.modules.iter().map(|m| (m.id.as_str(), label(&m.name))))
        .collect()
}

pub(super) fn append_endpoints(rows: &mut Vec<Entry>, p: &Project) {
    let modules = modules(p);
    for r in p.requests.iter().filter(|r| !r.quick) {
        let module = modules
            .get(r.module_id.as_str())
            .map_or("默认模块", String::as_str);
        let mut entry = request(
            r,
            Target::Resource(Page::Endpoint(r.id.clone())),
            "接口文档",
            false,
            module,
        );
        entry.scope = Scope::Documents;
        rows.push(entry);
    }
}

pub(super) fn build(w: &Work) -> Vec<Entry> {
    let p = w.p();
    let mut rows = Vec::with_capacity(
        p.requests.len() + w.tabs.len() + p.folders.len() + p.scenarios.len() + 20,
    );
    let modules = modules(p);
    let module_name = |id: &str| modules.get(id).map_or("默认模块", String::as_str);
    let mut open = HashSet::new();
    for (i, t) in w.tabs.iter().enumerate() {
        open.insert(&t.request.id);
        let badge = if i == w.active && w.nav == 0 {
            "当前标签"
        } else if t.dirty {
            "未保存"
        } else {
            "已打开"
        };
        rows.push(request(
            &t.request,
            Target::Tab(i),
            badge,
            t.media_link,
            module_name(&t.request.module_id),
        ));
    }
    let mut commands = commands::entries();
    rows.extend(commands.by_ref().take(4));
    for (i, req) in p.requests.iter().enumerate() {
        if !open.contains(&req.id) {
            rows.push(request(
                req,
                Target::Request(i),
                if req.quick { "快捷请求" } else { "接口" },
                false,
                module_name(&req.module_id),
            ));
        }
    }
    let mut folders = IndexSet::new();
    for (module, paths) in std::iter::once(("", &p.folders))
        .chain(p.modules.iter().map(|m| (m.id.as_str(), &m.folders)))
    {
        rows.push(Entry {
            title: module_name(module).into(),
            detail: "接口管理   ·   切换模块".into(),
            tags: "模块 module".into(),
            scope: Scope::Modules,
            target: Target::Module(module.into()),
            method: None,
            icon: "layers",
            label: "模块",
        });
        for path in paths {
            folders.extend(crate::library::prefixes(path).map(|part| (module, part)));
        }
    }
    for req in p.requests.iter().filter(|r| !r.quick) {
        folders.extend(
            crate::library::prefixes(&req.folder).map(|part| (req.module_id.as_str(), part)),
        );
    }
    for (module, path) in folders {
        let display = label(path);
        let (parent, name) = display.rsplit_once('/').unwrap_or(("", &display));
        let title = if path.is_empty() {
            "根目录".into()
        } else if name.is_empty() {
            "未命名目录".into()
        } else {
            name.into()
        };
        let detail = if parent.is_empty() {
            "模块根目录"
        } else {
            parent
        };
        rows.push(Entry {
            title,
            detail: format!("{}   ·   {detail}", module_name(module)),
            tags: "目录 folder".into(),
            scope: Scope::Folders,
            target: Target::Folder(module.into(), path.into()),
            method: None,
            icon: "folder",
            label: "目录",
        });
    }
    for doc in &p.documents {
        rows.push(Entry {
            title: label(&doc.name),
            detail: format!("{}   ·   Markdown", module_name(&doc.module_id)),
            tags: "文档 document markdown".into(),
            scope: Scope::Documents,
            target: Target::Resource(Page::Doc(doc.id.clone())),
            method: None,
            icon: "file",
            label: "文档",
        });
    }
    for name in p.models.keys() {
        let module = p.model_modules.get(name).map_or("", String::as_str);
        rows.push(Entry {
            title: label(name),
            detail: format!("{}   ·   JSON Schema", module_name(module)),
            tags: "数据模型 model schema".into(),
            scope: Scope::Models,
            target: Target::Resource(Page::Model(name.clone())),
            method: None,
            icon: "box",
            label: "模型",
        });
    }
    for suite in &p.suites {
        rows.push(Entry {
            title: label(&suite.name),
            detail: format!("测试套件   ·   {} 个场景", suite.scene_ids.len()),
            tags: "套件 自动化测试 suite test".into(),
            scope: Scope::Tests,
            target: Target::Test(Test::Suite(suite.id.clone())),
            method: None,
            icon: "layers",
            label: "套件",
        });
    }
    for s in &p.scenarios {
        rows.push(Entry {
            title: label(&s.name),
            detail: format!(
                "{}   ·   {} 个步骤",
                if s.folder.is_empty() {
                    "自动化测试".into()
                } else {
                    label(&s.folder)
                },
                s.steps.len()
            ),
            tags: "场景 自动化测试 scenario test".into(),
            scope: Scope::Tests,
            target: Target::Test(Test::Scene(s.id.clone())),
            method: None,
            icon: "automation",
            label: "场景",
        });
    }
    for dataset in &p.datasets {
        rows.push(Entry {
            title: label(&dataset.name),
            detail: format!("静态测试数据   ·   {} 行", dataset.rows.len()),
            tags: "数据集 自动化测试 dataset test".into(),
            scope: Scope::Tests,
            target: Target::Test(Test::Dataset(dataset.id.clone())),
            method: None,
            icon: "database",
            label: "数据集",
        });
    }
    for report in &p.reports {
        let date = i64::try_from(report.created)
            .ok()
            .and_then(|timestamp| chrono::DateTime::from_timestamp(timestamp, 0))
            .map(|time| {
                time.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let (result, icon) = if report.passed {
            ("通过", "check_circle")
        } else {
            ("未通过", "alert")
        };
        rows.push(Entry {
            title: label(&report.name),
            detail: format!("{date}   ·   {result}"),
            tags: "运行报告 自动化测试 report test".into(),
            scope: Scope::Tests,
            target: Target::Test(Test::Report(report.id.clone())),
            method: None,
            icon,
            label: "报告",
        });
    }
    for project in &w.projects {
        let active = project.id == p.id;
        rows.push(Entry {
            title: label(&project.name),
            detail: if active {
                "当前项目"
            } else {
                "切换到此项目"
            }
            .into(),
            tags: "本机项目 project".into(),
            scope: Scope::Projects,
            target: Target::Project(project.id.clone()),
            method: None,
            icon: "home",
            label: "项目",
        });
    }
    for (i, &(name, icon)) in crate::sidepages::PAGES.iter().enumerate() {
        let (desc, tags) = SETTINGS.get(i).copied().unwrap_or_default();
        rows.push(Entry {
            title: name.into(),
            detail: desc.into(),
            tags: format!(
                "{}设置 settings {tags}",
                if (3..=5).contains(&i) {
                    "全局"
                } else {
                    "项目"
                }
            ),
            scope: Scope::Settings,
            target: Target::Setting(i),
            method: None,
            icon,
            label: "设置",
        });
    }
    rows.extend(commands);
    rows
}
