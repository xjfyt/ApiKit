//! Cache the active projection only. The transport retains the original bytes;
//! none of the offsets used for highlighting or search are used when saving.
use super::Page;
use apikit_core::{Request, Response, Rule, store};
use serde_json::Value;
use std::{fmt::Write, ops::Range};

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
}

// One per JSON leaf, never one per byte. The path budget prevents a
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
        *budget = 0;
        return;
    }
    *budget -= path.len();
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
        _ => {
            let mut name: String = name
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_')
                .take(64)
                .collect();
            if name.is_empty() {
                name.push_str("value");
            }
            let expected = if store::sensitive(path)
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
                name,
                expected,
            });
        }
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
        for (i, raw) in self.text.split_inclusive('\n').enumerate() {
            let line = raw.trim_end_matches(['\n', '\r']);
            let mut j = 0;
            loop {
                if self.lines.len() >= MAX_LINES {
                    self.notice = "行数过多 · 仅展示前 50,000 行";
                    self.text.truncate(start + j);
                    return;
                }
                let end = line.floor_char_boundary((j + VISUAL_LINE_BYTES).min(line.len()));
                self.max_width = self.max_width.max(end - j);
                self.lines.push(Line {
                    span: start + j..start + end,
                    number: i,
                    continued: j != 0,
                });
                if end >= line.len() {
                    break;
                }
                j = end;
            }
            start += raw.len();
        }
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
