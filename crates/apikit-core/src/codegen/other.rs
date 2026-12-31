use super::Wire;
use std::{collections::HashSet, fmt::Write};

// PHP and Ruby double-quoted literals share byte escapes, but differ in
// the character starting an interpolation. Keep UTF-8 text readable.
fn quoted(s: &str, interpolation: char) -> String {
    let mut literal = String::with_capacity(s.len() + 2);
    literal.push('"');
    for c in s.chars() {
        match c {
            '\r' => literal.push_str("\\r"),
            '\n' => literal.push_str("\\n"),
            '\t' => literal.push_str("\\t"),
            c if c == '"' || c == '\\' || c == interpolation => {
                literal.push('\\');
                literal.push(c);
            }
            c if c.is_control()
                || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                for b in c.encode_utf8(&mut [0; 4]).bytes() {
                    let _ = write!(literal, "\\x{b:02X}");
                }
            }
            c => literal.push(c),
        }
    }
    literal.push('"');
    literal
}

pub(super) fn php(w: &Wire) -> String {
    let quote = |s: &str| quoted(s, '$');
    let mut code = format!(
        "<?php\n$ch = curl_init({});\n$options = [\n    CURLOPT_CUSTOMREQUEST => {},\n    CURLOPT_RETURNTRANSFER => true,\n    CURLOPT_FOLLOWLOCATION => false,\n    CURLOPT_TIMEOUT_MS => {},\n",
        quote(&w.url),
        quote(&w.method),
        w.timeout_ms
    );
    if w.method == "HEAD" {
        code.push_str("    CURLOPT_NOBODY => true,\n");
    }
    if !w.headers.is_empty() {
        code.push_str("    CURLOPT_HTTPHEADER => [\n");
        for (k, v) in &w.headers {
            // A trailing colon instructs libcurl to suppress the header.
            let field = if v.is_empty() {
                format!("{k};")
            } else {
                format!("{k}: {v}")
            };
            let _ = writeln!(code, "        {},", quote(&field));
        }
        code.push_str("    ],\n");
    }
    if let Some(body) = &w.body {
        let _ = writeln!(code, "    CURLOPT_POSTFIELDS => {},", quote(body));
    }
    code.push_str(
        r#"];
if (!curl_setopt_array($ch, $options)) {
    throw new RuntimeException('Could not configure cURL');
}
$response = curl_exec($ch);
if ($response === false) {
    throw new RuntimeException(curl_error($ch));
}
echo curl_getinfo($ch, CURLINFO_HTTP_CODE), "\n", $response;"#,
    );
    code
}

pub(super) fn rust(w: &Wire) -> String {
    // Debug for str produces a double-quoted Rust literal, including escaping
    // controls and backslashes. User text is never part of a format string.
    let method = match w.method.as_str() {
        "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "CONNECT" | "OPTIONS" | "TRACE" | "PATCH" => {
            format!("Method::{}", w.method)
        }
        other => format!("Method::from_bytes({other:?}.as_bytes())?"),
    };
    let mut code = format!(
        r#"// cargo add reqwest@0.12
// cargo add tokio@1 --features macros,rt-multi-thread
use reqwest::{{Client, Method, redirect::Policy}};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {{
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_millis({}))
        .build()?;
    let response = client
        .request({method}, {:?})
"#,
        w.timeout_ms, w.url
    );
    for (key, value) in &w.headers {
        let _ = writeln!(code, "        .header({key:?}, {value:?})");
    }
    if let Some(body) = &w.body {
        let _ = writeln!(code, "        .body({body:?})");
    }
    code.push_str(
        r#"        .send()
        .await?;
    println!("{}", response.status());
    println!("{}", response.text().await?);
    Ok(())
}"#,
    );
    code
}

pub(super) fn ruby(w: &Wire) -> String {
    let quote = |s: &str| quoted(s, '#');
    let mut code = format!(
        r#"require "net/http"
require "uri"

uri = URI({})
http = Net::HTTP.new(uri.hostname, uri.port, nil)
http.use_ssl = uri.scheme == "https"
http.open_timeout = http.read_timeout = http.write_timeout = {} / 1000.0
http.max_retries = 0

request = Net::HTTPGenericRequest.new(
  {}, {}, {}, uri.request_uri
)
"#,
        quote(&w.url),
        w.timeout_ms,
        quote(&w.method),
        w.body.is_some(),
        w.method != "HEAD"
    );
    let mut seen = HashSet::new();
    for (k, v) in &w.headers {
        let (key, value) = (quote(k), quote(v));
        if seen.insert(k.to_ascii_lowercase()) {
            let _ = writeln!(code, "request[{key}] = {value}");
        } else {
            let _ = writeln!(code, "request.add_field({key}, {value})");
        }
    }
    if let Some(body) = &w.body {
        let _ = writeln!(code, "request.body = {}", quote(body));
    }
    code.push_str("\nresponse = http.request(request)\nputs response.code, response.body");
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Wire {
        Wire {
            method: "POST".into(),
            url: "https://example.test/items?tag=a&tag=b".into(),
            headers: vec![
                ("X-Tag".into(), "one".into()),
                ("x-tag".into(), "two".into()),
                ("X-Empty".into(), String::new()),
            ],
            body: Some("中文\r\n\"\\$id #{name}\0".into()),
            timeout_ms: 5250,
        }
    }

    #[test]
    fn literals_and_headers_are_preserved() {
        let req = example();
        let p = php(&req);
        assert!(p.contains(r#""中文\r\n\"\\\$id #{name}\x00""#));
        assert!(p.contains(r#""X-Empty;""#));
        let rb = ruby(&req);
        assert!(rb.contains(r#""中文\r\n\"\\$id \#{name}\x00""#));
        assert!(rb.contains(r#"request.add_field("x-tag", "two")"#));
        let rs = rust(&req);
        assert!(rs.contains(r#".body("中文\r\n\"\\$id #{name}\0")"#));
        assert_eq!(rs.matches(".header(").count(), 3);
        for code in [p, rb, rs] {
            assert!(code.contains("tag=a&tag=b"));
            assert!(code.contains("5250"));
            assert!(!code.contains(['\r', '\0']));
        }
    }

    #[test]
    fn header_only_examples_do_not_send_body() {
        let mut req = example();
        req.method = "HEAD".into();
        req.body = None;
        assert!(php(&req).contains("CURLOPT_NOBODY => true"));
        assert!(!php(&req).contains("CURLOPT_POSTFIELDS"));
        assert!(ruby(&req).contains(r#""HEAD", false, false"#));
        assert!(!rust(&req).contains(".body("));
        req.method = "PROPFIND".into();
        assert!(rust(&req).contains(r#"Method::from_bytes("PROPFIND".as_bytes())?"#));
    }
}
