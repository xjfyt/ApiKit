//! Conservative checks for free text left after structured export redaction.
//! These heuristics do not replace explicit secret fields or network checks.
use super::public_host::{eligible_domain, public};
use crate::store::sensitive;
use percent_encoding::percent_decode_str;
use regex::Regex;
use std::{net::IpAddr, sync::LazyLock};
use url::{Host, Url};

static LOCAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?x)
        (?i:\bfile:/|\blocalhost\b|\.(?:localhost|localdomain|internal|lan|local|home|arpa)\b|\[::\])
      | (?:^|[^a-zA-Z0-9_/])(?:
            /(?:Users|Volumes|Library|Applications|home|var|private|tmp|root|etc|opt|mnt|srv|run|usr|dev)/
          | ~/|\$HOME/|(?i:%(?:USERPROFILE|APPDATA|LOCALAPPDATA|TEMP)%[/\\])
          | [a-zA-Z]:[/\\]|\\\\[a-zA-Z0-9_.-]+\\
        )
      | (?i:-----BEGIN\ (?:[A-Z0-9]+\ )*(?:PRIVATE\ KEY|CERTIFICATE)-----)
      | \b(?:sk-[a-zA-Z0-9_-]{16,}|gh[pousr]_[a-zA-Z0-9]{20,}|github_pat_[a-zA-Z0-9_]{20,}|eyJ[\w-]+\.[\w-]+\.[\w-]+)
    "#).unwrap()
});

static AUTHORITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(?:https?|wss?|s?ftp|ssh)://[^\s/?#<>"'()]+"#).unwrap());

static IPV4: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:[0-9]{1,3}\.){3}[0-9]{1,3}").unwrap());

fn local_host(text: &str) -> bool {
    if text.contains(':') {
        for found in AUTHORITY.find_iter(text) {
            let raw = found.as_str().trim_end_matches(['.', ',', ';', '。', '，']);
            if raw.contains("{{") {
                continue;
            }
            if let Ok(url) = Url::parse(raw)
                && (!url.username().is_empty()
                    || url.password().is_some()
                    || match url.host() {
                        Some(Host::Domain(host)) => !eligible_domain(host),
                        Some(Host::Ipv4(ip)) => !public(ip.into()),
                        Some(Host::Ipv6(ip)) => !public(ip.into()),
                        None => false,
                    })
            {
                return true;
            }
        }
        if text
            .split(|c: char| !c.is_ascii_hexdigit() && c != ':')
            .any(|s| {
                s.len() > 2 && s.contains(':') && s.parse::<IpAddr>().is_ok_and(|ip| !public(ip))
            })
        {
            return true;
        }
    }
    text.contains('.')
        && IPV4
            .find_iter(text)
            .any(|part| part.as_str().parse::<IpAddr>().is_ok_and(|ip| !public(ip)))
}

static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)([\w-]+)["']?\s*[:=]\s*["']?\s*|\b(?:bearer|basic)\s+"#).unwrap()
});
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)^(?:(?:basic|bearer|token)\s+)?\{\{[^{}\r\n]+\}\}(?:$|[\s"'&,;)}\]])"#)
        .unwrap()
});

fn literal_secret(text: &str) -> bool {
    if !text.contains([':', '=', ' ', '\t', '\n', '\r']) {
        return false;
    }
    ASSIGNMENT.captures_iter(text).any(|m| {
        if m.get(1).is_some_and(|key| !sensitive(key.as_str())) {
            return false;
        }
        let value = &text[m.get(0).unwrap().end()..];
        if m[0].trim().eq_ignore_ascii_case("basic") {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let token = value
                .split(|c: char| !c.is_ascii_alphanumeric() && !"+/=".contains(c))
                .next()
                .unwrap_or("");
            return STANDARD.decode(token).is_ok_and(|v| v.contains(&b':'));
        }
        !value.is_empty()
            && !value.starts_with(['"', '\'', '['])
            && (!value.starts_with('{') || value.starts_with("{{"))
            && !REFERENCE.is_match(value)
    })
}

/// Check raw text and URL-encoded paths or credentials embedded in examples.
pub(super) fn private(text: &str) -> bool {
    fn matches(text: &str) -> bool {
        LOCAL.is_match(text) || local_host(text) || literal_secret(text)
    }
    !text.is_empty()
        && (matches(text)
            || (text.contains('%') && matches(&percent_decode_str(text).decode_utf8_lossy())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_local_details_in_free_text() {
        for text in [
            "示例 /Users/test/project.json",
            "file:///public/foo",
            "path=%2Fhome%2Fdemo%2Fx",
            "$HOME/.config/test",
            r"%APPDATA%\local\test",
            r"C:\Users\test\key.pem",
            r"\\share\files\key",
            "记录 192.168.10.1:8443",
            "http://127.1:8080/",
            "ws://intranet/",
            "dev.localhost",
            "http://[::1]/v1",
            "[fe80::12%25en0]",
            "http%3A%2F%2Flocalhost%2F",
            "http://demo:example@api.example.com",
            "-----BEGIN PRIVATE KEY-----",
            "-----BEGIN CERTIFICATE-----",
            "Bearer demo-secret",
            "Authorization: Basic ZGVtbw==",
            "Basic dGVzdDp0ZXN0",
            "X-Api-Key=demo",
            r#"{"password":"example"}"#,
        ] {
            assert!(private(text), "{text}");
        }
    }

    #[test]
    fn keeps_routes_schemas_and_templates() {
        for text in [
            "/users",
            "https://example.com",
            "{'type':'string'}",
            "http://api.example.org/?password={{__APIKIT_PRIVATE__}}",
            "GET https://api.example.com/users",
            "https://service.test/list?limit=5",
            "{{baseUrl}}/users",
            "https://{{host}}:{{port}}/api",
            "{{token}}",
            "{{__APIKIT_PRIVATE__}}",
            "Bearer {{token}}",
            "Basic Auth",
            "Authorization: Bearer {{session}}",
            "https://app.example/path?token={{__APIKIT_PRIVATE__}}&limit=5",
            r#"{"password":{"type":"string"},"api_key":"{{key}}"}"#,
            "2026-12-31T12:30:00Z",
        ] {
            assert!(!private(text), "{text}");
        }
    }
}
