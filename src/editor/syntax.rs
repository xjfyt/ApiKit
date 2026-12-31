//! JSON indexes are rebuilt on edits only. Keep byte offsets in the original
//! document so scroll windows, diagnostics and the caret use identical positions.
use folio_render::Color;
use std::{borrow::Cow, ops::Range};

pub(super) const MAX_BYTES: usize = 512 * 1024;
const UNMATCHED: u32 = u32::MAX;

#[derive(Clone, Copy)]
enum Tone {
    Key,
    String,
    Number,
    Keyword,
    Variable,
}

impl Tone {
    fn color(self) -> Color {
        Color::hex(match self {
            Self::Key => 0x2573cb,
            Self::String => 0x00835e,
            Self::Number => 0xb46113,
            Self::Keyword => 0x6944da,
            Self::Variable => 0x9a5e14,
        })
    }
}

#[derive(Default)]
pub(super) struct Syntax {
    tokens: Vec<(Range<u32>, Tone)>,
    strings: Vec<Range<u32>>,
    brackets: Vec<(u32, u32)>,
    issue: Option<(usize, &'static str)>,
}

impl Syntax {
    pub(super) fn new(text: &str) -> Self {
        let mut syntax = Self::default();
        if text.len() > MAX_BYTES {
            return syntax;
        }
        let src = text.as_bytes();
        let mut check = Cow::Borrowed(src);
        let mut opens = Vec::new();
        let mut i = 0;
        while i < src.len() {
            let start = i;
            let ch = src[i];
            i += 1;
            match ch {
                b'"' => i = syntax.string(text, &mut check, start),
                b'{' if src.get(i) == Some(&b'{') => {
                    i = syntax.variable(text, &mut check, start, false);
                }
                b'{' | b'[' => {
                    opens.push(syntax.brackets.len());
                    syntax.brackets.push((start as u32, UNMATCHED));
                }
                b'}' | b']' => {
                    if let Some(open) = opens.pop() {
                        let (at, other) = &mut syntax.brackets[open];
                        if matches!((src[*at as usize], ch), (b'{', b'}') | (b'[', b']')) {
                            *other = start as u32;
                            let mate = *at;
                            syntax.brackets.push((start as u32, mate));
                        } else {
                            syntax.problem(start, "括号不匹配");
                        }
                    }
                }
                b'-' | b'0'..=b'9' => {
                    while matches!(
                        src.get(i),
                        Some(b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E')
                    ) {
                        i += 1;
                    }
                    syntax.add(start, i, Tone::Number);
                }
                b'a'..=b'z' => {
                    while matches!(src.get(i), Some(b'a'..=b'z')) {
                        i += 1;
                    }
                    if matches!(&text[start..i], "true" | "false" | "null") {
                        syntax.add(start, i, Tone::Keyword);
                    }
                }
                _ => {}
            }
        }
        // Use the same non-recursive validator as the transport. Don't build a
        // JSON tree or round-trip the user's numbers, duplicate keys or escapes.
        if let Err(error) = serde_json::from_slice::<serde::de::IgnoredAny>(&check) {
            let at = if error.is_eof() {
                text.len()
            } else {
                let line = error
                    .line()
                    .checked_sub(2)
                    .and_then(|n| text.match_indices('\n').nth(n))
                    .map_or(0, |(i, _)| i + 1);
                text.floor_char_boundary((line + error.column()).saturating_sub(1))
            };
            syntax.problem(at, describe(&error, text, at));
        }
        syntax
    }

    pub(super) fn matching(&self, byte: usize) -> Option<usize> {
        let index = self
            .brackets
            .binary_search_by_key(&byte, |&(p, _)| p as usize)
            .ok()?;
        let mate = self.brackets[index].1;
        (mate != UNMATCHED).then_some(mate as usize)
    }

    pub(super) fn inside_string(&self, caret: usize) -> bool {
        let index = self.strings.partition_point(|s| s.end as usize <= caret);
        self.strings
            .get(index)
            .is_some_and(|s| s.start as usize <= caret)
    }

    pub(super) fn spans(
        &self,
        window: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, Color)> + '_ {
        let first = self
            .tokens
            .partition_point(|(r, _)| r.end as usize <= window.start);
        let end = if window.is_empty() { 0 } else { window.end };
        self.tokens[first..]
            .iter()
            .take_while(move |(r, _)| (r.start as usize) < end)
            .map(|(r, tone)| (r.start as usize..r.end as usize, tone.color()))
    }

    pub(super) fn error(&self) -> Option<(usize, &'static str)> {
        self.issue
    }

    fn problem(&mut self, byte: usize, message: &'static str) {
        if self.issue.is_none_or(|(first, _)| byte < first) {
            self.issue = Some((byte, message));
        }
    }

    fn add(&mut self, start: usize, end: usize, tone: Tone) {
        if start < end {
            self.tokens.push((start as u32..end as u32, tone));
        }
    }

    fn string(&mut self, text: &str, check: &mut Cow<'_, [u8]>, start: usize) -> usize {
        let src = text.as_bytes();
        let first = self.tokens.len();
        let mut segment = start;
        let mut i = start + 1;
        let mut closed = false;
        while i < src.len() {
            match src[i] {
                b'\\' => i = (i + 2).min(src.len()),
                b'"' => {
                    i += 1;
                    closed = true;
                    break;
                }
                b'{' if src.get(i + 1) == Some(&b'{') => {
                    self.add(segment, i, Tone::String);
                    i = self.variable(text, check, i, true);
                    segment = i;
                }
                _ => i += 1,
            }
        }
        self.add(segment, i, Tone::String);
        // The insertion point at EOF still belongs to an unclosed string.
        self.strings
            .push(start as u32 + 1..i as u32 + u32::from(!closed));
        if closed && text[i..].trim_start().starts_with(':') {
            for (_, tone) in &mut self.tokens[first..] {
                if matches!(tone, Tone::String) {
                    *tone = Tone::Key;
                }
            }
        }
        i
    }

    fn variable(
        &mut self,
        text: &str,
        check: &mut Cow<'_, [u8]>,
        start: usize,
        quoted: bool,
    ) -> usize {
        let rest = &text[start + 2..];
        // Stop at an intervening brace so even a long run of incomplete
        // placeholders takes linear time to scan.
        let Some(n) = rest
            .find(['{', '}', '\r', '\n'])
            .filter(|&n| rest[n..].starts_with("}}"))
        else {
            self.problem(start, "变量缺少结束标记 }}");
            return start + 2;
        };
        let name = rest[..n].trim();
        if name.is_empty() || name.len() > 256 {
            self.problem(start, "变量名为空或过长");
        }
        let end = start + 4 + n;
        self.add(start, end, Tone::Variable);
        // The actual environment isn't read during rendering. Substitute a
        // same-byte-length stand-in so later error columns remain exact.
        let replacement = &mut check.to_mut()[start..end];
        replacement.fill(b'x');
        if !quoted {
            replacement[0] = b'"';
            replacement[replacement.len() - 1] = b'"';
        }
        end
    }
}

fn describe(error: &serde_json::Error, text: &str, at: usize) -> &'static str {
    if text[at..].starts_with(['}', ']']) && text[..at].trim_end().ends_with(',') {
        return "请删除末尾的逗号";
    }
    let message = error.to_string();
    match message.split(" at line ").next().unwrap_or_default() {
        "expected `:`" => "缺少冒号",
        "expected `,` or `]`" => "缺少逗号或 ]",
        "expected `,` or `}`" => "缺少逗号或 }",
        "expected value" | "EOF while parsing a value" => "请输入 JSON 值",
        "key must be a string" => "键名需要双引号",
        "EOF while parsing a string" => "字符串缺少结束引号",
        "EOF while parsing an object" => "缺少右花括号 }",
        "EOF while parsing a list" => "缺少右方括号 ]",
        "invalid number" => "数字格式错误",
        "invalid escape" | "invalid unicode code point" => "转义序列无效",
        "expected ident" => "请检查 true、false 或 null",
        "trailing characters" => "JSON 值后有多余内容",
        s if s.starts_with("control character") => "字符串中存在未转义的控制字符",
        _ => "JSON 格式错误",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_atomic_both_in_text_and_in_value_positions() {
        let text = r#"{"值":"开{{ 名称 }}关","量":{{qty}},"空":null,"开":true,"比":-2.3e-5}"#;
        let syntax = Syntax::new(text);
        assert_eq!(syntax.error(), None);
        let tokens: Vec<_> = syntax.spans(0..text.len()).map(|(r, _)| &text[r]).collect();
        assert_eq!(
            tokens,
            [
                "\"值\"",
                "\"开",
                "{{ 名称 }}",
                "关\"",
                "\"量\"",
                "{{qty}}",
                "\"空\"",
                "null",
                "\"开\"",
                "true",
                "\"比\"",
                "-2.3e-5"
            ]
        );
        let name = text.find("名称").unwrap();
        assert!(syntax.inside_string(name));
        assert!(!syntax.inside_string(text.find("qty").unwrap()));
        assert_eq!(syntax.spans(name..name).count(), 0);
        let (range, _) = syntax.spans(name..name + 1).next().unwrap();
        assert_eq!(&text[range], "{{ 名称 }}");
        assert!(syntax.matching(text.find("{{qty").unwrap()).is_none());
        assert_eq!(syntax.matching(0), Some(text.len() - 1));
        assert_eq!(syntax.matching(text.len() - 1), Some(0));
    }

    #[test]
    fn brackets_and_quotes_obey_escapes_even_during_edits() {
        let text = r#"[{"a":"\"[\\]}","b":[""]}]"#;
        let syntax = Syntax::new(text);
        assert_eq!(syntax.error(), None);
        let fake = text.find(r#"[\\"#).unwrap();
        let empty = text.find(r#""""#).unwrap();
        assert_eq!(syntax.matching(fake), None);
        assert!(syntax.inside_string(fake));
        assert_eq!(syntax.matching(empty - 1), Some(empty + 2));
        assert!(!syntax.inside_string(empty));
        assert!(syntax.inside_string(empty + 1));
        assert!(!syntax.inside_string(empty + 2));
        let unfinished = "[\"中文\\\"";
        let syntax = Syntax::new(unfinished);
        assert!(syntax.inside_string(unfinished.len()));
        assert_eq!(
            syntax.error(),
            Some((unfinished.len(), "字符串缺少结束引号"))
        );
        assert_eq!(syntax.matching(0), None);
        let invalid = Syntax::new("{]");
        assert_eq!(invalid.error(), Some((1, "括号不匹配")));
        assert_eq!(invalid.matching(0), None);
        assert_eq!(invalid.matching(1), None);
    }

    #[test]
    fn diagnostics_preserve_original_unicode_and_crlf_offsets() {
        for (text, expected, message) in [
            (
                "{\r\n  \"中🙂\": {{ 计数 }},\r\n  \"题\" 9}",
                "9",
                "缺少冒号",
            ),
            ("[\"🙂\", {{量}},\n  ]", "]", "请删除末尾的逗号"),
            ("{\"x\": {{ }} }", "{{", "变量名为空或过长"),
            ("{\"x\": \"{{值\"}", "{{", "变量缺少结束标记 }}"),
            ("{\"x\": 呢}", "呢", "请输入 JSON 值"),
            ("[false true]", "true", "缺少逗号或 ]"),
            ("{\"k\" 9, \"n\": {{ }} }", "9", "缺少冒号"),
            ("[\"a\\q\"]", "q", "转义序列无效"),
        ] {
            let issue = Syntax::new(text).error();
            assert_eq!(
                issue,
                Some((text.find(expected).unwrap(), message)),
                "{text}"
            );
        }
    }

    #[test]
    fn nested_or_broken_input_is_bounded_and_does_not_need_recursion() {
        let depth = MAX_BYTES / 2;
        let text = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        let syntax = Syntax::new(&text);
        assert_eq!(syntax.error(), None);
        assert_eq!(syntax.matching(0), Some(MAX_BYTES - 1));
        let oversized = Syntax::new(&(text + "x"));
        assert!(oversized.error().is_none());
        assert!(oversized.matching(0).is_none());
        assert_eq!(oversized.spans(0..usize::MAX).count(), 0);
        assert!(Syntax::new(&"{".repeat(MAX_BYTES)).error().is_some());
    }

    #[test]
    fn every_edit_prefix_produces_nonoverlapping_utf8_ranges() {
        let text =
            "{\"中文{{n}}\":\"🇨🇳\\\"{{x}}👋\", \"a\":[true, false, 23.4e1],\"路径\": \"\\u003f\"}";
        for (i, _) in text.char_indices() {
            let part = &text[..i];
            let syntax = Syntax::new(part);
            if let Some((pos, _)) = syntax.error() {
                assert!(part.is_char_boundary(pos));
            }
            let mut prev = 0;
            for (range, _) in syntax.spans(0..part.len()) {
                assert!(!part[range.clone()].is_empty());
                assert!(prev <= range.start);
                prev = range.end;
            }
        }
    }
}
