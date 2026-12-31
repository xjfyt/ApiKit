//! Cache the active projection only. The transport retains the original bytes;
//! none of the offsets used for highlighting or search are used when saving.
use super::Page;
use apikit_core::{Request, Response, Rule, store};
use serde_json::Value;
use std::{fmt::Write, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

const PREVIEW: usize = 1 << 20;
const VISUAL_LINE_BYTES: usize = 768;
const MAX_LINES: usize = 50_000;
pub(super) const MAX_MATCHES: usize = 10_000;

#[derive(Default)]
pub(super) struct Document {
    pub text: String,
    pub lines: Vec<Line>,
    pub notice: &'static str,
    pub json: bool,
    pub max_width: usize,
    pub hits: Vec<Hit>,
    pub matches: Vec<usize>,
    pub query: String,
    fields: Vec<Field>,
    field_bytes: usize,
    folds: Vec<Fold>,
    // Only allocated on collapse. Search hits and selections keep their
    // original indices even while rows are hidden.
    visible: Option<Vec<usize>>,
}

struct Fold {
    start: usize,
    end: usize,
    count: usize,
    closed: bool,
}

pub(super) struct Hit {
    pub line: usize,
    pub match_index: usize,
    pub span: Range<usize>,
}

pub(super) struct Line {
    pub span: Range<usize>,
    pub number: usize,
    pub continued: bool,
    columns: u16,
}

// Estimate offscreen text in mono cells. The renderer measures visible
// graphemes precisely for selection, but a UTF-8 byte is not a column.
fn columns(text: &str) -> u16 {
    if text.is_ascii() {
        return text.len() as u16;
    }
    text.chars().map(|c| 1 + u16::from(!c.is_ascii())).sum()
}

// One per JSON node, never one per byte. The path budget prevents a
// long parent key multiplied by a large array from ballooning in memory.
pub(super) struct Field {
    line: usize,
    pub path: String,
    name: String,
    expected: Option<String>,
}

impl Field {
    pub fn assertion(&self) -> Rule {
        Rule {
            source: "json".to_owned(),
            path: self.path.clone(),
            op: if self.expected.is_some() {
                "eq"
            } else {
                "exists"
            }
            .to_owned(),
            expected: self.expected.clone().unwrap_or_default(),
            ..Rule::default()
        }
    }

    pub fn capture(&self) -> Rule {
        Rule {
            source: "json".to_owned(),
            path: self.path.clone(),
            op: "capture".to_owned(),
            capture: self.name.clone(),
            ..Rule::default()
        }
    }
}

pub(super) fn path_segment(key: &str) -> String {
    if key.is_empty() || !key.chars().all(|c| c == '_' || c.is_alphanumeric()) {
        format!("[{}]", Value::String(key.to_owned()))
    } else {
        format!(".{key}")
    }
}

// When one key exceeds the path budget, still index its shorter siblings.
// Count this subtree's logical lines without constructing descendant paths.
fn printed_lines(value: &Value) -> usize {
    match value {
        Value::Object(v) if !v.is_empty() => 2 + v.values().map(printed_lines).sum::<usize>(),
        Value::Array(v) if !v.is_empty() => 2 + v.iter().map(printed_lines).sum::<usize>(),
        _ => 1,
    }
}

// serde_json pretty output occupies one row for each leaf and opening/closing
// delimiter. Empty containers, like scalar leaves, fit on a single row.
fn index_json(
    value: &Value,
    path: &str,
    name: &str,
    line: &mut usize,
    fields: &mut Vec<Field>,
    budget: &mut usize,
) {
    let current = *line;
    *line += 1;
    if *budget == 0 {
        return;
    }
    if path.len() > 1024 || *budget < path.len() {
        *line += printed_lines(value) - 1;
        return;
    }
    *budget -= path.len();
    let mut label: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .take(64)
        .collect();
    if label.is_empty() {
        label.push_str("value");
    }
    // A container can include sensitive descendants. Check existence only,
    // never materialize a second copy of the subtree for a rule.
    let container = value.as_object().is_some_and(|v| !v.is_empty())
        || value.as_array().is_some_and(|v| !v.is_empty());
    let expected = if container
        || store::sensitive(path)
        || value
            .as_str()
            .is_some_and(|s| s.len() > 1024 || s.contains("{{"))
    {
        None
    } else {
        Some(value.to_string())
    };
    fields.push(Field {
        line: current,
        path: path.to_owned(),
        name: label,
        expected,
    });
    match value {
        Value::Array(values) if !values.is_empty() => {
            for (n, child) in values.iter().enumerate() {
                if *budget == 0 {
                    return;
                }
                index_json(
                    child,
                    &format!("{path}[{n}]"),
                    &format!("{name}_{n}"),
                    line,
                    fields,
                    budget,
                );
            }
            *line += 1;
        }
        Value::Object(values) if !values.is_empty() => {
            for (key, child) in values {
                if *budget == 0 {
                    return;
                }
                if key.len() > 1024 {
                    *line += printed_lines(child);
                    continue;
                }
                index_json(
                    child,
                    &format!("{path}{}", path_segment(key)),
                    key,
                    line,
                    fields,
                    budget,
                );
            }
            *line += 1;
        }
        _ => {}
    }
}

pub(super) fn is_binary(response: &Response) -> bool {
    response.headers.iter().any(|h| {
        if !h.key.eq_ignore_ascii_case("Content-Type") {
            return false;
        }
        let ct = h.value.to_ascii_lowercase();
        [
            "application/octet-stream",
            "application/zip",
            "application/pdf",
            "audio/",
            "video/",
            "font/",
        ]
        .iter()
        .any(|mime| ct.starts_with(mime))
            || (ct.starts_with("image/") && !ct.starts_with("image/svg"))
    }) || response.body.chars().take(512).any(|ch| ch == '\0')
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (i, row) in bytes.chunks(16).take(256).enumerate() {
        let _ = write!(out, "{:08x}    ", i * 16);
        for byte in row {
            let _ = write!(out, "{byte:02x} ");
        }
        for _ in row.len()..16 {
            out.push_str("   ");
        }
        out.push_str("   ");
        for &byte in row {
            out.push(if byte.is_ascii_graphic() {
                char::from(byte)
            } else {
                '.'
            });
        }
        out.push('\n');
    }
    out
}

impl Document {
    pub(super) fn plain(text: &str) -> Self {
        let mut doc = Self {
            text: text[..text.floor_char_boundary(PREVIEW.min(text.len()))].to_string(),
            notice: if text.len() > PREVIEW {
                "部分预览 · 复制可获取完整内容"
            } else {
                ""
            },
            ..Default::default()
        };
        doc.index();
        doc
    }
    pub fn new(page: Page, response: Option<&Response>, req: &Request, reveal: bool) -> Self {
        let mut doc = Self::default();
        match page {
            Page::Model
            | Page::Replay
            | Page::Duel
            | Page::Compare
            | Page::Timing
            | Page::Agent
            | Page::Decision
            | Page::Events
            | Page::Media => {}
            Page::Pretty | Page::Raw => {
                if let Some(res) = response.filter(|v| !v.bytes.is_empty() && is_binary(v)) {
                    doc.text = hex(&res.bytes);
                    doc.notice = if res.bytes.len() > 4096 {
                        "二进制响应 · 仅预览前 4 KiB，可另存已接收的字节"
                    } else {
                        "二进制响应 · 十六进制预览"
                    };
                } else {
                    let body = response.map_or(req.example.as_str(), |v| v.body.as_str());
                    let full = body.len() <= PREVIEW && !response.is_some_and(|v| v.truncated);
                    let pretty =
                        full && page == Page::Pretty && body.trim_start().starts_with(['{', '[']);
                    if pretty
                        && body
                            .bytes()
                            .filter(|c| matches!(c, b',' | b'[' | b'{'))
                            .take(16_384)
                            .count()
                            < 16_384
                        && let Ok(json) = serde_json::from_str::<Value>(body)
                        && let Ok(rendered) = serde_json::to_string_pretty(&json)
                        && rendered.len() <= PREVIEW * 2
                    {
                        doc.text = rendered;
                        doc.json = true;
                        let mut budget = PREVIEW;
                        index_json(&json, "$", "value", &mut 0, &mut doc.fields, &mut budget);
                        doc.field_bytes = doc
                            .fields
                            .iter()
                            .map(|f| {
                                f.path.capacity()
                                    + f.name.capacity()
                                    + f.expected.as_ref().map_or(0, String::capacity)
                            })
                            .sum();
                    } else {
                        doc.text =
                            body[..body.floor_char_boundary(PREVIEW.min(body.len()))].to_owned();
                        if !full {
                            doc.notice = "部分预览 · 可另存已接收的响应内容";
                        } else if pretty {
                            doc.notice = "无法安全格式化，已显示原文";
                        }
                    }
                }
            }
            Page::Headers | Page::Cookies => {
                if let Some(res) = response {
                    for h in &res.headers {
                        let cookie = h.key.eq_ignore_ascii_case("set-cookie");
                        if page == Page::Cookies && !cookie {
                            continue;
                        }
                        let masked = !reveal && (h.secret || cookie || store::sensitive(&h.key));
                        if page == Page::Cookies {
                            let (name, rest) =
                                h.value.split_once('=').unwrap_or(("Cookie", &h.value));
                            let (_, options) = rest.split_once(';').unwrap_or((rest, ""));
                            if masked {
                                let _ = writeln!(doc.text, "{name}=••••••  {options}");
                            } else {
                                let _ = writeln!(doc.text, "{}", h.value);
                            }
                        } else {
                            let value = if masked {
                                "••••••"
                            } else {
                                &h.value
                            };
                            let _ = writeln!(doc.text, "{}: {value}", h.key);
                        }
                    }
                }
            }
            Page::Actual => {
                if let Some(res) = response {
                    doc.text = res.actual.clone();
                    if !doc.text.is_empty() {
                        doc.notice = "客户端请求摘要 · 私密字段已遮盖";
                    }
                }
            }
            Page::Checks => {
                if let Some(res) = response {
                    for check in &res.checks {
                        let state = if check.passed { "通过" } else { "失败" };
                        let _ = writeln!(
                            doc.text,
                            "{state}   {}    期望 {}    实际 {}",
                            check.label, check.expected, check.actual
                        );
                    }
                } else {
                    for rule in &req.rules {
                        let _ = writeln!(
                            doc.text,
                            "待执行   {}   {}   {}",
                            rule.source, rule.path, rule.op
                        );
                    }
                }
            }
        }
        doc.index();
        doc
    }

    fn index(&mut self) {
        let mut start = 0;
        let mut stack: Vec<usize> = Vec::new();
        for (i, raw) in self.text.split_inclusive('\n').enumerate() {
            let line = raw.trim_end_matches(['\n', '\r']);
            let mut j = 0;
            loop {
                if self.lines.len() >= MAX_LINES {
                    self.notice = "行数过多 · 仅展示前 50,000 行";
                    self.text.truncate(start + j);
                    return;
                }
                let mut end = line.floor_char_boundary((j + VISUAL_LINE_BYTES).min(line.len()));
                // Include one following scalar to check whether the wrap would
                // bisect a grapheme. Never rescan an unbounded line prefix.
                if let Some(next) = line[end..].chars().next()
                    && (!next.is_ascii() || !line.as_bytes()[end - 1].is_ascii())
                    && let Some((last, _)) = line[j..end + next.len_utf8()]
                        .grapheme_indices(true)
                        .next_back()
                    && last != 0
                {
                    end = j + last;
                }
                let columns = columns(&line[j..end]);
                self.max_width = self.max_width.max(columns as usize);
                self.lines.push(Line {
                    span: start + j..start + end,
                    number: i,
                    continued: j != 0,
                    columns,
                });
                if end >= line.len() {
                    break;
                }
                j = end;
            }
            if self.json {
                let row = self.lines.len() - 1;
                // The pretty printer puts delimiters on separate lines and
                // escapes newlines in strings. No literal can end in an
                // unquoted opening delimiter.
                if line.trim_start().starts_with(['}', ']']) {
                    if let Some(idx) = stack.pop() {
                        self.folds[idx].end = row;
                    }
                } else {
                    if let Some(&idx) = stack.last() {
                        self.folds[idx].count += 1;
                    }
                    if line.ends_with(['{', '[']) {
                        stack.push(self.folds.len());
                        self.folds.push(Fold {
                            start: row,
                            end: row,
                            count: 0,
                            closed: false,
                        });
                    }
                }
            }
            start += raw.len();
        }
    }

    pub(super) fn json_bytes(&self) -> usize {
        self.field_bytes
            + self.fields.capacity() * size_of::<Field>()
            + self.folds.capacity() * size_of::<Fold>()
            + self
                .visible
                .as_ref()
                .map_or(0, |v| v.capacity() * size_of::<usize>())
    }

    pub(super) fn visible_count(&self) -> usize {
        self.visible.as_ref().map_or(self.lines.len(), Vec::len)
    }

    pub(super) fn original_index(&self, visible: usize) -> usize {
        self.visible.as_ref().map_or(visible, |rows| rows[visible])
    }

    pub(super) fn visible_index(&self, index: usize) -> Option<usize> {
        match self.visible.as_ref() {
            Some(rows) => rows.binary_search(&index).ok(),
            None => (index < self.lines.len()).then_some(index),
        }
    }

    pub(super) fn has_folds(&self) -> bool {
        self.visible.is_some()
    }

    fn fold_index(&self, index: usize) -> Option<usize> {
        self.folds.binary_search_by_key(&index, |f| f.start).ok()
    }
    pub(super) fn folded(&self, index: usize) -> Option<bool> {
        self.fold_index(index).map(|i| self.folds[i].closed)
    }

    pub(super) fn fold_suffix(&self, index: usize) -> Option<String> {
        let fold = &self.folds[self.fold_index(index)?];
        fold.closed.then(|| {
            format!(
                "  …  {} 项  {}",
                fold.count,
                self.text[self.lines[fold.end].span.clone()].trim_start()
            )
        })
    }

    fn remap(&mut self) {
        let mut cursor = 0;
        let mut suffix_width = 0;
        let mut visible = self.visible.take().unwrap_or_default();
        visible.clear();
        for fold in &self.folds {
            if fold.closed && fold.start >= cursor {
                visible.extend(cursor..=fold.start);
                //  “  …  N 项  ],” occupies up to 13 cells plus N.
                let suffix = 13 + fold.count.max(1).ilog10() as usize + 1;
                suffix_width = suffix_width.max(self.lines[fold.start].columns as usize + suffix);
                cursor = fold.end + 1;
            }
        }
        let lines = if cursor == 0 {
            self.lines.iter().map(|line| line.columns).max()
        } else {
            visible.extend(cursor..self.lines.len());
            visible.iter().map(|&i| self.lines[i].columns).max()
        };
        self.max_width = suffix_width.max(lines.unwrap_or_default() as usize);
        if cursor > 0 {
            self.visible = Some(visible);
        }
    }

    pub(super) fn toggle(&mut self, index: usize) {
        if let Some(i) = self.fold_index(index) {
            self.folds[i].closed = !self.folds[i].closed;
            self.remap();
        }
    }

    pub(super) fn unfold_all(&mut self) {
        for fold in &mut self.folds {
            fold.closed = false;
        }
        self.remap();
    }
    pub(super) fn fold_all(&mut self) {
        let single = self.folds.len() == 1;
        for fold in &mut self.folds {
            fold.closed = single || fold.start != 0;
        }
        self.remap();
    }
    pub(super) fn reveal(&mut self, index: usize) {
        if !self.has_folds() || self.visible_index(index).is_some() {
            return;
        }
        for fold in &mut self.folds {
            if fold.start < index && index <= fold.end {
                fold.closed = false;
            }
        }
        self.remap();
    }

    fn logical_span(&self, number: usize) -> Option<Range<usize>> {
        let i = self.lines.partition_point(|line| line.number < number);
        let j = self.lines.partition_point(|line| line.number <= number);
        (i < j).then_some(i..j)
    }

    pub(super) fn line_text(&self, logical_line: usize) -> Option<&str> {
        let rows = self.logical_span(logical_line)?;
        self.text
            .get(self.lines[rows.start].span.start..self.lines[rows.end - 1].span.end)
    }

    pub(super) fn value(&self, logical_line: usize) -> Option<&str> {
        if !self.json {
            return None;
        }
        let rows = self.logical_span(logical_line)?;
        let last = rows.end - 1;
        let line =
            self.text[self.lines[rows.start].span.start..self.lines[last].span.end].trim_start();
        if line.starts_with(['}', ']']) {
            return None;
        }
        if let Some(i) = self.fold_index(last) {
            let end = self.lines[self.folds[i].end].span.end;
            return Some(self.text[self.lines[last].span.end - 1..end].trim_end_matches(','));
        }
        let line = line.trim_end_matches(',');
        if let Some(quoted) = line.strip_prefix('"') {
            let mut escaped = false;
            for (i, b) in quoted.bytes().enumerate() {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    return Some(quoted[i + 1..].strip_prefix(": ").unwrap_or(line));
                }
            }
        }
        Some(line)
    }

    pub fn field(&self, logical_line: usize) -> Option<&Field> {
        self.fields
            .binary_search_by_key(&logical_line, |v| v.line)
            .ok()
            .map(|i| &self.fields[i])
    }

    /// Match the original text so a visual wrap cannot split a search hit.
    /// The small vector of starts is used to navigate logical matches, while
    /// fragments are ordered by display row for clipped painting.
    pub fn search(&mut self, needle: &str) -> bool {
        if self.query == needle {
            return false;
        }
        self.query = needle.to_owned();
        self.hits.clear();
        self.matches.clear();
        if needle.is_empty() {
            return true;
        }
        let mut line_idx = 0;
        for (start, found) in self.text.match_indices(needle).take(MAX_MATCHES) {
            let end = start + found.len();
            while self
                .lines
                .get(line_idx)
                .is_some_and(|line| line.span.end <= start)
            {
                line_idx += 1;
            }
            let first = self.hits.len();
            for (i, line) in self.lines.iter().enumerate().skip(line_idx) {
                if line.span.start >= end {
                    break;
                }
                let begin = start.max(line.span.start);
                let finish = end.min(line.span.end);
                if finish > begin {
                    self.hits.push(Hit {
                        line: i,
                        match_index: self.matches.len(),
                        span: begin - line.span.start..finish - line.span.start,
                    });
                }
            }
            if self.hits.len() > first {
                self.matches.push(first);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(body: &str) -> Document {
        let req = Request {
            example: body.into(),
            ..Request::new()
        };
        let doc = Document::new(Page::Pretty, None, &req, false);
        assert!(doc.json);
        doc
    }

    #[test]
    fn nested_folds_preserve_source_offsets_and_reveal_only_search_ancestors() {
        let mut doc = json(r#"{"a":[{"needle":"hi"},2],"b":[1]}"#);
        let before = doc.text.clone();
        let bytes = doc.json_bytes();
        let b = doc
            .lines
            .iter()
            .position(|l| doc.text[l.span.clone()].contains("\"b\""))
            .unwrap();
        doc.fold_all();
        assert!(doc.has_folds());
        assert_eq!(doc.visible_count(), 4);
        assert_eq!(doc.original_index(2), b);
        assert_eq!(doc.visible_index(b), Some(2));
        assert_eq!(doc.visible_index(3), None);
        assert_eq!(doc.fold_suffix(1).unwrap(), "  …  2 项  ],");
        doc.toggle(0);
        assert_eq!(doc.visible_count(), 1);
        assert!(doc.search("needle"));
        let hit = doc.hits[doc.matches[0]].line;
        doc.reveal(hit);
        assert_eq!(doc.visible_index(hit), Some(hit));
        assert_eq!(doc.folded(b), Some(true));
        doc.unfold_all();
        assert_eq!(doc.visible_count(), doc.lines.len());
        assert_eq!(doc.json_bytes(), bytes);
        assert_eq!(doc.text, before);
    }

    #[test]
    fn copy_nested_escaped_values_without_making_rules_for_private_literals() {
        let doc = json(r#"{"ab\": cd":{"password":"private","x":[{},null,"a\": b",0]}}"#);
        assert_eq!(doc.value(0), Some(doc.text.as_str()));
        assert_eq!(doc.field(1).unwrap().assertion().op, "exists");
        assert_eq!(doc.field(2).unwrap().assertion().op, "exists");
        assert_eq!(doc.value(2), Some(r#""private""#));
        assert_eq!(doc.value(4), Some("{}"));
        assert_eq!(doc.value(5), Some("null"));
        assert_eq!(doc.value(6), Some(r#""a\": b""#));
        assert_eq!(doc.value(7), Some("0"));
        assert_eq!(doc.value(8), None);
        assert_eq!(
            serde_json::from_str::<Value>(doc.value(1).unwrap()).unwrap()["x"][3],
            0
        );
    }

    #[test]
    fn wrap_on_graphemes_and_reassemble_long_logical_lines() {
        for (g, prefix) in [("👩🏿‍🚀", 764), ("🇨🇳", 764), ("a\u{301}", 767)] {
            let text = format!("{}{g}\r\n第二行", "a".repeat(prefix));
            let doc = Document::plain(&text);
            assert_eq!(doc.line_text(0), text.lines().next());
            assert_eq!(doc.line_text(1), Some("第二行"));
            assert_eq!(doc.line_text(2), None);
            assert_eq!(&doc.text[doc.lines[1].span.clone()], g);
        }
        let mut doc = json(&format!(r#"{{"{}": [true]}}"#, "z".repeat(900)));
        assert_eq!(doc.folded(2), Some(false));
        doc.toggle(2);
        assert_eq!(doc.folded(2), Some(true));
        assert_eq!(doc.value(1), Some("[\n    true\n  ]"));
    }

    #[test]
    fn oversized_path_does_not_disable_siblings() {
        let doc = json(&format!(
            r#"{{"{}":[{{"key":123}}],"other":1}}"#,
            "k".repeat(1025)
        ));
        assert!(doc.field(1).is_none());
        assert_eq!(doc.field(6).unwrap().path, "$.other");
        assert_eq!(doc.value(6), Some("1"));
    }

    #[test]
    fn scroll_width_excludes_hidden_rows_and_counts_cjk_as_two_cells() {
        let mut doc = json(&format!(r#"{{"k":["{}"]}}"#, "中".repeat(120)));
        let full = doc.max_width;
        assert_eq!(full, 246);
        doc.toggle(1);
        assert!(doc.max_width < 32);
        doc.unfold_all();
        assert_eq!(doc.max_width, full);
    }
}
