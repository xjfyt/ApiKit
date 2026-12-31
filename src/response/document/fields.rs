//! Paths and capture labels live in a single UTF-8 buffer. A rule borrows
//! the displayed JSON literal only on demand. No copy of the parsed tree,
//! leaf values or per-field String capacity survives initial layout.
use super::{Document, PREVIEW};
use apikit_core::{Rule, store};
use serde_json::Value;
use std::fmt::Write;

#[derive(Default)]
pub(super) struct Index {
    entries: Vec<Entry>,
    text: String,
}

struct Entry {
    line: u32,
    start: u32,
    path_len: u16,
    name_len: u16,
    literal: bool,
}

pub(in crate::response) struct Field<'a> {
    pub path: &'a str,
    name: &'a str,
    expected: Option<&'a str>,
}

impl Field<'_> {
    pub fn assertion(&self) -> Rule {
        let expected = self.expected.filter(|_| !store::sensitive(self.path));
        Rule {
            source: "json".to_owned(),
            path: self.path.to_owned(),
            op: if expected.is_some() { "eq" } else { "exists" }.to_owned(),
            expected: expected.unwrap_or_default().to_owned(),
            ..Rule::default()
        }
    }

    pub fn capture(&self) -> Rule {
        Rule {
            source: "json".to_owned(),
            path: self.path.to_owned(),
            op: "capture".to_owned(),
            capture: self.name.to_owned(),
            ..Rule::default()
        }
    }
}

impl Document {
    pub fn field(&self, logical_line: usize) -> Option<Field<'_>> {
        let fields = &self.fields;
        let i = fields
            .entries
            .binary_search_by_key(&logical_line, |entry| entry.line as usize)
            .ok()?;
        let entry = &fields.entries[i];
        let start = entry.start as usize;
        let split = start + entry.path_len as usize;
        Some(Field {
            path: &fields.text[start..split],
            name: &fields.text[split..split + entry.name_len as usize],
            expected: if entry.literal {
                self.value(logical_line)
            } else {
                None
            },
        })
    }
}

pub(in crate::response) fn path_segment(key: &str) -> String {
    let mut out = String::new();
    append_key(&mut out, key);
    out
}

fn append_key(path: &mut String, key: &str) {
    if key.is_empty() || !key.chars().all(|c| c == '_' || c.is_alphanumeric()) {
        let _ = write!(path, "[{}]", Value::String(key.to_owned()));
    } else {
        path.push('.');
        path.push_str(key);
    }
}

impl Index {
    pub(super) fn new(value: &Value) -> Self {
        let mut builder = Builder {
            index: Self::default(),
            path: String::from("$"),
            line: 0,
            budget: PREVIEW,
        };
        builder.visit(value, "value");
        let mut index = builder.index;
        index.entries.shrink_to_fit();
        index.text.shrink_to_fit();
        index
    }

    pub(super) fn bytes(&self) -> usize {
        self.entries.capacity() * size_of::<Entry>() + self.text.capacity()
    }
}

// Pretty JSON uses one logical line for each leaf and opening/closing
// delimiter. Skip a path that exceeds the budget, not its shorter siblings.
fn printed_lines(value: &Value) -> usize {
    match value {
        Value::Object(v) if !v.is_empty() => 2 + v.values().map(printed_lines).sum::<usize>(),
        Value::Array(v) if !v.is_empty() => 2 + v.iter().map(printed_lines).sum::<usize>(),
        _ => 1,
    }
}

struct Builder {
    index: Index,
    path: String,
    line: usize,
    budget: usize,
}

impl Builder {
    fn visit(&mut self, value: &Value, name: &str) {
        let path_len = self.path.len();
        if path_len > 1024 || self.budget < path_len {
            self.line += printed_lines(value);
            return;
        }
        self.budget -= path_len;
        let start = self.index.text.len();
        self.index.text.push_str(&self.path);
        let split = self.index.text.len();
        self.index.text.extend(
            name.chars()
                .filter(|c| c.is_alphanumeric() || *c == '_')
                .take(64),
        );
        if self.index.text.len() == split {
            self.index.text.push_str("value");
        }
        // At most 1 MiB of paths and 64 Unicode scalars per node, with
        // fewer than 16,384 structural marks in the entire document.
        let container = value.as_object().is_some_and(|v| !v.is_empty())
            || value.as_array().is_some_and(|v| !v.is_empty());
        self.index.entries.push(Entry {
            line: self.line as u32,
            start: start as u32,
            path_len: path_len as u16,
            name_len: (self.index.text.len() - split) as u16,
            literal: !container
                && !value
                    .as_str()
                    .is_some_and(|s| s.len() > 1024 || s.contains("{{")),
        });
        self.line += 1;
        match value {
            Value::Array(values) if !values.is_empty() => {
                let mut label = String::from(name);
                for (n, child) in values.iter().enumerate() {
                    if self.budget == 0 {
                        return;
                    }
                    let _ = write!(self.path, "[{n}]");
                    label.truncate(name.len());
                    let _ = write!(label, "_{n}");
                    self.visit(child, &label);
                    self.path.truncate(path_len);
                }
                self.line += 1;
            }
            Value::Object(values) if !values.is_empty() => {
                for (key, child) in values {
                    if self.budget == 0 {
                        return;
                    }
                    if key.len() > 1024 {
                        self.line += printed_lines(child);
                        continue;
                    }
                    append_key(&mut self.path, key);
                    self.visit(child, key);
                    self.path.truncate(path_len);
                }
                self.line += 1;
            }
            _ => {}
        }
    }
}
