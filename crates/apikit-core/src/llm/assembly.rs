//! Ordered sparse slots let interleaved deltas and authoritative "done"
//! events share a destination. No array is ever sized by an untrusted index.

use super::Output;
use std::{collections::BTreeMap, fmt::Write};

const MAX_PREVIEW: usize = 2 * 1024 * 1024;
const MAX_BLOCKS: usize = 4096;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Protocol {
    Chat,
    Responses,
    Anthropic,
    Gemini,
}

impl Protocol {
    fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat Completions",
            Self::Responses => "Responses",
            Self::Anthropic => "Anthropic Messages",
            Self::Gemini => "Gemini",
        }
    }
}

#[derive(Default)]
struct Block {
    text: String,
    reasoning: String,
    name: String,
    args: String,
}

pub(super) enum Part {
    Text,
    Reasoning,
    Name,
    Args,
}

#[derive(Default)]
pub(super) struct Assembly {
    pub(super) protocol: Option<Protocol>,
    pub(super) meta: Output,
    pub(super) now: u64,
    pub(super) invalid: bool,
    pub(super) cache: [u64; 2],
    blocks: BTreeMap<(u64, u64), Block>,
    size: usize,
}

impl Assembly {
    pub(super) fn fail(&mut self, message: &str) {
        if self.meta.error.is_empty() {
            self.meta.error = message.chars().take(512).collect();
        }
        self.meta.complete = false;
    }

    pub(super) fn eof(&mut self) {
        if self.invalid {
            self.fail("部分事件无法解析，请查看原文");
        }
        if self.protocol.is_none() || !self.meta.error.is_empty() || self.meta.complete {
            return;
        }
        // Gemini and some Chat gateways close after their stop reason.
        if matches!(self.protocol, Some(Protocol::Chat | Protocol::Gemini))
            && !self.meta.finish_reason.is_empty()
        {
            self.meta.complete = true;
        } else {
            self.fail("流式响应未收到结束事件，已保留可用内容");
        }
    }

    // Some Responses-compatible gateways flatten the output array or
    // renumber its items in the final document. Use one authoritative copy.
    pub(super) fn clear_text(&mut self) {
        for block in self.blocks.values_mut() {
            self.size -= block.text.len();
            block.text = String::new();
        }
    }

    /// A final item replaces the corresponding delta buffer, never appends to it.
    pub(super) fn put(&mut self, key: (u64, u64), part: Part, value: &str, delta: bool) {
        if value.is_empty() || !self.meta.error.is_empty() {
            return;
        }
        if self.blocks.len() >= MAX_BLOCKS && !self.blocks.contains_key(&key) {
            self.fail("内容块过多，请查看原文");
            return;
        }
        let block = self.blocks.entry(key).or_default();
        let field = match part {
            Part::Text => &mut block.text,
            Part::Reasoning => &mut block.reasoning,
            Part::Name => &mut block.name,
            Part::Args => &mut block.args,
        };
        let other = self.size - if delta { 0 } else { field.len() };
        let preview = &value[..value.floor_char_boundary((MAX_PREVIEW - other).min(value.len()))];
        if self.meta.streaming
            && delta
            && matches!(part, Part::Text)
            && self.meta.first_token_ms.is_none()
            && !preview.trim().is_empty()
        {
            self.meta.first_token_ms = Some(self.now);
        }
        self.size = other + preview.len();
        if delta {
            field.push_str(preview);
        } else {
            *field = preview.to_owned();
        }
        if preview.len() != value.len() {
            self.fail("模型预览超出 2 MiB，请查看原文");
        }
    }

    pub(super) fn snapshot(&self) -> Option<Output> {
        let protocol = self.protocol?;
        let mut out = self.meta.clone();
        out.protocol = protocol.label().into();
        // Anthropic reports uncached, cache creation and cache reads separately.
        if protocol == Protocol::Anthropic {
            out.input_tokens = out
                .input_tokens
                .and_then(|n| n.checked_add(self.cache[0])?.checked_add(self.cache[1]));
        }
        if out.total_tokens.is_none()
            && let (Some(input), Some(output)) = (out.input_tokens, out.output_tokens)
        {
            out.total_tokens = input.checked_add(output);
        }
        let mut previous = None;
        for (&(index, _), part) in &self.blocks {
            if !part.text.is_empty() {
                if previous.is_some_and(|last| index != last) {
                    out.text.push_str(match protocol {
                        Protocol::Chat | Protocol::Gemini => "\n\n---\n\n",
                        _ => "\n\n",
                    });
                }
                out.text.push_str(&part.text);
                previous = Some(index);
            }
            if !part.reasoning.is_empty() {
                if !out.reasoning.is_empty() {
                    out.reasoning.push_str("\n\n");
                }
                out.reasoning.push_str(&part.reasoning);
            }
            if !part.name.is_empty() || !part.args.is_empty() {
                if !out.tools.is_empty() {
                    out.tools.push_str("\n\n");
                }
                let name = if part.name.is_empty() {
                    "tool"
                } else {
                    part.name.as_str()
                };
                let args = if part.args.is_empty() {
                    "{}"
                } else {
                    part.args.as_str()
                };
                let _ = write!(out.tools, "{name}\n{args}");
            }
        }
        Some(out)
    }
}
