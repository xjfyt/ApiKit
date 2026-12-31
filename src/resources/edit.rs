use super::*;
use apikit_core::{Module, ProjectDoc, id};
use serde_json::Value;

pub(super) fn schema(text: &str) -> Result<Value, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| {
        format!(
            "请检查 JSON 格式（第 {} 行，第 {} 列）",
            e.line(),
            e.column()
        )
    })?;
    if !value.is_object() && !value.is_boolean() {
        return Err("JSON Schema 的根节点应为对象或布尔值".into());
    }
    if let Some(properties) = value.get("properties")
        && !properties.is_object()
    {
        return Err("properties 应为字段对象".into());
    }
    if let Some(required) = value.get("required")
        && !required
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string))
    {
        return Err("required 应为字段名数组".into());
    }
    // Leave nesting headroom for the project and models map when reading
    // the enclosing document back with serde_json's default recursion limit.
    fn fits(v: &Value, depth: usize) -> bool {
        match v {
            Value::Object(map) => depth > 0 && map.values().all(|v| fits(v, depth - 1)),
            Value::Array(list) => depth > 0 && list.iter().all(|v| fits(v, depth - 1)),
            _ => true,
        }
    }
    if !fits(&value, 120) {
        return Err("模型嵌套过深，请拆成多个较小的模型".into());
    }
    Ok(value)
}

// Keep local references intact. Never resolve remote schemas when inspecting
// a project. Self references may be removed together with their own model.
fn referenced(w: &Work, name: &str, replacement: Option<&Value>) -> bool {
    fn has_ref(v: &Value, prefix: &str) -> bool {
        match v {
            Value::Object(map) => {
                v["$ref"].as_str().is_some_and(|s| {
                    s.strip_prefix(prefix)
                        .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
                }) || map.values().any(|v| has_ref(v, prefix))
            }
            Value::Array(list) => list.iter().any(|v| has_ref(v, prefix)),
            _ => false,
        }
    }
    let prefix = reference(name);
    replacement.is_some_and(|v| has_ref(v, &prefix))
        || w.p()
            .models
            .iter()
            .any(|(k, v)| k != name && has_ref(v, &prefix))
        || w.p()
            .requests
            .iter()
            .chain(w.tabs.iter().map(|t| &t.request))
            .flat_map(|q| [&q.request_schema, &q.schema])
            .any(|raw| {
                (raw.contains('$') || raw.contains("\\u0024"))
                    && serde_json::from_str::<Value>(raw).is_ok_and(|v| has_ref(&v, &prefix))
            })
}

enum Change<T> {
    Insert(usize, T),
    Update(usize, T),
    Remove(usize),
}

impl<T> Change<T> {
    fn apply(self, items: &mut Vec<T>) -> Self {
        match self {
            Self::Insert(i, item) => {
                items.insert(i, item);
                Self::Remove(i)
            }
            Self::Update(i, item) => Self::Update(i, std::mem::replace(&mut items[i], item)),
            Self::Remove(i) => Self::Insert(i, items.remove(i)),
        }
    }
}

type Model = (String, Option<String>, Value);

enum Patch {
    Module(Change<Module>),
    Doc(Change<ProjectDoc>),
    Model(Option<String>, Option<Model>),
}

impl Patch {
    // Capture just the changed resource for rollback. Large projects often
    // contain hundreds of requests and reports unrelated to these edits.
    fn apply(self, p: &mut Project) -> Self {
        match self {
            Self::Doc(change) => Self::Doc(change.apply(&mut p.documents)),
            Self::Module(change) => Self::Module(change.apply(&mut p.modules)),
            Self::Model(remove, insert) => {
                let old = remove.and_then(|name| {
                    let value = p.models.remove(&name)?;
                    let module = p.model_modules.remove(&name);
                    Some((name, module, value))
                });
                let key = insert.map(|(name, module, value)| {
                    if let Some(module) = module {
                        p.model_modules.insert(name.clone(), module);
                    }
                    p.models.insert(name.clone(), value);
                    name
                });
                Self::Model(key, old)
            }
        }
    }
}

fn prepare(w: &Work, d: &Draft, remove: bool) -> Result<(Patch, String, Page), String> {
    let name = d.input.name.trim().to_owned();
    let p = w.p();
    let key = d.key.as_deref();
    let module = d.input.module.clone();
    if !remove {
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("请填写有效名称".into());
        }
        if d.kind != Kind::Module && !module.is_empty() && !p.modules.iter().any(|m| m.id == module)
        {
            return Err("所属模块已移除，请重新选择".into());
        }
    } else if key.is_none() {
        return Err("无法删除未保存的资源".into());
    }
    match d.kind {
        Kind::Module => {
            let old = key
                .map(|id| {
                    p.modules
                        .iter()
                        .position(|m| m.id == id && !id.is_empty())
                        .ok_or("模块已移除")
                })
                .transpose()?;
            if let Some(i) = old
                && remove
            {
                let id = &p.modules[i].id;
                if !p.modules[i].folders.is_empty()
                    || p.requests.iter().any(|r| r.module_id == *id)
                    || w.tabs.iter().any(|t| t.request.module_id == *id)
                    || p.documents.iter().any(|doc| doc.module_id == *id)
                    || p.model_modules.values().any(|module| module == id)
                {
                    return Err("模块内仍有目录、资源或已打开的请求，请先移出或关闭".into());
                }
                return Ok((
                    Patch::Module(Change::Remove(i)),
                    String::new(),
                    Page::Overview,
                ));
            }
            if name == "默认模块"
                || p.modules
                    .iter()
                    .any(|m| Some(m.id.as_str()) != key && m.name == name)
            {
                return Err("已有同名模块".into());
            }
            let mut item = old.map_or_else(
                || Module {
                    id: id(),
                    ..Default::default()
                },
                |i| p.modules[i].clone(),
            );
            item.name = name;
            item.description.clone_from(&d.input.body);
            let selected = item.id.clone();
            let op = match old {
                Some(i) => Change::Update(i, item),
                None => Change::Insert(p.modules.len(), item),
            };
            Ok((Patch::Module(op), selected, Page::Overview))
        }
        Kind::Doc => {
            let old = key
                .map(|id| {
                    p.documents
                        .iter()
                        .position(|doc| doc.id == id)
                        .ok_or("文档已移除")
                })
                .transpose()?;
            if let Some(i) = old
                && remove
            {
                return Ok((
                    Patch::Doc(Change::Remove(i)),
                    d.initial.module.clone(),
                    Page::Overview,
                ));
            }
            if p.documents.iter().any(|doc| {
                Some(doc.id.as_str()) != key && doc.module_id == module && doc.name == name
            }) {
                return Err("当前模块已有同名文档".into());
            }
            let selected = d.key.clone().unwrap_or_else(id);
            let doc = ProjectDoc {
                id: selected.clone(),
                name,
                module_id: module.clone(),
                body: d.input.body.clone(),
            };
            let op = match old {
                Some(i) => Change::Update(i, doc),
                None => Change::Insert(p.documents.len(), doc),
            };
            Ok((Patch::Doc(op), module, Page::Doc(selected)))
        }
        Kind::Model => {
            if key.is_some_and(|k| !p.models.contains_key(k)) {
                return Err("模型已移除".into());
            }
            if !remove && key != Some(&name) && p.models.contains_key(&name) {
                return Err("该模型名在项目内已使用".into());
            }
            let value = (!remove).then(|| schema(&d.input.body)).transpose()?;
            if let Some(old) = key
                && (remove || old != name)
                && referenced(w, old, value.as_ref())
            {
                return Err("其他模型或接口仍引用此模型，请先更新 $ref".into());
            }
            let entry = value.map(|v| {
                (
                    name.clone(),
                    (!module.is_empty()).then(|| module.clone()),
                    v,
                )
            });
            let patch = Patch::Model(d.key.clone(), entry);
            if remove {
                Ok((patch, d.initial.module.clone(), Page::Overview))
            } else {
                Ok((patch, module, Page::Model(name)))
            }
        }
    }
}

pub(super) fn commit(
    w: &mut Work,
    remove: bool,
    save: impl FnOnce(&mut Work) -> Result<(), String>,
) -> Result<(), String> {
    let d = w.resources.draft.as_ref().ok_or("编辑窗口已关闭")?;
    let kind = d.kind;
    let (patch, module, page) = prepare(w, d, remove)?;
    let revision = w.p().revision;
    let rollback = patch.apply(&mut w.projects[w.project]);
    if let Err(err) = save(w) {
        rollback.apply(&mut w.projects[w.project]);
        w.projects[w.project].revision = revision;
        return Err(err);
    }
    if kind == Kind::Model {
        for tab in &mut w.tabs {
            tab.invalidate_preview();
        }
    }
    close(w);
    match kind {
        Kind::Doc if !remove && w.nav == 0 => library::reveal_doc(w, &module),
        Kind::Model if !remove && w.nav == 0 => library::reveal_model(w, &module),
        _ => library::select_module(w, &module),
    }
    w.resources.page = page;
    w.resources.catalog = Default::default();
    w.settings_y = 0.;
    w.notice(format!(
        "{}{}",
        if remove { "已删除" } else { "已保存" },
        kind.label()
    ));
    Ok(())
}
