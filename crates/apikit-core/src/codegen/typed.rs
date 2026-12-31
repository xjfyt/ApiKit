//! Typed client examples. Only trusted template text is emitted as syntax.
use super::Wire;
use std::fmt::Write;

#[derive(Clone, Copy)]
enum Literal {
    Common,
    Swift,
    Kotlin,
}

impl Literal {
    fn quote(self, text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 2);
        out.push('"');
        for ch in text.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '$' if matches!(self, Self::Kotlin) => out.push_str("\\$"),
                '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => {
                    self.unicode(&mut out, ch)
                }
                c if c.is_control() => self.unicode(&mut out, c),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn unicode(self, out: &mut String, ch: char) {
        let n = ch as u32;
        match self {
            Self::Swift => write!(out, "\\u{{{n:x}}}"),
            _ => write!(out, "\\u{n:04x}"),
        }
        .unwrap();
    }
}

// JVM class files limit each string to 65,535 bytes of modified UTF-8.
// Split at character boundaries, including supplementary Unicode scalars.
fn jvm(text: &str, lang: Literal) -> String {
    if text.len() <= 30_000 {
        return lang.quote(text);
    }
    let mut rest = text;
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let n = rest.floor_char_boundary(30_000.min(rest.len()));
        parts.push(lang.quote(&rest[..n]));
        rest = &rest[n..];
    }
    let literals = parts.join(",\n            ");
    match lang {
        Literal::Kotlin => format!("listOf({literals}).joinToString(\"\")"),
        _ => format!("String.join(\"\", {literals})"),
    }
}

pub(super) fn go(w: &Wire) -> String {
    let q = |s: &str| Literal::Common.quote(s);
    let method = q(&w.method);
    let url = q(&w.url);
    let mut headers = String::new();
    for (name, value) in &w.headers {
        writeln!(headers, "    req.Header.Add({}, {})", q(name), q(value)).unwrap();
    }
    let (import, body) = match &w.body {
        Some(s) => ("    \"strings\"\n", format!("strings.NewReader({})", q(s))),
        None => ("", "nil".to_owned()),
    };
    let timeout = w.timeout_ms;
    format!(
        r#"package main

import (
    "io"
    "log"
    "net/http"
    "os"
{import}    "time"
)

func main() {{
    client := &http.Client{{
        Timeout: {timeout} * time.Millisecond,
        CheckRedirect: func(*http.Request, []*http.Request) error {{
            return http.ErrUseLastResponse
        }},
    }}
    url := {url}
    req, err := http.NewRequest({method}, url, {body})
    if err != nil {{
        log.Fatal(err)
    }}
{headers}    resp, err := client.Do(req)
    if err != nil {{
        log.Fatal(err)
    }}
    defer resp.Body.Close()
    if _, err := io.Copy(os.Stdout, resp.Body); err != nil {{
        log.Print(err)
    }}
}}"#
    )
}

pub(super) fn java(w: &Wire) -> String {
    let q = |s: &str| jvm(s, Literal::Common);
    let method = q(&w.method);
    let url = q(&w.url);
    let mut headers = String::new();
    for (name, value) in &w.headers {
        writeln!(headers, "            .header({}, {})", q(name), q(value)).unwrap();
    }
    let body = match &w.body {
        Some(s) => format!("HttpRequest.BodyPublishers.ofString({})", q(s)),
        None => "HttpRequest.BodyPublishers.noBody()".to_owned(),
    };
    let timeout = w.timeout_ms;
    format!(
        r#"import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.time.Duration;

class Main {{
    public static void main(String[] args) throws Exception {{
        var client = HttpClient.newBuilder()
            .followRedirects(HttpClient.Redirect.NEVER)
            .build();
        var body = {body};
        var request = HttpRequest.newBuilder()
            .uri(URI.create({url}))
            .timeout(Duration.ofMillis({timeout}L))
{headers}            .method({method}, body)
            .build();
        var response = client.send(request, HttpResponse.BodyHandlers.ofString());
        System.out.println(response.body());
    }}
}}"#
    )
}

pub(super) fn csharp(w: &Wire) -> String {
    let q = |s: &str| Literal::Common.quote(s);
    let method = q(&w.method);
    let url = q(&w.url);
    let mut headers = String::new();
    let mut needs_content = w.body.is_some();
    for (name, value) in &w.headers {
        let is_content = matches!(
            name.to_ascii_lowercase().as_str(),
            "content-disposition"
                | "content-encoding"
                | "content-language"
                | "content-length"
                | "content-location"
                | "content-md5"
                | "content-range"
                | "content-type"
                | "expires"
                | "last-modified"
                | "allow"
        );
        needs_content |= is_content;
        let owner = if is_content {
            "request.Content"
        } else {
            "request"
        };
        writeln!(
            headers,
            "{owner}.Headers.TryAddWithoutValidation({}, {});",
            q(name),
            q(value)
        )
        .unwrap();
    }
    let mut body = String::new();
    if needs_content {
        let literal = q(w.body.as_deref().unwrap_or_default());
        writeln!(
            body,
            "request.Content = new ByteArrayContent(Encoding.UTF8.GetBytes({literal}));"
        )
        .unwrap();
    }
    let timeout = w.timeout_ms;
    format!(
        r#"using System;
using System.Net.Http;
using System.Text;

using var handler = new HttpClientHandler {{
    AllowAutoRedirect = false,
    UseCookies = false
}};
using var client = new HttpClient(handler) {{
    Timeout = TimeSpan.FromMilliseconds({timeout})
}};
using var request = new HttpRequestMessage(
    new HttpMethod({method}), {url});
{body}{headers}using var response = await client.SendAsync(request);
Console.WriteLine(await response.Content.ReadAsStringAsync());"#
    )
}

pub(super) fn swift(w: &Wire) -> String {
    let q = |s: &str| Literal::Swift.quote(s);
    let method = q(&w.method);
    let url = q(&w.url);
    let mut fields = String::new();
    for (name, value) in &w.headers {
        writeln!(
            fields,
            "request.addValue({}, forHTTPHeaderField: {})",
            q(value),
            q(name)
        )
        .unwrap();
    }
    if let Some(s) = &w.body {
        writeln!(fields, "request.httpBody = Data({}.utf8)", q(s)).unwrap();
    }
    let timeout = w.timeout_ms;
    format!(
        r#"import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

final class StopRedirects: NSObject, URLSessionTaskDelegate {{
    func urlSession(
        _ session: URLSession, task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) {{
        completionHandler(nil)
    }}
}}

guard let url = URL(string: {url}) else {{
    throw URLError(.badURL)
}}
var request = URLRequest(url: url)
request.httpMethod = {method}
request.timeoutInterval = {timeout} / 1000.0
request.httpShouldHandleCookies = false
{fields}let session = URLSession(
    configuration: .ephemeral, delegate: StopRedirects(), delegateQueue: nil)
defer {{ session.finishTasksAndInvalidate() }}
let (data, _) = try await session.data(for: request)
print(String(decoding: data, as: UTF8.self))"#
    )
}

pub(super) fn kotlin(w: &Wire) -> String {
    let q = |s: &str| jvm(s, Literal::Kotlin);
    let method = q(&w.method);
    let url = q(&w.url);
    let mut headers = String::new();
    for (name, value) in &w.headers {
        writeln!(headers, "        .addHeader({}, {})", q(name), q(value)).unwrap();
    }
    let mut body = w.body.as_deref();
    if body.is_none()
        && matches!(
            w.method.as_str(),
            "POST" | "PUT" | "PATCH" | "PROPPATCH" | "REPORT"
        )
    {
        body = Some("");
    }
    let (import, data) = match body {
        Some(s) => (
            "import okhttp3.RequestBody.Companion.toRequestBody\n",
            format!("{}.toByteArray().toRequestBody()", q(s)),
        ),
        None => ("", "null".to_owned()),
    };
    let timeout = w.timeout_ms;
    format!(
        r#"import okhttp3.OkHttpClient
import okhttp3.Request
{import}import java.util.concurrent.TimeUnit

fun main() {{
    val client = OkHttpClient.Builder()
        .followRedirects(false)
        .retryOnConnectionFailure(false)
        .callTimeout({timeout}L, TimeUnit.MILLISECONDS)
        .build()
    val body = {data}
    val request = Request.Builder()
        .url({url})
{headers}        .method({method}, body)
        .build()
    client.newCall(request).execute().use {{ response ->
        println(response.body?.string().orEmpty())
    }}
}}"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolations_remain_data() {
        assert_eq!(Literal::Kotlin.quote("${value}"), r#""\${value}""#);
        assert_eq!(Literal::Swift.quote("\\(value)"), r#""\\(value)""#);
        assert_eq!(Literal::Swift.quote("\n\u{1f}"), r#""\n\u{1f}""#);
        assert_eq!(Literal::Common.quote("a\t\r\"\u{85}"), r#""a\t\r\"\u0085""#);
    }

    #[test]
    fn oversized_jvm_strings_split_on_character_boundaries() {
        let text = "📦".repeat(16_000);
        for lang in [Literal::Kotlin, Literal::Common] {
            let code = jvm(&text, lang);
            assert_eq!(code.matches('📦').count(), 16_000);
            assert_eq!(code.matches(",\n").count(), 2);
        }
    }

    #[test]
    fn repeated_headers_timeout_and_body_survive_in_every_client() {
        let wire = Wire {
            method: "POST".into(),
            url: "https://example.test/data?p=1&p=2".into(),
            headers: vec![
                ("X-Sample".into(), "first".into()),
                ("X-Sample".into(), "second".into()),
                ("Content-Type".into(), "text/plain".into()),
            ],
            body: Some("可重复\r\n".into()),
            timeout_ms: 1234,
        };
        for code in [
            go(&wire),
            java(&wire),
            csharp(&wire),
            swift(&wire),
            kotlin(&wire),
        ] {
            assert!(code.contains(&wire.url));
            assert_eq!(code.matches("X-Sample").count(), 2);
            assert!(code.contains("1234"));
            assert!(code.contains("可重复\\r\\n"));
        }
        assert!(csharp(&wire).contains("request.Content.Headers."));
        let mut no_body = wire;
        no_body.body = None;
        assert!(kotlin(&no_body).contains(r#""".toByteArray()"#));
        assert!(!go(&no_body).contains("strings"));
    }
}
