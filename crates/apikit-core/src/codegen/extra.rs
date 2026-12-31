//! Non-executing client templates. All inputs come from the same redacted
//! request projection as the other languages.
use super::{
    Wire,
    script::{bash, merged, quote},
};
use std::fmt::Write;
use url::{Position, Url};

pub(super) fn http(w: &Wire) -> String {
    // Wire::prepare has already validated and normalized this HTTP(S) URL.
    let url = Url::parse(&w.url).expect("validated HTTP(S) URL");
    let host = &url[Position::BeforeHost..Position::AfterPort];
    let target = &url[Position::BeforePath..];
    let mut text = format!("{} {target} HTTP/1.1\r\nHost: {host}\r\n", w.method);
    for (name, value) in &w.headers {
        let _ = write!(text, "{name}: {value}\r\n");
    }
    if let Some(body) = &w.body {
        let _ = write!(text, "Content-Length: {}\r\n\r\n{body}", body.len());
    } else {
        if matches!(w.method.as_str(), "POST" | "PUT" | "PATCH") {
            text.push_str("Content-Length: 0\r\n");
        }
        text.push_str("\r\n");
    }
    text
}

pub(super) fn http_client(w: &Wire) -> String {
    let client = if w.url.starts_with("https:") {
        "HTTPSConnection"
    } else {
        "HTTPConnection"
    };
    let mut code = format!(
        r#"from http.client import {client}
from urllib.parse import urlsplit

url = {}
parts = urlsplit(url)
target = parts.path + ("?" + parts.query if "?" in url else "")
conn = {client}(parts.hostname, parts.port, timeout={})
try:
    conn.putrequest({}, target, skip_accept_encoding=True)
"#,
        quote(&w.url),
        w.timeout_ms as f64 / 1000.0,
        quote(&w.method),
    );
    for (k, v) in &w.headers {
        let _ = writeln!(
            code,
            "    conn.putheader({}, {}.encode(\"utf-8\"))",
            quote(k),
            quote(v)
        );
    }
    if let Some(body) = &w.body {
        let _ = writeln!(code, "    body = {}.encode(\"utf-8\")", quote(body));
        code.push_str(
            "    conn.putheader(\"Content-Length\", str(len(body)))\n    conn.endheaders(body)\n",
        );
    } else {
        if matches!(w.method.as_str(), "POST" | "PUT" | "PATCH") {
            code.push_str("    conn.putheader(\"Content-Length\", \"0\")\n");
        }
        code.push_str("    conn.endheaders()\n");
    }
    code.push_str("    response = conn.getresponse()\n    print(response.status)\n    print(response.read().decode(\"utf-8\", errors=\"replace\"))\nfinally:\n    conn.close()");
    code
}

pub(super) fn httpie(w: &Wire) -> String {
    let mut parts = vec![
        "http --ignore-stdin --ignore-netrc".to_owned(),
        format!("--timeout={}", w.timeout_ms as f64 / 1000.0),
    ];
    // Never allow a request body to become a path, CLI option or HTTPie
    // request item. Header item operators are separately validated.
    if let Some(body) = &w.body {
        parts.push(format!("--raw={}", bash(body)));
    }
    parts.push(format!("{} {}", w.method, bash(&w.url)));
    for (name, value) in merged(w) {
        let item = if value.is_empty() {
            format!("{name};")
        } else {
            format!("{name}:{value}")
        };
        parts.push(bash(&item));
    }
    parts.join(" \\\n  ")
}

pub(super) fn wget(w: &Wire) -> String {
    let mut parts = vec![
        "wget --output-document=- --server-response".to_owned(),
        "--tries=1 --max-redirect=0 --no-netrc".to_owned(),
        format!("--timeout={}", w.timeout_ms as f64 / 1000.0),
        format!("--method={}", bash(&w.method)),
    ];
    for (name, value) in merged(w) {
        parts.push(format!("--header={}", bash(&format!("{name}: {value}"))));
    }
    if let Some(body) = &w.body {
        parts.push(format!("--body-data={}", bash(body)));
    }
    parts.push(format!("-- {}", bash(&w.url)));
    parts.join(" \\\n  ")
}
