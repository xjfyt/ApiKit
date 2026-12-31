//! Local, name-only completion. Never expand a variable or inspect response
//! examples, history, response schemas, model defaults or enum values.
use super::{
    context::{self, Context, Slot},
    saved,
};
use crate::{
    request::{Column, Field, Table},
    ui::{F, Focus},
    workbench::Work,
};
use apikit_core::{Project, Request, contract, store};
use serde_json::Value;
use std::{collections::HashSet, ops::Range};

const LIMIT: usize = 30;

// Match the public identifier subset used by the browser. Never offer opaque
// credential-shaped keys accidentally used as object property names.
fn visible(key: &str) -> bool {
    if key.is_empty()
        || key.len() > 256
        || key.chars().count() > 64
        || !key
            .chars()
            .all(|c| c.is_alphanumeric() || "_$.-".contains(c))
        || store::sensitive(key)
    {
        return false;
    }
    let lower = key.to_ascii_lowercase();
    !["__", "sk-", "ghp_", "github_pat_", "eyj"]
        .iter()
        .any(|p| lower.starts_with(p))
        && !lower
            .split('.')
            .any(|s| matches!(s, "constructor" | "prototype"))
}

#[derive(Debug, PartialEq)]
pub(super) struct Item {
    pub label: String,
    pub badge: &'static str,
    pub source: &'static str,
    pub insert: String,
    pub slot: Range<usize>,
}

pub(super) struct Choices {
    pub heading: &'static str,
    pub range: Range<usize>,
    pub items: Vec<Item>,
}

pub(super) fn supported(focus: &Focus, w: &Work) -> bool {
    if focus.secret
        || !focus.editor.preedit.is_empty()
        || !focus.editor.selected().is_empty()
        || w.nav != 0
        || w.special_pane()
        || w.landing
        || w.expanded
        || w.modal.is_some()
        || w.popup.is_some()
        || w.tab().draft.is_some()
    {
        return false;
    }
    let req = &w.tab().request;
    match focus.field {
        F::Url => true,
        F::Req(Field::Body) => matches!(req.body_kind.as_str(), "json" | "text" | "xml"),
        F::Req(Field::Cell(table, i, Column::Value)) => match table {
            Table::Cookies => false,
            Table::Form => !req.form.get(i).is_some_and(|r| r.file),
            _ => true,
        },
        _ => false,
    }
}

// In already paired templates consume the existing closer too. A URL path,
// query, following text or a single JSON closing brace must remain intact.
fn variable_site(text: &str, at: usize) -> Option<(Range<usize>, &str)> {
    let from = text.ceil_char_boundary(at.saturating_sub(258));
    let left = &text[from..at];
    let (_, prefix) = left.rsplit_once("{{")?;
    let valid = |s: &str| !s.contains(['{', '}', '\n', '\r', '"', '\\', '/', '?', '&', '=']);
    if !valid(prefix) {
        return None;
    }
    let tail = &text[at..text.floor_char_boundary((at + 258).min(text.len()))];
    let end = tail
        .split_once("}}")
        .filter(|(s, _)| valid(s))
        .map_or(at, |(s, _)| at + s.len() + 2);
    Some((at - prefix.len() - 2..end, prefix.trim()))
}

fn variables(p: &Project, req: &Request, field: &F, range: Range<usize>, prefix: &str) -> Choices {
    let pre = match field {
        F::Req(Field::Cell(Table::Pre, i, _)) => &req.pre[..(*i).min(req.pre.len())],
        _ => req.pre.as_slice(),
    };
    let vars = p
        .environments
        .iter()
        .find(|e| e.id == p.active_env)
        .map_or(&[][..], |e| &e.vars[..]);
    let mut seen = HashSet::new();
    // A private duplicate must never reappear through a later public row.
    // Refuse unbounded row sets rather than hiding an unseen private binding.
    if vars.len() + pre.len() > 1024 {
        return Choices {
            heading: "可用变量",
            range,
            items: Vec::new(),
        };
    }
    for row in pre.iter().chain(vars) {
        if row.enabled
            && (row.secret
                || row.file
                || row.value.len() > 65536
                || row.value.contains(store::PRIVATE))
        {
            seen.insert(row.key.trim());
        }
    }
    let mut items = Vec::new();
    let prefix = prefix.to_lowercase();
    // The last enabled binding wins. An assignment can only see earlier rows.
    for (row, is_pre) in pre
        .iter()
        .rev()
        .map(|row| (row, true))
        .chain(vars.iter().rev().map(|row| (row, false)))
    {
        let name = row.key.trim();
        if !row.enabled
            || !visible(name)
            || (!is_pre && name != row.key)
            || !name.to_lowercase().starts_with(&prefix)
            || !seen.insert(name)
        {
            continue;
        }
        let insert = format!("{{{{{name}}}}}");
        let len = insert.len();
        items.push(Item {
            label: name.to_owned(),
            badge: "{{ }}",
            source: if is_pre {
                "前置赋值"
            } else {
                "当前环境"
            },
            insert,
            slot: len..len,
        });
        if items.len() >= LIMIT {
            break;
        }
    }
    Choices {
        heading: "可用变量",
        range,
        items,
    }
}

// Bound each alias chain separately. A recursive object remains usable when
// descending through a finite path, but an alias loop never becomes a hint.
fn resolve<'a>(project: Option<&'a Project>, mut spec: &'a Value) -> Option<&'a Value> {
    for _ in 0..=16 {
        if !spec.is_object()
            || spec["readOnly"] == true
            || spec["writeOnly"] == true
            || spec["format"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("password"))
        {
            return None;
        }
        let (Some(p), Some(reference)) = (project, spec.get("$ref")) else {
            return Some(spec);
        };
        spec = p
            .models
            .get(&contract::reference_name(reference.as_str()?)?)?;
    }
    None
}

// Missing paths can use another model. Restricted paths suppress all sources,
// including saved bodies that happen to contain the same property.
fn descend<'a>(
    project: Option<&'a Project>,
    model: &'a Value,
    path: &[String],
) -> Result<Option<&'a Value>, ()> {
    let mut model = resolve(project, model).ok_or(())?;
    for part in path {
        let child = if part.is_empty() {
            model.get("items")
        } else {
            model["properties"].get(part)
        };
        let Some(child) = child else { return Ok(None) };
        model = resolve(project, child).ok_or(())?;
    }
    Ok(Some(model))
}

fn field_type(spec: &Value) -> Option<&str> {
    let ty = &spec["type"];
    ty.as_str()
        .or_else(|| {
            ty.as_array()?
                .iter()
                .filter_map(Value::as_str)
                .find(|s| *s != "null")
        })
        .or_else(|| ty.as_array()?.first()?.as_str())
        .or_else(|| spec["properties"].is_object().then_some("object"))
        .or_else(|| spec["items"].is_object().then_some("array"))
}

const TEMPLATES: [(&str, &str, &str); 7] = [
    ("string", "字符串", "\"\""),
    ("object", "对象", "{}"),
    ("array", "数组", "[]"),
    ("number", "数字", "0"),
    ("boolean", "布尔值", "true"),
    ("boolean", "布尔值", "false"),
    ("null", "空值", "null"),
];

fn template(ty: &str) -> usize {
    match ty {
        "integer" => 3,
        _ => TEMPLATES.iter().position(|t| t.0 == ty).unwrap_or(0),
    }
}

fn make(index: usize, name: Option<&str>, has_colon: bool, before: &str) -> Item {
    let (_, kind, literal) = TEMPLATES[index];
    let mut insert = before.to_owned();
    if let Some(key) = name {
        insert.push_str(&serde_json::to_string(key).unwrap());
        if !has_colon {
            insert.push_str(": ");
        }
    }
    let start = insert.len();
    let slot = if has_colon {
        start..start
    } else {
        insert.push_str(literal);
        if index <= 2 {
            start + 1..start + 1
        } else if name.is_some() {
            start..insert.len()
        } else {
            insert.len()..insert.len()
        }
    };
    Item {
        label: name.unwrap_or(literal).to_owned(),
        badge: ["Aa", "{}", "[]", "#", "T/F", "T/F", "∅"][index],
        source: kind,
        insert,
        slot,
    }
}

fn json(p: &Project, req: &Request, ctx: Context, manual: bool, before: &str) -> Choices {
    let mut items = Vec::new();
    let mut seen: HashSet<String> = ctx.keys.into_iter().collect();
    let prefix = ctx.prefix.to_lowercase();
    let mut preferred = None;
    // A broken link must not silently fall back to unrelated request fields.
    let linked = !req.request_schema.trim().is_empty();
    let mut custom = true;
    if ctx.path.iter().all(|k| k.is_empty() || visible(k)) {
        let schema = (linked && req.request_schema.len() <= 256 * 1024)
            .then(|| serde_json::from_str::<Value>(&req.request_schema).ok())
            .flatten();
        let hints = p
            .models
            .iter()
            .filter(|(id, _)| p.model_modules.get(*id).map_or("", String::as_str) == req.module_id)
            .take(if linked { 0 } else { 64 })
            .map(|(_, model)| model);
        let project = linked.then_some(p);
        let mut allow_saved = !linked;
        let mut hidden = HashSet::new();
        for model in schema.iter().chain(hints) {
            let node = match descend(project, model, &ctx.path) {
                Ok(Some(node)) => node,
                Ok(None) => continue,
                Err(()) => {
                    items.clear();
                    preferred = None;
                    allow_saved = false;
                    break;
                }
            };
            if linked {
                custom = node["additionalProperties"] != false;
            }
            if ctx.slot == Slot::Value {
                preferred = preferred.or_else(|| field_type(node).map(template));
            } else if let Slot::Key { has_colon } = ctx.slot
                && let Some(props) = node.get("properties").and_then(Value::as_object)
            {
                for (key, spec) in props.iter().take(512) {
                    let Some(spec) = resolve(project, spec) else {
                        hidden.insert(key.as_str());
                        continue;
                    };
                    if items.len() >= LIMIT
                        || !visible(key)
                        || !key.to_lowercase().starts_with(&prefix)
                        || !seen.insert(key.clone())
                    {
                        continue;
                    }
                    let ty = field_type(spec).unwrap_or("string");
                    items.push(make(template(ty), Some(key), has_colon, before));
                    if linked && items.len() >= LIMIT {
                        break;
                    }
                }
            }
        }
        items.retain(|item| !hidden.contains(item.label.as_str()));
        if allow_saved
            && items.len() < LIMIT
            && let Slot::Key { has_colon } = ctx.slot
        {
            saved::collect(p, req, &ctx.path, |key| {
                if items.len() < LIMIT
                    && visible(key)
                    && !hidden.contains(key)
                    && key.to_lowercase().starts_with(&prefix)
                    && seen.insert(key.to_owned())
                {
                    let mut item = make(0, Some(key), has_colon, before);
                    item.source = "同模块接口";
                    items.push(item);
                }
                items.len() < LIMIT
            });
        }
    }
    let heading = if let Slot::Key { has_colon } = ctx.slot {
        if manual && custom && items.is_empty() && prefix.is_empty() && !has_colon {
            let mut item = make(0, Some(""), false, before);
            item.slot = before.len() + 1..before.len() + 1;
            item.label = "自定义字段".into();
            items.push(item);
        }
        if linked {
            "请求字段"
        } else {
            "同模块字段"
        }
    } else {
        let preferred = preferred.unwrap_or(if ctx.path.is_empty() { 1 } else { 0 });
        for i in std::iter::once(preferred).chain((0..TEMPLATES.len()).filter(|i| *i != preferred))
        {
            if TEMPLATES[i].2.starts_with(&prefix) {
                items.push(make(i, None, false, before));
            }
        }
        "JSON 值"
    };
    Choices {
        heading,
        range: ctx.range,
        items,
    }
}

// The toolbar can be opened without an existing caret. Offer a field just
// inside the final brace, but only insert the separator on acceptance.
fn append(text: &str) -> Option<(Context, String)> {
    let left = text.trim_end().strip_suffix('}')?;
    if !left.trim_start().starts_with('{') {
        return None;
    }
    let front = left.trim_end();
    let mut before = String::new();
    if !front.ends_with(['{', ',']) {
        before.push(',');
    }
    let probe = format!("{front}{before}");
    let mut ctx = context::locate(&probe, probe.len())?;
    if !ctx.path.is_empty() || ctx.slot != (Slot::Key { has_colon: false }) {
        return None;
    }
    ctx.range = front.len()..front.len();
    if left.contains('\n') {
        before.push_str(if left.contains("\r\n") { "\r\n" } else { "\n" });
        let indent = left.lines().skip(1).find_map(|line| {
            let key = line.trim_start_matches([' ', '\t']);
            key.starts_with('"')
                .then_some(&line[..line.len() - key.len()])
        });
        before.push_str(indent.unwrap_or("  "));
    } else if !before.is_empty() {
        before.push(' ');
    }
    Some((ctx, before))
}

pub(super) fn choices(focus: &Focus, w: &Work, manual: bool) -> Option<Choices> {
    if !supported(focus, w) {
        return None;
    }
    let text = focus.editor.text();
    let at = focus.editor.caret_byte();
    let req = &w.tab().request;
    let p = w.p();
    let vars = |range, prefix: &str| variables(p, req, &focus.field, range, prefix);
    let result = if let Some((range, prefix)) = variable_site(text, at) {
        vars(range, prefix)
    } else if focus.editor.is_json() {
        if text.len() > 512 * 1024 {
            return None;
        }
        if manual && at == text.len() && text.trim_end().ends_with('}') {
            let (ctx, before) = append(text)?;
            json(p, req, ctx, true, &before)
        } else {
            if !manual
                && !text[..at]
                    .ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '"' | ':'))
            {
                return None;
            }
            let ctx = context::locate(text, at)?;
            match ctx.slot {
                Slot::InString if manual => vars(at..at, ""),
                Slot::InString => return None,
                _ => json(p, req, ctx, manual, ""),
            }
        }
    } else if manual {
        vars(at..at, "")
    } else {
        return None;
    };
    (!result.items.is_empty()).then_some(result)
}
