use super::Wire;
use std::fmt::Write;

pub(super) fn bash(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub(super) fn curl(w: &Wire) -> String {
    // --data-raw and a validated header name keep an initial @ literal.
    let mut parts = vec![
        format!("curl --globoff --url {}", bash(&w.url)),
        if w.method == "HEAD" {
            "--head".to_owned()
        } else {
            format!("--request {}", bash(&w.method))
        },
        format!("--max-time {}", w.timeout_ms as f64 / 1000.0),
    ];
    for (k, v) in &w.headers {
        let field = if v.is_empty() {
            format!("{k};")
        } else {
            format!("{k}: {v}")
        };
        parts.push(format!("--header {}", bash(&field)));
    }
    if let Some(body) = &w.body {
        parts.push(format!("--data-raw {}", bash(body)));
    }
    parts.join(" \\\n  ")
}

// JSON string literals are valid Python and JS. Escape HTML tag starts and
// Unicode line separators too, so a pasted example remains a single literal.
pub(super) fn quote(s: &str) -> String {
    serde_json::Value::String(s.to_owned())
        .to_string()
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub(super) fn merged(w: &Wire) -> Vec<(&str, String)> {
    let mut headers: Vec<(&str, String)> = Vec::new();
    for (k, v) in &w.headers {
        if let Some((_, value)) = headers
            .iter_mut()
            .find(|(name, _)| k.eq_ignore_ascii_case(name))
        {
            value.push_str(", ");
            value.push_str(v);
        } else {
            headers.push((k, v.clone()));
        }
    }
    headers
}

pub(super) fn python(w: &Wire) -> String {
    let mut code = format!(
        "# pip install requests\nimport requests\n\nurl = {}\n",
        quote(&w.url)
    );
    if !w.headers.is_empty() {
        code.push_str("headers = {\n");
        for (k, v) in merged(w) {
            let _ = writeln!(code, "    {}: {},", quote(k), quote(&v));
        }
        code.push_str("}\n");
    }
    if let Some(body) = &w.body {
        let _ = writeln!(code, "body = {}.encode(\"utf-8\")", quote(body));
    }
    let _ = writeln!(
        code,
        "\nresponse = requests.request(\n    {}, url,",
        quote(&w.method)
    );
    if !w.headers.is_empty() {
        code.push_str("    headers=headers,\n");
    }
    if w.body.is_some() {
        code.push_str("    data=body,\n");
    }
    let _ = write!(
        code,
        "    timeout={},\n    allow_redirects=False,\n)\nprint(response.status_code)\nprint(response.text)",
        w.timeout_ms as f64 / 1000.0
    );
    code
}

pub(super) fn fetch(w: &Wire) -> String {
    let mut code = format!(
        "const url = {};\n\nfetch(url, {{\n  method: {},\n",
        quote(&w.url),
        quote(&w.method)
    );
    if !w.headers.is_empty() {
        code.push_str("  headers: [\n");
        for (k, v) in &w.headers {
            let _ = writeln!(code, "    [{}, {}],", quote(k), quote(v));
        }
        code.push_str("  ],\n");
    }
    if let Some(body) = &w.body {
        let _ = writeln!(code, "  body: {},", quote(body));
    }
    let _ = writeln!(code, "  signal: AbortSignal.timeout({}),", w.timeout_ms);
    code.push_str("  credentials: \"omit\",\n  redirect: \"manual\",\n})\n  .then(async response => {\n    console.log(response.status, await response.text());\n  })\n  .catch(console.error);");
    code
}

pub(super) fn axios(w: &Wire) -> String {
    let mut code = format!(
        "// npm install axios\nconst axios = require(\"axios\");\n\naxios({{\n  method: {},\n  url: {},\n",
        quote(&w.method),
        quote(&w.url)
    );
    if !w.headers.is_empty() {
        code.push_str("  headers: Object.fromEntries([\n");
        for (k, v) in merged(w) {
            let _ = writeln!(code, "    [{}, {}],", quote(k), quote(&v));
        }
        code.push_str("  ]),\n");
    }
    if let Some(body) = &w.body {
        let _ = writeln!(
            code,
            "  data: {},\n  transformRequest: [value => value],",
            quote(body)
        );
    }
    let _ = writeln!(code, "  timeout: {},", w.timeout_ms);
    code.push_str("  maxRedirects: 0,\n  validateStatus: () => true,\n})\n  .then(response => console.log(response.status, response.data))\n  .catch(console.error);");
    code
}
