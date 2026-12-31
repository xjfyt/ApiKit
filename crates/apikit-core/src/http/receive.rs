use super::{MAX_BYTES, decode, millis, network_error};
use crate::{Response, llm};
use reqwest::header::CONTENT_TYPE;
use std::time::{Duration, Instant};

// Limit transient UI copies independently of the final download. This is
// enough to inspect the start of the stream; the decoder keeps aggregating
// visible text even after the raw preview has reached this bound.
const LIVE_BYTES: usize = 256 * 1024;

pub(super) type Progress<'a> = dyn Fn(Response) + Send + Sync + 'a;

/// Own the in-flight bytes and decoder outside the timeout/cancellation
/// future. Dropping the transfer never drops already received output.
pub(super) struct Receiver<'a> {
    pub out: Response,
    pub start: Option<Instant>,
    progress: Option<&'a Progress<'a>>,
    content_type: String,
    decoder: llm::Decoder,
}

impl<'a> Receiver<'a> {
    pub fn new(progress: Option<&'a Progress<'a>>) -> Self {
        Self {
            out: Response::default(),
            start: None,
            progress,
            content_type: String::new(),
            decoder: llm::Decoder::default(),
        }
    }

    pub async fn read(&mut self, mut response: reqwest::Response) -> Result<(), String> {
        self.content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let events = self
            .content_type
            .split(';')
            .next()
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("text/event-stream"));
        let mut next_frame = Instant::now();
        let mut pending = false;
        loop {
            // Flush the last coalesced update even if the server pauses after
            // several frames in quick succession (e.g. role, then first word).
            let chunk = if pending {
                tokio::select! {
                    biased;
                    () = tokio::time::sleep_until(next_frame.into()) => {
                        next_frame = self.preview();
                        pending = false;
                        continue;
                    }
                    next = response.chunk() => next,
                }
            } else {
                response.chunk().await
            };
            let Some(chunk) = chunk.map_err(network_error)? else {
                break;
            };
            if chunk.is_empty() {
                continue;
            }
            let elapsed = self.start.map_or(0, millis);
            self.out.timing.first_byte_ms.get_or_insert(elapsed);
            let remaining = MAX_BYTES - self.out.bytes.len();
            let bytes = &chunk[..chunk.len().min(remaining)];
            self.out.bytes.extend_from_slice(bytes);
            self.out.size = self.out.bytes.len();
            self.decoder.push(bytes, elapsed);
            if chunk.len() > remaining {
                self.out.truncated = true;
                break;
            }
            if self.progress.is_some() && (events || self.decoder.recognized()) {
                pending = Instant::now() < next_frame;
                if !pending {
                    next_frame = self.preview();
                }
            }
        }
        Ok(())
    }

    fn preview(&self) -> Instant {
        let Some(publish) = self.progress else {
            return Instant::now();
        };
        let out = &self.out;
        let elapsed_ms = self.start.map_or(0, millis);
        let mut timing = out.timing.clone();
        timing.read_ms = Some(elapsed_ms.saturating_sub(out.head_ms));
        let mut raw = &out.bytes[..out.size.min(LIVE_BYTES)];
        // Defer a trailing partial UTF-8 sequence to the next chunk.
        if let Err(e) = std::str::from_utf8(raw)
            && e.error_len().is_none()
        {
            raw = &raw[..e.valid_up_to()];
        }
        publish(Response {
            status: out.status,
            head_ms: out.head_ms,
            elapsed_ms,
            size: out.size,
            headers: out.headers.clone(),
            final_url: out.final_url.clone(),
            body: String::from_utf8_lossy(raw).into_owned(),
            truncated: out.size > LIVE_BYTES,
            llm: self.decoder.snapshot(),
            timing,
            ..Default::default()
        });
        // Back off when every frame contains a large document. The final
        // response bypasses the rate limit, including an early cancellation.
        let interval = if out.size <= LIVE_BYTES {
            50
        } else if out.size <= 1_048_576 {
            100
        } else {
            200
        };
        Instant::now() + Duration::from_millis(interval)
    }

    pub fn finish(mut self, error: Option<String>) -> Response {
        let out = &mut self.out;
        out.elapsed_ms = self.start.map_or(0, millis);
        if let Some(message) = error {
            out.error = message;
            out.truncated |= out.status != 0;
        }
        if out.status != 0 {
            out.timing.read_ms = Some(out.elapsed_ms.saturating_sub(out.head_ms));
            if !out.truncated {
                self.decoder.finish(out.elapsed_ms);
            }
            out.llm = self.decoder.snapshot();
            decode(out, &self.content_type);
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_cap_does_not_cut_a_codepoint_or_change_the_completed_body() {
        let preview = std::sync::Mutex::new(None);
        let sink = |frame| *preview.lock().unwrap() = Some(frame);
        let mut receiver = Receiver::new(Some(&sink));
        let prefix = "a".repeat(LIVE_BYTES - 1);
        let full = format!("{prefix}中文");
        receiver.out.status = 200;
        receiver.out.size = full.len();
        receiver.out.bytes = full.as_bytes().into();
        receiver.preview();
        let partial = preview.lock().unwrap().take().unwrap();
        assert!(partial.truncated);
        assert!(partial.bytes.is_empty());
        assert_eq!(partial.body, prefix);
        let completed = receiver.finish(None);
        assert!(!completed.truncated);
        assert_eq!(completed.body, full);
    }
}
