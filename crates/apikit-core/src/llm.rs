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
}

impl Decoder {
    pub fn push(&mut self, mut bytes: &[u8], elapsed_ms: u64) {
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
                ) {
                    let mut frames = sse::Frames::default();
                    // The prefix cannot contain a complete event.
                    let _ = frames.push(&self.prefix, |_, _| {});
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
                if frames
                    .push(bytes, |event, payload| {
                        self.data.event(event, payload, elapsed_ms)
                    })
                    .is_err()
                {
                    self.data.fail("单个事件超出 1 MiB，请查看原文");
                    self.source = Source::Ignored;
                }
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
                if frames
                    .finish(|event, payload| self.data.event(event, payload, elapsed_ms))
                    .is_err()
                {
                    self.data.fail("单个事件超出 1 MiB，请查看原文");
                }
                self.data.eof();
            }
            Source::Probe | Source::Ignored => {}
        }
    }

    pub fn recognized(&self) -> bool {
        self.data.protocol.is_some()
    }

    /// Materializes a preview only on demand, not on every packet.
    pub fn snapshot(&self) -> Option<Output> {
        self.data.snapshot()
    }
}

// Keep parsing a wide array or object from amplifying a tiny HTTP body
// into hundreds of MiB of Values. Delimiters inside strings are ordinary data.
fn parse(bytes: &[u8], document: bool) -> Option<Value> {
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
