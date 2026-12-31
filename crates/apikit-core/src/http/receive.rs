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

    pub async fn read(
        &mut self,
        mut response: reqwest::Response,
        byte_limit: usize,
    ) -> Result<(), String> {
        let byte_limit = byte_limit.min(MAX_BYTES);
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
        if events {
            self.decoder.expect_events();
        }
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
            let remaining = byte_limit.saturating_sub(self.out.bytes.len());
            let bytes = &chunk[..chunk.len().min(remaining)];
            self.out.bytes.extend_from_slice(bytes);
            self.out.size = self.out.bytes.len();
            let had_events = self.decoder.has_events();
            self.decoder.push(bytes, elapsed);
            if chunk.len() > remaining {
                self.out.truncated = true;
                break;
            }
            let has_events = self.decoder.has_events();
            if self.progress.is_some() && (events || has_events) {
                // A preceding partial packet should never throttle the
                // first complete event, even for a non-model SSE stream.
                pending = had_events == has_events && Instant::now() < next_frame;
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
            stream: self.decoder.stream(),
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
        // Capture once so both precisions agree at millisecond boundaries.
        out.elapsed_us = self.start.map(|start| start.elapsed().as_micros() as u64);
        out.elapsed_ms = out.elapsed_us.unwrap_or_default() / 1000;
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
            out.stream = self.decoder.stream();
            decode(out, &self.content_type);
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn ordinary_sse_publishes_complete_events_before_eof_with_packet_times() {
        for (mime, prefix) in [
            ("text/event-stream; charset=utf-8", "extension: trace\n"),
            ("text/plain", ""),
        ] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let ready = Arc::new(tokio::sync::Notify::new());
            let server_ready = ready.clone();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = vec![];
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                let first = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nConnection: close\r\n\r\n{prefix}id: 1\nevent: progress\ndata: started\n\n"
                );
                socket.write_all(first.as_bytes()).await.unwrap();
                server_ready.notified().await;
                tokio::time::sleep(Duration::from_millis(10)).await;
                socket
                    .write_all(b"id: 2\ndata: finished\n\n")
                    .await
                    .unwrap();
            });
            let preview = std::sync::Mutex::new(None);
            let progress = |response: Response| {
                if response.stream.total == 1 {
                    *preview.lock().unwrap() = Some(response);
                    ready.notify_one();
                }
            };
            let mut receiver = Receiver::new(Some(&progress));
            let client = reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap();
            receiver.start = Some(Instant::now());
            let response = client.get(url).send().await.unwrap();
            receiver.out.status = response.status().as_u16();
            receiver.read(response, MAX_BYTES).await.unwrap();
            let done = receiver.finish(None);
            server.await.unwrap();
            let live = preview.into_inner().unwrap().unwrap();
            assert!(live.llm.is_none() && done.llm.is_none());
            assert_eq!(done.stream.total, 2);
            let first = &done.stream.events[0];
            let second = &done.stream.events[1];
            assert!(Arc::ptr_eq(first, &live.stream.events[0]));
            assert_eq!(first.name, "progress");
            assert_eq!(second.data, "finished");
            assert!(second.delta_ms > 0);
            assert_eq!(second.elapsed_ms - first.elapsed_ms, second.delta_ms);
            assert!(done.elapsed_ms >= second.elapsed_ms);
        }
    }

    #[test]
    fn cancellation_keeps_completed_events_but_never_commits_torn_data() {
        let mut receiver = Receiver::new(None);
        receiver.out.status = 200;
        receiver.decoder.push(b"data: one\n\ndata: incomplete", 1);
        let output = receiver.finish(Some("cancelled".into()));
        assert!(output.truncated);
        assert_eq!(output.stream.total, 1);
        assert_eq!(output.stream.events[0].data, "one");
    }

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
