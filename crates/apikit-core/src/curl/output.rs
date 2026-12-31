use super::{FORM, encode_form, valid_header};
use crate::{Request, store};
use serde_json::Value;
use std::collections::BTreeMap;

fn quote(s: &str) -> String {
    // Opening another single-quoted segment after an escaped apostrophe also
    // preserves newlines, backticks and dollar signs without interpolation.
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn header(out: &mut Vec<String>, name: &str, value: &str) {
    // curl treats '-H @path' as an instruction to load local headers.
    if !valid_header(name, value) {
        return;
    }
    let line = if value.is_empty() {
        format!("{name};")
    } else {
        format!("{name}: {value}")
    };
    out.push(format!("-H {}", quote(&line)));
}

/// Copy a portable, redacted Bash command, never including local file paths.
/// Unsupported inputs yield a comment instead of a partially runnable command.
pub fn export(req: &Request) -> String {
    export_with_models(req, &BTreeMap::new())
}

/// Resolve project schemas locally before masking values for a shared command.
/// An unresolved reference hides its data branch, leaving public peers intact.
pub fn export_with_models(req: &Request, models: &BTreeMap<String, Value>) -> String {
    let r = store::redact_for_code(req.clone(), models);
    if r.body_kind == "binary"
        || (r.body_kind == "multipart" && r.form.iter().any(|f| f.enabled && f.file))
    {
        return "# 此请求包含本地附件，无法安全复制为 cURL。".into();
    }
    if r.url.is_empty()
        || !(r.url.to_ascii_lowercase().starts_with("http://")
            || r.url.to_ascii_lowercase().starts_with("https://")
            || r.url.starts_with("{{")
            || r.url.starts_with('/'))
    {
        return "# 请先填写 HTTP(S) 地址。".into();
    }
    if r.headers
        .iter()
        .any(|h| h.enabled && !h.key.is_empty() && !valid_header(&h.key, &h.value))
        || r.auth_kind == "api-key" && !valid_header(&r.auth_key, &r.auth_value)
    {
        return "# 请求头无效，请先检查名称和内容。".into();
    }
    let target = if r.url.starts_with('/') {
        format!("{{{{baseUrl}}}}{}", r.url)
    } else {
        r.url
    };
    let mut out = vec![format!("curl --globoff --url {}", quote(&target))];
    if r.method == "HEAD" {
        out.push("--head".into())
    } else if !r.method.is_empty() {
        out.push(format!("-X {}", quote(&r.method)))
    }
    if r.follow {
        out.push("--location".into())
    }
    if r.timeout_ms > 0 {
        out.push(format!("--max-time {}", r.timeout_ms as f64 / 1000.))
    }
    for row in r.headers.iter().filter(|h| h.enabled && !h.key.is_empty()) {
        if r.body_kind != "multipart" || !row.key.eq_ignore_ascii_case("content-type") {
            header(&mut out, &row.key, &row.value);
        }
    }
    if !r
        .headers
        .iter()
        .any(|h| h.enabled && h.key.eq_ignore_ascii_case("content-type"))
    {
        match r.body_kind.as_str() {
            "json" => header(&mut out, "Content-Type", "application/json"),
            "xml" => header(&mut out, "Content-Type", "application/xml"),
            "text" => header(&mut out, "Content-Type", "text/plain; charset=utf-8"),
            "form" => header(&mut out, "Content-Type", FORM),
            _ => {}
        }
    }
    match r.auth_kind.as_str() {
        "basic" => out.push(format!(
            "--user {}",
            quote(&format!("{}:{}", r.auth_key, r.auth_value))
        )),
        "bearer" => header(
            &mut out,
            "Authorization",
            &format!("Bearer {}", r.auth_value),
        ),
        "api-key" => header(&mut out, &r.auth_key, &r.auth_value),
        _ => {}
    }
    for cookie in r.cookies.iter().filter(|c| c.enabled && !c.key.is_empty()) {
        out.push(format!(
            "--cookie {}",
            quote(&format!("{}={}", cookie.key, cookie.value))
        ));
    }
    match r.body_kind.as_str() {
        "form" => out.push(format!("--data-raw {}", quote(&encode_form(&r.form)))),
        "multipart" => {
            for row in r.form.iter().filter(|f| f.enabled && !f.key.is_empty()) {
                out.push(format!(
                    "--form-string {}",
                    quote(&format!("{}={}", row.key, row.value))
                ));
            }
        }
        "text" | "json" | "xml" => out.push(format!("--data-raw {}", quote(&r.body))),
        _ => {}
    }
    out.join(" \\\n  ")
}
