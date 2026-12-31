//! Keep only a bounded, credential-filtered display copy. A malformed argument
//! often denotes an in-flight tool delta: do not wait for valid JSON to mask it.

use super::{Value, parse_json};
use crate::store::sensitive;
use regex::Regex;
use std::sync::LazyLock;

pub(super) const BODY: usize = 8192;
const MASK: &str = "••••••";

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?:bearer|basic)\s+\S|(?:^|\W)(?:sk-|so_live_)[\w-]{8}|://[^/?#\s]+@|(?:[?&#]|^)(?:key|sig)="#,
    )
    .unwrap()
});
static FIELD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"([\w.-]+)\\?["']?\s*[:=]"#).unwrap());

fn private(text: &str) -> bool {
    SECRET.is_match(text)
        || (text.contains([':', '=']) && FIELD.captures_iter(text).any(|c| sensitive(&c[1])))
}

pub(super) fn prefix<'a>(text: &'a str, limit: usize, truncated: &mut bool) -> &'a str {
    if text.len() <= limit {
        return text;
    }
    *truncated = true;
    &text[..text.floor_char_boundary(limit)]
}

pub(super) fn clean(text: &str, limit: usize, truncated: &mut bool) -> String {
    let part = prefix(text, limit, truncated);
    if private(part) {
        MASK.into()
    } else {
        part.to_owned()
    }
}

fn redact(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            let private_row = ["key", "name"].iter().any(|key| {
                fields
                    .get(*key)
                    .and_then(Value::as_str)
                    .is_some_and(sensitive)
            });
            for (key, value) in fields {
                if sensitive(key) || (private_row && key == "value") {
                    *value = MASK.into();
                } else {
                    redact(value);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        Value::String(s) if private(s) => *s = MASK.into(),
        _ => {}
    }
}

/// Model tool arguments are often a string containing JSON. Format after
/// reassembly, so individual fragments never get quoted as complete strings.
pub(super) fn text(raw: &str, limit: usize, truncated: &mut bool) -> String {
    let part = prefix(raw, limit, truncated);
    if let Some(mut doc) = parse_json(part) {
        redact(&mut doc);
        // Deep nesting and very wide arrays can generate megabytes of spaces.
        let mut formatted = vec![0; limit];
        let mut remaining = formatted.as_mut_slice();
        if serde_json::to_writer_pretty(&mut remaining, &doc).is_ok() {
            let end = limit - remaining.len();
            formatted.truncate(end);
        } else {
            formatted.clear();
            let _ = serde_json::to_writer(&mut formatted, &doc);
            if formatted.len() > limit {
                *truncated = true;
            }
        }
        let mut formatted = String::from_utf8(formatted).unwrap_or_default();
        formatted.truncate(formatted.floor_char_boundary(limit));
        formatted
    } else {
        clean(part, limit, truncated)
    }
}

pub(super) fn raw(value: &Value) -> std::borrow::Cow<'_, str> {
    match value {
        Value::Null => "".into(),
        Value::String(s) => s.as_str().into(),
        other => other.to_string().into(),
    }
}

pub(super) fn display(value: &Value, limit: usize, truncated: &mut bool) -> String {
    text(&raw(value), limit, truncated)
}
