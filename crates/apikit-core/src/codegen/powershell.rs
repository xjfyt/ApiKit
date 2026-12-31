use super::Wire;
use std::fmt::Write;

// PowerShell treats typographic quotes as delimiters too. Encode them as
// Unicode escapes so the request remains data even when pasted interactively.
fn literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '`' | '"' | '$' => {
                out.push('`');
                out.push(c);
            }
            '\n' => out.push_str("`n"),
            '\r' => out.push_str("`r"),
            '\t' => out.push_str("`t"),
            c if c.is_control()
                || matches!(c, '\u{2018}'..='\u{201f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                let _ = write!(out, "`u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(super) fn powershell(w: &Wire) -> String {
    let mut code = format!(
        "#requires -Version 7.0\n$request = @{{\n    Uri = {}\n    CustomMethod = {}\n    MaximumRedirection = 0\n    SkipHttpErrorCheck = $true\n    TimeoutSec = {}\n",
        literal(&w.url),
        literal(&w.method),
        w.timeout_ms.div_ceil(1000).max(1)
    );
    // Hashtable keys are case insensitive. Keep first spelling and order.
    let mut headers = super::script::merged(w);
    if let Some(i) = headers
        .iter()
        .position(|(k, _)| k.eq_ignore_ascii_case("content-type"))
    {
        let _ = writeln!(code, "    ContentType = {}", literal(&headers.remove(i).1));
    }
    if !headers.is_empty() {
        code.push_str("    Headers = @{\n");
        for (k, v) in headers {
            let _ = writeln!(code, "        {} = {}", literal(k), literal(&v));
        }
        code.push_str("    }\n");
    }
    if let Some(body) = &w.body {
        let _ = writeln!(
            code,
            "    Body = [Text.Encoding]::UTF8.GetBytes({})",
            literal(body)
        );
    }
    code.push_str("}\nif ((Get-Command Invoke-WebRequest).Parameters.ContainsKey('OperationTimeoutSeconds')) {\n    $request.OperationTimeoutSeconds = $request.TimeoutSec\n}\n\n$response = Invoke-WebRequest @request\n$response.StatusCode\n$response.Content");
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping_and_utf8_preserve_request_text() {
        assert_eq!(
            literal("“$x” ‘$(1)’\r\n`\"中文"),
            "\"`u{201c}`$x`u{201d} `u{2018}`$(1)`u{2019}`r`n```\"中文\""
        );
        let mut wire = Wire {
            method: "PROPFIND".into(),
            url: "https://example.test/?id=1&id=2".into(),
            headers: vec![
                ("content-Type".into(), "text/plain".into()),
                ("X-Id".into(), "one".into()),
                ("x-ID".into(), "two".into()),
            ],
            body: Some("中文".into()),
            timeout_ms: 1501,
        };
        let code = powershell(&wire);
        assert!(code.contains("TimeoutSec = 2\n"));
        assert!(code.contains("MaximumRedirection = 0"));
        assert!(code.contains("CustomMethod = \"PROPFIND\""));
        assert!(code.contains("ContentType = \"text/plain\""));
        assert!(code.contains("\"X-Id\" = \"one, two\""));
        assert!(code.contains("[Text.Encoding]::UTF8.GetBytes(\"中文\")"));
        wire.body = None;
        wire.headers.clear();
        let empty = powershell(&wire);
        assert!(!empty.contains("Body =") && !empty.contains("Headers ="));
    }
}
