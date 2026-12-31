//! Credential policy shared by local saves, portable exports and request history.
//! Field names are a convenience heuristic; custom credentials should be marked
//! explicitly, or supplied via a variable in a private environment row.

mod schema;

use super::{MAX_AGE, MAX_HISTORY, MAX_REPORTS};
use crate::{Project, Request, Row, Vars, now};
use percent_encoding::percent_decode_str;
use regex::Regex;
use schema::Models;
use serde_json::Value;
use std::{cmp::Reverse, collections::BTreeSet, sync::LazyLock};

/// An intentionally unbound variable, so re-opening a private input requires
/// supplying a fresh value instead of sending an empty header by accident.
pub const PRIVATE: &str = "{{__APIKIT_PRIVATE__}}";

/// Recognize common credential keys, including header names and path components.
pub fn sensitive(key: &str) -> bool {
    key.split(['.', '[', ']', '/', ' ', ':', '"', '\''])
        .any(|part| {
            if part.is_empty() {
                return false;
            }
            let name = part.replace(['-', '_'], "").to_ascii_lowercase();
            matches!(
                name.as_str(),
                "auth"
                    | "authorization"
                    | "cookie"
                    | "setcookie"
                    | "passwd"
                    | "pass"
                    | "pwd"
                    | "passphrase"
                    | "credential"
                    | "credentials"
                    | "session"
                    | "sid"
                    | "jwt"
                    | "bearer"
                    | "csrf"
                    | "xsrf"
                    | "password"
                    | "密码"
                    | "密钥"
                    | "令牌"
            ) || [
                "apikey",
                "privatekey",
                "accesskey",
                "secretkey",
                "authkey",
                "password",
                "token",
                "secret",
                "sessionid",
                "authorization",
                "signature",
                "securitykey",
                "subscriptionkey",
                "cookie",
                "sessionkey",
            ]
            .iter()
            .any(|suffix| name.ends_with(suffix))
        })
}

static VARIABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:basic|bearer|token)\s+)?\{\{[^{}\r\n]+\}\}$").unwrap()
});
// Markdown code spans use backticks (\x60) as delimiters. Keep them outside
// the value when deciding whether a sample references a template variable.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)([\w.-]+)["'\x60]*\s*[:=]\s*["'\x60]*([^\r\n&<,;"'\x60]+)"#).unwrap()
});
static XML_OPEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<([\w.:-]+)(?:\s+[^>]*)?>\s*[^<\s]").unwrap());
static DOC_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)https?://[^\s<>"'\x60)]+"#).unwrap());

fn needs_mask(s: &str) -> bool {
    !s.is_empty() && !VARIABLE.is_match(s.trim())
}

/// Mask only literal input, retaining references to separately supplied secrets.
#[derive(Default)]
struct Filter {
    known: BTreeSet<String>,
    private: bool,
    // Code snippets expand variables after taking a standalone snapshot.
    // A template in a private field must not become a literal in that step.
    for_code: bool,
}

impl Filter {
    fn mask(&mut self, value: &mut String) {
        if !needs_mask(value) {
            return;
        }
        self.mask_literal(value);
    }

    fn mask_literal(&mut self, value: &mut String) {
        self.private = true;
        if value.len() <= 8192 {
            self.known.insert(value.clone());
            if let Some((prefix, token)) = value.split_once(' ')
                && matches!(
                    prefix.to_ascii_lowercase().as_str(),
                    "bearer" | "basic" | "token"
                )
            {
                self.known.insert(token.to_owned());
            }
        }
        *value = PRIVATE.into();
    }

    fn rows(&mut self, rows: &mut [Row], all: bool, portable: bool) {
        for row in rows {
            if row.file && portable {
                row.value.clear();
            } else if all || row.secret || sensitive(&row.key) {
                if needs_mask(&row.value) || row.value == PRIVATE {
                    row.secret = true;
                }
                self.mask(&mut row.value);
            } else if row.value.contains("://") || row.key.eq_ignore_ascii_case("referer") {
                self.url(&mut row.value);
            }
        }
    }

    // Do not round-trip URLs through a parser. Drafts can contain variables,
    // repeated parameters, unescaped text, bare keys and incomplete schemes.
    fn url(&mut self, url: &mut String) {
        if !url.contains(['?', '#', '@']) {
            return;
        }
        let base = url.find(['?', '#']).unwrap_or(url.len());
        let (head, tail) = url.split_at(base);
        let start = head.find("://").map_or(0, |i| i + 3);
        let stop = head[start..].find('/').map_or(head.len(), |i| i + start);
        let mut out = String::with_capacity(url.len());
        if let Some(at) = head[start..stop].rfind('@') {
            let mut credentials = head[start..start + at].to_owned();
            self.mask(&mut credentials);
            out.push_str(&head[..start]);
            out.push_str(&credentials);
            out.push_str(&head[start + at..]);
        } else {
            out.push_str(head);
        }
        // Only the first question mark starts a query. Later ones may be a
        // literal part of a credential. Don't accidentally retain its suffix.
        if !tail.is_empty() {
            out.push_str(&tail[..1]);
        }
        self.parameters(tail.get(1..).unwrap_or_default(), &mut out);
        *url = out;
    }

    fn parameters(&mut self, text: &str, out: &mut String) {
        for segment in text.split_inclusive(['&', ';', '#']) {
            let n = segment.trim_end_matches(['&', ';', '#']).len();
            let (item, sep) = segment.split_at(n);
            if let Some((key, value)) = item.split_once('=')
                && {
                    let decoded = percent_decode_str(key).decode_utf8_lossy();
                    sensitive(&decoded) || decoded.eq_ignore_ascii_case("key")
                }
            {
                out.push_str(key);
                out.push('=');
                let mut v = value.to_owned();
                self.mask(&mut v);
                out.push_str(&v);
            } else {
                out.push_str(item);
            }
            out.push_str(sep);
        }
    }

    fn private_sample(&mut self, value: &mut String) -> bool {
        if needs_mask(value) || (self.for_code && !value.is_empty() && value != PRIVATE) {
            self.mask_literal(value);
            true
        } else {
            false
        }
    }

    fn json(&mut self, value: &mut Value, private: bool) -> bool {
        if private && !value.is_null() {
            match value {
                Value::String(s) => return self.private_sample(s),
                v => {
                    *v = Value::String(PRIVATE.into());
                    self.private = true;
                }
            }
            return true;
        }
        let mut changed = false;
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    changed |= self.json(v, sensitive(key));
                }
            }
            Value::Array(arr) => {
                for v in arr {
                    changed |= self.json(v, false);
                }
            }
            _ => {}
        }
        changed
    }

    fn text(&mut self, s: &mut String) {
        if s.is_empty() || s == PRIVATE || !s.contains([':', '=', '<']) {
            return;
        }
        if s.trim_start().starts_with(['{', '['])
            && let Ok(mut doc) = serde_json::from_str::<Value>(s)
        {
            if self.json(&mut doc, false) {
                *s = doc.to_string();
            }
            return;
        }
        // If it isn't parseable structured data, avoid attempting a possibly
        // partial redaction within malformed JSON, XML or an arbitrary string.
        if ASSIGNMENT
            .captures_iter(s)
            .any(|c| sensitive(&c[1]) && needs_mask(&c[2]))
            || XML_OPEN.captures_iter(s).any(|c| sensitive(&c[1]))
        {
            self.mask(s);
        }
    }

    fn request(&mut self, req: &mut Request, portable: bool, models: &Models) {
        self.mask(&mut req.auth_value);
        if req.auth_kind == "basic" {
            self.mask(&mut req.auth_key);
        }
        self.rows(&mut req.headers, false, portable);
        self.rows(&mut req.cookies, true, portable);
        self.rows(&mut req.form, false, portable);
        self.rows(&mut req.pre, false, portable);
        self.url(&mut req.url);
        for (_, row) in &mut req.query_state.disabled {
            row.enabled = false;
            if row.file {
                row.file = false;
                row.value.clear();
            }
            // Apply the same extra "key" rule used for URL parameters.
            let key = row.key.eq_ignore_ascii_case("key");
            self.rows(std::slice::from_mut(row), key, portable);
        }
        for text in req
            .query_state
            .notes
            .values_mut()
            .flat_map(|v| v.values_mut())
            .chain(
                req.query_state
                    .disabled
                    .iter_mut()
                    .map(|(_, r)| &mut r.description),
            )
        {
            self.checked("", text);
        }
        if req.name.contains('?') || req.name.contains("://") {
            self.url(&mut req.name);
        }
        let mut body = None;
        if req.body_kind == "binary" {
            if portable {
                req.body.clear();
            }
        } else if req.body.contains('=')
            && req.headers.iter().any(|h| {
                h.key.eq_ignore_ascii_case("Content-Type")
                    && h.value.split(';').next().is_some_and(|kind| {
                        kind.trim()
                            .eq_ignore_ascii_case("application/x-www-form-urlencoded")
                    })
            })
            && !req.body.trim_start().starts_with(['{', '[', '<'])
        {
            let mut out = String::with_capacity(req.body.len());
            self.parameters(&req.body, &mut out);
            req.body = out;
        } else {
            body = Some(&mut req.body);
        }
        self.contract(&mut req.request_schema, body, models);
        self.contract(&mut req.schema, Some(&mut req.example), models);
        self.documentation(&mut req.description);
        for rule in &mut req.rules {
            // The expected field can hold the *name* of a capture variable.
            if matches!(rule.op.as_str(), "capture" | "exists" | "type") {
                continue;
            }
            if sensitive(&rule.path) || sensitive(&rule.capture) {
                self.mask(&mut rule.expected);
            } else {
                self.text(&mut rule.expected);
            }
        }
    }

    // Filter individual examples, not an entire Markdown document for a single
    // literal header. Preserve line endings and all untouched text verbatim.
    fn documentation(&mut self, text: &mut String) {
        if !text.contains([':', '=', '<']) {
            return;
        }
        let mut output = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches(['\r', '\n']);
            let mut value = DOC_URL
                .replace_all(body, |m: &regex::Captures<'_>| {
                    let mut url = m[0].to_owned();
                    self.url(&mut url);
                    url
                })
                .into_owned();
            self.text(&mut value);
            output.push_str(&value);
            output.push_str(&line[body.len()..]);
        }
        *text = output;
    }

    fn dataset(&mut self, rows: &mut [Vars]) {
        for row in rows {
            for (key, v) in row {
                if sensitive(key) {
                    self.mask(v);
                } else if v.contains("://") && !v.trim_start().starts_with(['{', '[']) {
                    self.url(v);
                } else {
                    self.text(v);
                }
            }
        }
    }

    fn condition(&mut self, variable: &str, value: &mut String, private_inputs: &BTreeSet<&str>) {
        if value.is_empty() || value == PRIVATE {
            return;
        }
        // Unlike request templates, comparison operands are *literal*. Never
        // leave a partial redaction in a condition such as "not equal" that
        // could silently enable a step when reopening the project.
        let key = variable.trim();
        if sensitive(key) || private_inputs.contains(key) || self.known.contains(value) {
            self.mask_literal(value);
            return;
        }
        let mut filtered = value.clone();
        self.documentation(&mut filtered);
        if filtered != *value {
            self.mask_literal(value);
        }
    }

    fn project(&mut self, p: &Project, portable: bool) -> Project {
        // Explicit allowlist so new private fields don't enter a portable archive.
        let mut out = Project {
            id: p.id.clone(),
            name: p.name.clone(),
            description: p.description.clone(),
            active_env: p.active_env.clone(),
            revision: p.revision,
            requests: p.requests.clone(),
            folders: p.folders.clone(),
            modules: p.modules.clone(),
            documents: p.documents.clone(),
            model_modules: p.model_modules.clone(),
            datasets: p.datasets.clone(),
            environments: p.environments.clone(),
            scenarios: p.scenarios.clone(),
            suites: p.suites.clone(),
            models: p.models.clone(),
            ..Default::default()
        };
        for env in &mut out.environments {
            self.rows(&mut env.vars, false, portable);
        }
        for req in &mut out.requests {
            self.request(req, portable, &p.models);
        }
        for scene in &mut out.scenarios {
            self.dataset(&mut scene.data);
        }
        for set in &mut out.datasets {
            self.dataset(&mut set.rows);
        }
        self.documentation(&mut out.description);
        for module in &mut out.modules {
            self.documentation(&mut module.description);
        }
        for doc in &mut out.documents {
            self.documentation(&mut doc.body);
        }
        for model in out.models.values_mut() {
            self.schema(model, false, &p.models);
        }
        // The same definition may run with any environment. Protect private
        // variables even when the active environment does not define them.
        let private_inputs = p
            .environments
            .iter()
            .flat_map(|env| &env.vars)
            .filter(|row| row.secret)
            .map(|row| row.key.trim())
            .chain(
                p.requests
                    .iter()
                    .flat_map(|req| &req.rules)
                    .filter(|rule| sensitive(&rule.path))
                    .map(crate::runner::capture_name),
            )
            .filter(|key| !key.is_empty())
            .collect();
        for option in out.scenarios.iter_mut().flat_map(|s| &mut s.options) {
            for (variable, value) in option.operands_mut() {
                self.condition(variable, value, &private_inputs);
            }
        }
        // An earlier group may compare the same literal under a public
        // alias. Finish collecting known private values before masking aliases.
        if !self.known.is_empty() {
            for option in out.scenarios.iter_mut().flat_map(|s| &mut s.options) {
                for (_, value) in option.operands_mut() {
                    if !value.is_empty() && value != PRIVATE && self.known.contains(value) {
                        *value = PRIVATE.into();
                    }
                }
            }
        }
        out
    }

    fn checked(&mut self, label: &str, value: &mut String) {
        if value.is_empty() {
            return;
        }
        if sensitive(label)
            || self.known.contains(value)
            || self.known.iter().any(|s| s.len() >= 6 && value.contains(s))
        {
            *value = "••••••".into();
        } else {
            self.text(value);
        }
    }
}

/// Redacted copy suitable for export. Local file bindings aren't portable.
pub fn redact(req: &Request) -> Request {
    redact_with_models(req, &Models::new())
}

/// Mask private variables before expansion and drop design-only metadata.
pub(crate) fn redact_for_code(mut draft: Request, models: &Models) -> Request {
    Filter {
        for_code: true,
        ..Default::default()
    }
    .request(&mut draft, true, models);
    draft.request_schema = String::new();
    draft
}

/// Apply privacy annotations from inline schemas and referenced project models.
pub fn redact_with_models(req: &Request, models: &Models) -> Request {
    let mut out = req.clone();
    Filter::default().request(&mut out, true, models);
    out
}

/// Return a portable project with no run results, history or file bindings.
pub fn sanitized(p: &Project) -> Project {
    Filter::default().project(p, true)
}

/// True when the project has literal, session-only inputs. Show this at save time.
pub fn has_private(p: &Project) -> bool {
    let mut filter = Filter::default();
    filter.project(p, false);
    filter.private
}

// An archive of 1,000 requests should not silently multiply a 10 MiB body
// by 1,000. Never truncate a replayable payload; use the same missing-input
// marker as credentials, requiring deliberate re-entry before transmission.
pub(super) fn history_request(req: &Request, models: &Models) -> Request {
    const BODY_BUDGET: usize = 32 * 1024;
    let mut out = Request {
        id: req.id.clone(),
        name: req.name.clone(),
        module_id: req.module_id.clone(),
        quick: req.quick,
        folder: req.folder.clone(),
        method: req.method.clone(),
        url: req.url.clone(),
        headers: req.headers.clone(),
        cookies: req.cookies.clone(),
        // Only needed while filtering the payload, never retained for replay.
        request_schema: req.request_schema.clone(),
        body_kind: req.body_kind.clone(),
        body: if req.body.len() > BODY_BUDGET {
            PRIVATE.into()
        } else {
            req.body.clone()
        },
        form: req.form.clone(),
        auth_kind: req.auth_kind.clone(),
        auth_key: req.auth_key.clone(),
        auth_value: req.auth_value.clone(),
        timeout_ms: req.timeout_ms,
        follow: req.follow,
        rules: req.rules.clone(),
        pre: req.pre.clone(),
        wait_ms: req.wait_ms,
        ..Default::default()
    };
    let mut remaining = BODY_BUDGET.saturating_sub(out.body.len());
    for row in out
        .form
        .iter_mut()
        .chain(&mut out.headers)
        .chain(&mut out.pre)
        .chain(&mut out.cookies)
    {
        if row.value.len() > remaining {
            row.value = PRIVATE.into();
        } else {
            remaining -= row.value.len();
        }
    }
    Filter::default().request(&mut out, true, models);
    out.request_schema = String::new();
    out
}

/// Network error messages may include an expanded URL or a private response.
/// Keep a broad diagnosis; the detailed message remains in the live UI only.
pub(super) fn summary(error: &str) -> String {
    if error.is_empty() {
        return String::new();
    }
    for label in [
        "取消",
        "超时",
        "证书",
        "连接",
        "变量",
        "文件",
        "重定向",
        "断言",
    ] {
        if error.contains(label) {
            return format!("请求未完成（{label}）");
        }
    }
    "请求未完成".into()
}

// Retain only exact skip diagnostics generated by the runner. Other errors
// may contain an expanded URL, response text or condition operands.
fn safe_skip(error: &str) -> bool {
    matches!(
        error,
        "步骤已停用" | "未满足执行条件" | "未进入 ELSE 分支" | "前序数据行未通过，场景已停止"
    ) || error
        .strip_prefix("第 ")
        .and_then(|s| s.strip_suffix(" 步未通过，本行已停止"))
        .is_some_and(|s| {
            s.len() <= 5
                && s.parse::<u16>()
                    .is_ok_and(|n| (1..=10_000).contains(&n) && n.to_string() == s)
        })
}

pub(super) fn local_copy(p: &Project) -> (Project, bool) {
    let mut filter = Filter::default();
    let mut out = filter.project(p, false);
    let private = filter.private;
    let cutoff = now().saturating_sub(MAX_AGE);
    let mut history: Vec<_> = p.history.iter().filter(|h| h.created >= cutoff).collect();
    history.sort_by_key(|h| Reverse(h.created));
    out.history = history
        .into_iter()
        .take(MAX_HISTORY)
        .map(|h| crate::History {
            created: h.created,
            status: h.status,
            size: h.size,
            elapsed_ms: h.elapsed_ms,
            request: history_request(&h.request, &p.models),
            error: summary(&h.error),
        })
        .collect();
    let mut reports: Vec<_> = p.reports.iter().collect();
    reports.sort_by_key(|r| Reverse(r.created));
    out.reports = reports.into_iter().take(MAX_REPORTS).cloned().collect();
    for report in &mut out.reports {
        for step in &mut report.steps {
            if step.state != "skip" || !safe_skip(&step.error) {
                step.error = summary(&step.error);
            }
            for check in &mut step.checks {
                filter.checked(&check.label, &mut check.actual);
                filter.checked(&check.label, &mut check.expected);
            }
        }
    }
    (out, private)
}

/// Sessions are for UI state, not raw credentials. Reject accidentally
/// unsanitized draft requests and environment rows rather than saving a lossy
/// copy of an unknown UI format.
pub(super) fn session_is_safe(v: &Value) -> bool {
    match v {
        Value::Array(items) => items.iter().all(session_is_safe),
        Value::Object(map) => {
            let private_row = v["secret"] == true || v["key"].as_str().is_some_and(sensitive);
            if private_row && v["value"].as_str().is_some_and(needs_mask) {
                return false;
            }
            if v["variable"].as_str().is_some_and(sensitive)
                && v["expected"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s != PRIVATE)
            {
                return false;
            }
            if map.contains_key("method") && map.contains_key("url") {
                let Ok(mut req) = serde_json::from_value::<Request>(v.clone()) else {
                    return false;
                };
                let mut filter = Filter::default();
                filter.request(&mut req, false, &Models::new());
                if filter.private {
                    return false;
                }
            }
            map.iter().all(|(key, value)| {
                !((key == "auth_value" || sensitive(key)) && value.as_str().is_some_and(needs_mask))
                    && session_is_safe(value)
            })
        }
        _ => true,
    }
}
