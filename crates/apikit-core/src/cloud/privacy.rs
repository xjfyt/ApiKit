//! The portable export removes literal credentials and file bindings. Cloud
//! projects additionally exclude local targets, environments and machine state.
use super::{public_host, text_filter::private};
use crate::{Project, Request, Vars, import, store};
use regex::Regex;
use serde_json::Value;
use std::{collections::HashSet, sync::LazyLock};
use url::{Host, Url};

// A template is a definition, not permission to resolve or execute the URL.
// Web execution separately checks the actual expanded origin and every address.
fn shareable(url: &str) -> bool {
    static VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{[^{}\r\n]+\}\}").unwrap());
    let url = url.trim();
    if url.is_empty() {
        return true;
    }
    if private(url) || url.contains('\\') || url.chars().any(char::is_control) {
        return false;
    }
    if let Some(var) = VAR.find(url).filter(|m| m.start() == 0) {
        let rest = &url[var.end()..];
        return rest.is_empty() || rest.starts_with(['/', '?', '#']);
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    // Allow {{host}} and :{{port}}, without attempting variable resolution.
    let check = VAR.replace_all(authority, |m: &regex::Captures<'_>| {
        if authority[..m.get(0).unwrap().start()].ends_with(':') {
            "443"
        } else {
            "template.example"
        }
    });
    let Ok(parsed) = Url::parse(&format!("{scheme}://{check}")) else {
        return false;
    };
    matches!(parsed.scheme(), "https" | "http")
        && match parsed.host() {
            Some(Host::Ipv4(ip)) => public_host::public(ip.into()),
            Some(Host::Ipv6(ip)) => public_host::public(ip.into()),
            Some(Host::Domain(name)) => public_host::eligible_domain(name),
            None => false,
        }
}

fn mask(value: &mut String) {
    if private(value) {
        *value = store::PRIVATE.into();
    }
}

// Never coalesce distinct keys or IDs by replacing them with the same marker.
fn label(value: &str) -> Result<(), String> {
    if private(value) {
        return Err("名称、路径或字段名包含本机信息或凭据，请修改后再同步".into());
    }
    Ok(())
}

fn dataset(rows: &mut [Vars]) -> Result<(), String> {
    for row in rows {
        for (key, value) in row {
            label(key)?;
            mask(value);
        }
    }
    Ok(())
}

fn model(schema: &mut Value) -> Result<bool, String> {
    let mut changed = false;
    match schema {
        Value::String(s) if private(s) => {
            *s = store::PRIVATE.into();
            changed = true;
        }
        Value::Array(items) => {
            for item in items {
                changed |= model(item)?;
            }
        }
        Value::Object(props) => {
            for (key, item) in props {
                label(key)?;
                changed |= model(item)?;
            }
        }
        _ => {}
    }
    Ok(changed)
}

// Inspect decoded literals, including JSON escapes. A single machine-only
// example must not destroy an otherwise reusable schema or change its $ref.
fn schema(raw: &mut String) -> Result<(), String> {
    if let Ok(mut value) = serde_json::from_str::<Value>(raw)
        && model(&mut value)?
    {
        *raw = value.to_string();
    }
    mask(raw);
    Ok(())
}

fn request(req: &mut Request) -> Result<(), String> {
    label(&req.name)?;
    label(&req.folder)?;
    label(&req.method)?;
    label(&req.auth_kind)?;
    label(&req.body_kind)?;
    // Stale Basic usernames must not become visible when switching auth modes.
    if !matches!(req.auth_kind.as_str(), "api-key" | "basic") {
        req.auth_key.clear();
    }
    if req.body_kind.eq_ignore_ascii_case("binary") {
        req.body.clear();
    }
    schema(&mut req.request_schema)?;
    schema(&mut req.schema)?;
    for text in [
        &mut req.auth_key,
        &mut req.auth_value,
        &mut req.body,
        &mut req.example,
        &mut req.description,
    ] {
        mask(text);
    }
    for row in req
        .headers
        .iter_mut()
        .chain(&mut req.cookies)
        .chain(&mut req.pre)
        .chain(&mut req.form)
        .chain(req.query_state.disabled.iter_mut().map(|(_, row)| row))
    {
        label(&row.key)?;
        if row.file {
            row.value.clear();
        }
        mask(&mut row.value);
        mask(&mut row.description);
    }
    for (name, notes) in &mut req.query_state.notes {
        label(name)?;
        for note in notes.values_mut() {
            mask(note);
        }
    }
    for rule in &mut req.rules {
        label(&rule.op)?;
        label(&rule.source)?;
        label(&rule.path)?;
        label(&rule.capture)?;
        mask(&mut rule.expected);
    }
    Ok(())
}

/// Return the portable subset with *local* resource IDs for safe reconciliation.
pub(super) fn clean(project: &Project) -> Result<Project, String> {
    import::validate(project)?;
    if project.name.trim().is_empty() {
        return Err("请先填写项目名称".into());
    }
    let mut p = store::sanitized(project);
    p.id.clear();
    p.revision = 0;
    p.active_env.clear();
    p.environments.clear();
    label(&p.name)?;
    mask(&mut p.description);
    for path in &p.folders {
        label(path)?;
    }
    for module in &mut p.modules {
        label(&module.name)?;
        mask(&mut module.description);
        for path in &module.folders {
            label(path)?;
        }
    }
    for doc in &mut p.documents {
        label(&doc.name)?;
        mask(&mut doc.body);
    }
    for (name, schema) in &mut p.models {
        label(name)?;
        model(schema)?;
    }
    for set in &mut p.datasets {
        label(&set.name)?;
        dataset(&mut set.rows)?;
    }
    p.requests.retain(|r| shareable(&r.url));
    for req in &mut p.requests {
        request(req)?;
    }
    // Omitting a single step changes the meaning of a test. Leave any scenario
    // that needs a local target intact on this machine.
    let ids: HashSet<_> = p.requests.iter().map(|r| r.id.as_str()).collect();
    p.scenarios
        .retain(|s| s.steps.iter().all(|k| ids.contains(k.as_str())));
    for scene in &mut p.scenarios {
        label(&scene.name)?;
        label(&scene.folder)?;
        dataset(&mut scene.data)?;
        for option in &mut scene.options {
            for (variable, value) in option.operands_mut() {
                label(variable)?;
                mask(value);
            }
        }
    }
    // Publishing only the visible subset would silently change suite coverage.
    let scenes: HashSet<_> = p.scenarios.iter().map(|s| s.id.as_str()).collect();
    p.suites
        .retain(|s| s.scene_ids.iter().all(|id| scenes.contains(id.as_str())));
    for suite in &p.suites {
        label(&suite.name)?;
    }
    Ok(p)
}
