//! Passive preview of JSON and server-sent events. Detection uses response
//! structure only, so a compatible endpoint can be on any host. No model,
//! tool, link or other external resource is ever invoked by this decoder.

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod assembly;
mod protocols;
mod sse;
#[cfg(test)]
mod tests;

use crate::stream::{Event, Log, Recorder};
use assembly::Assembly;

/// A display snapshot, separate from the original HTTP body and headers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    pub protocol: String,
    pub model: String,
    pub text: String,
    /// Only plain text or summaries explicitly included in the response.
    pub reasoning: String,
    pub tools: String,
    pub finish_reason: String,
    pub error: String,
    pub streaming: bool,
    pub complete: bool,
    /// Elapsed time when the first visible text delta became available.
    /// Never inferred from headers, metadata, reasoning or a final JSON body.
    pub first_token_ms: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

/// Like the HTTP text preview, ordinary JSON is only retained up to 8 MiB.
/// Events are processed one by one, independently of the total stream size.
const MAX_JSON: usize = 8 * 1024 * 1024;

#[derive(Default)]
enum Source {
    #[default]
    Probe,
    Json(Vec<u8>),
    Events(sse::Frames),
    Ignored,
}

/// A single HTTP response, fed with decompressed body chunks.
#[derive(Default)]
pub struct Decoder {
    source: Source,
    prefix: Vec<u8>,
    data: Assembly,
    events: Recorder,
    last_chunk_ms: Option<u64>,
    declared_events: bool,
}

impl Decoder {
    /// A declared event stream can begin with unknown fields or a bare
    /// `data` line. Retain detection of gateways returning a JSON document
    /// under this MIME type, e.g. when generation failed before streaming.
    pub(crate) fn expect_events(&mut self) {
        self.declared_events = true;
    }

    pub fn push(&mut self, mut bytes: &[u8], elapsed_ms: u64) {
        if !bytes.is_empty() {
            self.last_chunk_ms = Some(elapsed_ms);
        }
        if matches!(self.source, Source::Probe) {
            while let Some((&ch, rest)) = bytes.split_first() {
                if self.prefix.is_empty() && ch.is_ascii_whitespace() {
                    bytes = rest;
                    continue;
                }
                self.prefix.push(ch);
                bytes = rest;
                if self.prefix == b"\xef\xbb\xbf" {
                    self.prefix.clear();
                } else if self.prefix == b"{" {
                    self.source = Source::Json(std::mem::take(&mut self.prefix));
                    break;
                } else if matches!(
                    self.prefix.as_slice(),
                    b":" | b"event:" | b"data:" | b"id:" | b"retry:"
                ) || (self.declared_events && !b"\xef\xbb\xbf".starts_with(&self.prefix))
                {
                    let mut frames = sse::Frames::default();
                    // The prefix cannot contain a complete event.
                    frames.push(&self.prefix, |_| {});
                    self.source = Source::Events(frames);
                    break;
                } else if ![
                    b"\xef\xbb\xbf".as_slice(),
                    b"event:",
                    b"data:",
                    b"id:",
                    b"retry:",
                ]
                .iter()
                .any(|prefix| prefix.starts_with(&self.prefix))
                {
                    self.source = Source::Ignored;
                    return;
                }
            }
        }

        match &mut self.source {
            Source::Json(buffer) => {
                if bytes.len() > MAX_JSON - buffer.len() {
                    self.source = Source::Ignored;
                } else {
                    buffer.extend_from_slice(bytes);
                }
            }
            Source::Events(frames) => {
                frames.push(bytes, |frame| {
                    record(&mut self.data, &mut self.events, frame, elapsed_ms)
                });
            }
            Source::Probe | Source::Ignored => {}
        }
    }

    /// Flush a final unterminated frame on clean EOF. For a cancelled
    /// transport use snapshot() directly to avoid treating a torn frame as data.
    pub fn finish(&mut self, elapsed_ms: u64) {
        match std::mem::replace(&mut self.source, Source::Ignored) {
            Source::Json(buffer) => {
                if let Some(doc) = parse(&buffer, true) {
                    self.data.json(&doc);
                }
            }
            Source::Events(mut frames) => {
                // EOF can arrive long after the final payload bytes.
                let at = self.last_chunk_ms.unwrap_or(elapsed_ms);
                frames.finish(|frame| record(&mut self.data, &mut self.events, frame, at));
                self.data.eof();
            }
            Source::Probe | Source::Ignored => {}
        }
    }

    pub fn recognized(&self) -> bool {
        self.data.protocol.is_some()
    }

    pub(crate) fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    /// Retained SSE frames, including ordinary (non-model) event streams.
    pub fn stream(&self) -> Log {
        self.events.snapshot()
    }

    /// Materializes a preview only on demand, not on every packet.
    pub fn snapshot(&self) -> Option<Output> {
        self.data.snapshot()
    }
}

/// Reconstruct a transcript from a retained event sequence in arrival order.
/// Reuses the live protocol state machine without copying or recording SSE
/// payloads a second time. Start a fresh decoder to seek backwards.
#[derive(Default)]
pub struct Playback(Assembly);

impl Playback {
    /// Returns false if this frame was too large or incomplete for playback.
    pub fn push(&mut self, event: &Event) -> bool {
        if event.truncated || event.data.len() > sse::MODEL_LIMIT {
            return false;
        }
        if event.name != "heartbeat" {
            consume(
                &mut self.0,
                &event.name,
                event.data.as_bytes(),
                event.elapsed_ms,
            );
        }
        true
    }

    /// Return the same ordered text, reasoning and tools as live rendering.
    pub fn snapshot(&self) -> Option<Output> {
        self.0.snapshot()
    }
}

fn consume(model: &mut Assembly, name: &str, bytes: &[u8], elapsed_ms: u64) -> Option<Value> {
    let value = if bytes.trim_ascii_start().starts_with(b"{") {
        parse(bytes, false)
    } else {
        None
    };
    model.event(name, bytes, value.as_ref(), elapsed_ms);
    value
}

fn record(model: &mut Assembly, events: &mut Recorder, frame: sse::Frame, elapsed_ms: u64) {
    let mut name = frame.name;
    let bytes = &frame.data;
    if frame.heartbeat {
        name = "heartbeat".into();
    } else if frame.size > sse::MODEL_LIMIT {
        // Read just the type of large image frames. serde skips base64
        // fields in place, without materializing a second multi-MiB string.
        #[derive(Deserialize, Default)]
        struct Item<'a> {
            r#type: Option<&'a str>,
        }
        #[derive(Deserialize, Default)]
        struct Kind<'a> {
            r#type: Option<&'a str>,
            #[serde(borrow)]
            item: Option<Item<'a>>,
        }
        let kind = match name.as_str() {
            "" | "message" | "response.output_item.done" => {
                serde_json::from_slice::<Kind>(bytes).unwrap_or_default()
            }
            _ => Kind::default(),
        };
        if name.is_empty()
            && let Some(kind) = kind.r#type
        {
            name = kind.into();
        }
        match kind.r#type.unwrap_or(&name) {
            k if k.starts_with("image_generation.")
                || k.starts_with("image_edit.")
                || k.starts_with("response.image_generation_call.") => {}
            "response.output_item.done"
                if kind.item.and_then(|i| i.r#type) == Some("image_generation_call") => {}
            "response.completed" | "response.incomplete" | "response.output_item.done"
                if !frame.truncated =>
            {
                // A final response may include both generated media and the
                // authoritative text, status, or usage for a model stream.
                model.event(&name, bytes, parse(bytes, false).as_ref(), elapsed_ms);
            }
            _ if model.protocol.is_some() && !model.meta.complete => {
                model.fail("单个模型事件超出 1 MiB，请查看原文");
            }
            _ => {}
        }
        if bytes.is_empty() {
            return;
        }
    } else {
        let value = consume(model, &name, bytes, elapsed_ms);
        if name.is_empty() {
            if bytes.trim_ascii() == b"[DONE]" {
                name = "done".into();
            } else if let Some(kind) = value.as_ref().and_then(|v| v["type"].as_str()) {
                name = kind.into();
            }
        }
    }
    if name.is_empty() {
        name = "message".into();
    }
    events.push(Event {
        elapsed_ms,
        name,
        id: frame.id,
        data: String::from_utf8(frame.data)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        truncated: frame.truncated,
        ..Default::default()
    });
}

// Keep parsing a wide array or object from amplifying a tiny HTTP body
// into hundreds of MiB of Values. Delimiters inside strings are ordinary data.
pub(crate) fn parse(bytes: &[u8], document: bool) -> Option<Value> {
    if bytes.len() > 64 * 1024 {
        let (mut quoted, mut escaped, mut nodes) = (false, false, 0);
        // Most large JSON bodies are unrelated API data. Avoid building a
        // second JSON DOM when there isn't even a possible top-level key.
        let (mut depth, mut candidate) = (0i64, !document);
        for (i, &byte) in bytes.iter().enumerate() {
            if escaped {
                escaped = false;
            } else if quoted && byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                if !quoted && !candidate && depth == 1 {
                    let field = &bytes[i + 1..];
                    candidate = [
                        b"object\"".as_slice(),
                        b"type\"",
                        b"choices\"",
                        b"output\"",
                        b"candidates\"",
                        b"\\u",
                    ]
                    .iter()
                    .any(|prefix| field.starts_with(prefix));
                }
                quoted = !quoted;
            } else if !quoted && matches!(byte, b',' | b'{' | b'[') {
                if byte != b',' {
                    depth += 1;
                }
                nodes += 1;
                if nodes > 65_536 {
                    return None;
                }
            } else if !quoted && matches!(byte, b'}' | b']') {
                depth -= 1;
            }
        }
        if !candidate {
            return None;
        }
    }
    serde_json::from_slice(bytes).ok()
}
