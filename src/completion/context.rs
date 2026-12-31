//! Recover a completion site in a partially typed JSON document. Work on byte
//! offsets throughout, and never replace an existing value to offer a template.
use std::{borrow::Cow, ops::Range};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Slot {
    Key { has_colon: bool },
    Value,
    InString,
}

#[derive(Debug)]
pub(super) struct Context {
    pub range: Range<usize>,
    pub prefix: String,
    pub path: Vec<String>,
    pub keys: Vec<String>,
    pub slot: Slot,
}

#[derive(Clone, Copy)]
struct Token<'a> {
    start: usize,
    raw: &'a str,
    unfinished: bool,
}

// JSON punctuation is ASCII. Only slice at a delimiter or the end of the input.
fn tokens(text: &str, mut i: usize) -> impl Iterator<Item = Token<'_>> {
    let bytes = text.as_bytes();
    std::iter::from_fn(move || {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let start = i;
        let first = *bytes.get(i)?;
        i += 1;
        let mut unfinished = false;
        match first {
            b'"' => {
                unfinished = true;
                while i < bytes.len() {
                    match bytes[i] {
                        b'"' => {
                            i += 1;
                            unfinished = false;
                            break;
                        }
                        b'\n' | b'\r' => break,
                        b'\\' => i = (i + 2).min(bytes.len()),
                        _ => i += 1,
                    }
                }
            }
            b'{' if bytes.get(i) == Some(&b'{') => {
                i += 1;
                while i < bytes.len() && !matches!(bytes[i], b'{' | b'}' | b'\n' | b'\r') {
                    i += 1;
                }
                if text[i..].starts_with("}}") {
                    i += 2;
                } else {
                    unfinished = true;
                }
            }
            b'{' | b'}' | b'[' | b']' | b':' | b',' => {}
            _ => {
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && !b"{}[],:\"".contains(&bytes[i])
                {
                    i += 1;
                }
            }
        }
        Some(Token {
            start,
            raw: &text[start..i],
            unfinished,
        })
    })
}

/// Parse saved request shapes without resolving placeholders or altering
/// quoted text, including any privacy markers the caller needs to filter.
pub(super) fn mask_variables(text: &str) -> Option<Cow<'_, str>> {
    if !text.contains("{{") {
        return Some(Cow::Borrowed(text));
    }
    let mut output = None;
    let mut copied = 0;
    for t in tokens(text, 0).filter(|t| t.raw.starts_with("{{")) {
        let name = t.raw[2..].strip_suffix("}}")?.trim();
        if name.is_empty() || name == "__APIKIT_PRIVATE__" {
            return None;
        }
        let buffer = output.get_or_insert_with(|| String::with_capacity(text.len()));
        buffer.push_str(&text[copied..t.start]);
        buffer.push_str("null");
        copied = t.start + t.raw.len();
    }
    if let Some(mut buffer) = output {
        buffer.push_str(&text[copied..]);
        Some(Cow::Owned(buffer))
    } else {
        Some(Cow::Borrowed(text))
    }
}

// Include siblings after the caret too. Ignore properties of nested objects,
// and omit only the exact occurrence the user is editing.
fn siblings(text: &str, start: usize, edited: usize) -> Vec<String> {
    let mut result = Vec::new();
    let mut depth = 0usize;
    let mut scan = tokens(text, start + 1).peekable();
    while let Some(t) = scan.next() {
        match t.raw {
            "{" | "[" => depth += 1,
            "}" | "]" if depth == 0 => break,
            "}" | "]" => depth -= 1,
            _ if depth == 0
                && t.start != edited
                && t.raw.starts_with('"')
                && scan.peek().is_some_and(|next| next.raw == ":")
                && let Ok(name) = serde_json::from_str::<String>(t.raw) =>
            {
                result.push(name);
            }
            _ => {}
        }
    }
    result
}

#[derive(PartialEq, Eq)]
enum Expect {
    Key,
    Colon,
    Value,
    End,
}

pub(super) fn locate(text: &str, at: usize) -> Option<Context> {
    if text.len() > 512 * 1024 || !text.is_char_boundary(at) {
        return None;
    }
    let mut path = Vec::new();
    let mut stack = Vec::new();
    let mut expect = Expect::Value;
    let mut scan = tokens(text, 0);
    let current = loop {
        let Some(t) = scan.next() else { break None };
        let end = t.start + t.raw.len();
        if t.start >= at
            || end > at
            || end == at
                && (t.unfinished
                    || !matches!(
                        t.raw.as_bytes()[0],
                        b'{' | b'}' | b'[' | b']' | b'"' | b':' | b','
                    ))
        {
            break Some(t);
        }
        if t.unfinished {
            return None;
        }
        expect = match t.raw {
            "{" | "[" if expect == Expect::Value && stack.len() < 128 => {
                stack.push((t.raw, t.start));
                if t.raw == "[" {
                    path.push(String::new());
                    Expect::Value
                } else {
                    Expect::Key
                }
            }
            "}" | "]" => {
                match (stack.pop()?.0, t.raw, &expect) {
                    ("{", "}", Expect::Key) => {}
                    ("{", "}", Expect::End) | ("[", "]", Expect::Value | Expect::End) => {
                        path.pop()?;
                    }
                    _ => return None,
                }
                Expect::End
            }
            "," if expect == Expect::End => {
                if stack.last()?.0 == "{" {
                    path.pop()?;
                    Expect::Key
                } else {
                    Expect::Value
                }
            }
            ":" if expect == Expect::Colon => Expect::Value,
            ":" | "," | "{" | "[" => return None,
            raw if expect == Expect::Key => {
                path.push(serde_json::from_str::<String>(raw).ok()?);
                Expect::Colon
            }
            _ if expect == Expect::Value => Expect::End,
            _ => return None,
        };
    };

    let mut ctx = Context {
        range: at..at,
        prefix: String::new(),
        path,
        keys: Vec::new(),
        slot: Slot::Value,
    };
    let editing = current.filter(|t| t.start < at);
    let mut next = current.map(|t| t.raw);
    if let Some(t) = editing {
        if t.raw.starts_with("{{") {
            return None;
        }
        if t.raw.starts_with('"') && expect == Expect::Value {
            ctx.slot = Slot::InString;
            return Some(ctx);
        }
        let raw = &text[t.start..at];
        let end = if t.unfinished {
            // An unterminated name can absorb the colon and an existing
            // value. Only repair it while the caret is still in the name.
            let tail = text[at..].trim_start();
            if raw.contains([':', ',', '}'])
                || !tail.is_empty() && !tail.starts_with(['}', ',', ':'])
            {
                return None;
            }
            at
        } else {
            t.start + t.raw.len()
        };
        ctx.range = t.start..end;
        ctx.prefix = if raw.starts_with('"') {
            serde_json::from_str(&format!("{raw}\"")).ok()?
        } else {
            raw.to_owned()
        };
        next = tokens(text, end).next().map(|t| t.raw);
    }

    match expect {
        Expect::Value if matches!(next, None | Some("," | "]" | "}")) => {
            if let Some(t) = editing
                && !["true", "false", "null"]
                    .iter()
                    .any(|word| *word != t.raw && word.starts_with(t.raw))
            {
                return None;
            }
        }
        Expect::Key if matches!(next, None | Some(":" | "," | "}")) => {
            ctx.keys = siblings(text, stack.last()?.1, ctx.range.start);
            ctx.slot = Slot::Key {
                has_colon: next == Some(":"),
            };
        }
        _ => return None,
    }
    Some(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(marked: &str) -> (Context, String) {
        let at = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        let ctx = locate(&text, at).unwrap_or_else(|| panic!("no match: {marked}"));
        let removed = text[ctx.range.clone()].to_owned();
        (ctx, removed)
    }

    #[test]
    fn mask_only_unquoted_variables_without_resolving_them() {
        let text =
            r#"{"名":"\"{{x}}","id":{{ user.id }},"tags":[{{标签}},"{{__APIKIT_PRIVATE__}}"]}"#;
        assert_eq!(
            mask_variables(text).unwrap(),
            r#"{"名":"\"{{x}}","id":null,"tags":[null,"{{__APIKIT_PRIVATE__}}"]}"#
        );
        for plain in [r#"{"x":123}"#, r#"{"x":"{{name}}","y":"{{unfinished"}"#] {
            assert!(matches!(mask_variables(plain), Some(Cow::Borrowed(s)) if s == plain));
        }
        for invalid in [
            "{{x}",
            "{{}}",
            "[{{x}},{{__APIKIT_PRIVATE__}}]",
            "{{ __APIKIT_PRIVATE__ }}",
        ] {
            assert!(mask_variables(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn object_siblings_skip_children_and_template_values() {
        let (ctx, removed) = check(
            r#"{"列表":[{"prior":0},{"first":{"other":"},\""},"值":{{number}},"商|号" : 2,"last":1}]}"#,
        );
        assert_eq!(ctx.path, ["列表", ""]);
        assert_eq!(ctx.keys, ["first", "值", "last"]);
        assert_eq!(ctx.slot, Slot::Key { has_colon: true });
        assert_eq!(ctx.prefix, "商");
        assert_eq!(removed, r#""商号""#);
    }

    #[test]
    fn missing_quotes_do_not_swallow_delimiters_or_values() {
        for (marked, removed) in [
            ("{na|}", "na"),
            (r#"{"na|}"#, "\"na"),
            ("{na|", "na"),
            (r#"{"na|""#, "\"na\""),
        ] {
            let (ctx, raw) = check(marked);
            assert_eq!(ctx.prefix, "na");
            assert_eq!(ctx.slot, Slot::Key { has_colon: false });
            assert_eq!(raw, removed);
        }
        let (ctx, raw) = check(r#"{na|me: 123}"#);
        assert_eq!(ctx.slot, Slot::Key { has_colon: true });
        assert_eq!(raw, "name");
        assert_eq!(check("{ |}").0.slot, Slot::Key { has_colon: false });
    }

    #[test]
    fn unfinished_key_before_colon_keeps_existing_value() {
        for marked in [r#"{"na|: 123}"#, r#"{"na|  : [1, 2]}"#] {
            let (ctx, raw) = check(marked);
            assert_eq!(ctx.slot, Slot::Key { has_colon: true });
            assert_eq!(ctx.prefix, "na");
            assert_eq!(raw, r#""na"#);
            let mut fixed = marked.replace('|', "");
            fixed.replace_range(ctx.range, r#""name""#);
            assert_eq!(fixed, marked.replace(r#""na|"#, r#""name""#));
        }
    }

    #[test]
    fn value_sites_follow_array_elements_and_escaped_names() {
        assert_eq!(check("  |").0.slot, Slot::Value);
        let (ctx, raw) = check(r#"{"a\u0020b":[{"x":0},[1,tru|]]}"#);
        assert_eq!(ctx.slot, Slot::Value);
        assert_eq!(ctx.path, ["a b", "", ""]);
        assert_eq!(ctx.prefix, "tru");
        assert_eq!(raw, "tru");
        assert_eq!(check(r#"{"count":|}"#).0.path, ["count"]);
        assert_eq!(check(r#"{"arr":[|]}"#).0.path, ["arr", ""]);
        let (ctx, raw) = check(r#"{"name":"a\"b|c"}"#);
        assert_eq!(ctx.slot, Slot::InString);
        assert_eq!(raw, "");
    }

    #[test]
    fn existing_values_invalid_positions_and_excessive_nesting_are_ignored() {
        for marked in [
            r#"{"name": |42}"#,
            r#"{"name": f|alse}"#,
            r#"{"count": {{n|}}}"#,
            r#"{"n":123|}"#,
            r#"{"n":{}|}"#,
            r#"{"n":1, | "z":true}"#,
            r#"{"na: 123|}"#,
        ] {
            let at = marked.find('|').unwrap();
            assert!(locate(&marked.replace('|', ""), at).is_none(), "{marked}");
        }
        assert!(locate("测", 1).is_none());
        assert!(locate("", usize::MAX).is_none());
        assert!(locate(&"[".repeat(129), 129).is_none());
        assert!(locate(&" ".repeat(512 * 1024 + 1), 0).is_none());
    }
}
