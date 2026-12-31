//! Incremental SSE framing. The caller handles the JSON dialect and timing.
//! See https://html.spec.whatwg.org/multipage/server-sent-events.html#event-stream-interpretation

use crate::stream::{MAX_BYTES, MAX_LABEL};

/// Keep the existing model preview bound independent of the much larger
/// event history allowance for image-generation payloads.
pub(super) const MODEL_LIMIT: usize = 1024 * 1024;

#[derive(Default)]
pub(super) struct Frame {
    pub name: String,
    pub id: String,
    pub data: Vec<u8>,
    pub heartbeat: bool,
    pub truncated: bool,
    pub size: usize,
}

impl Frame {
    fn append(&mut self, value: &[u8]) {
        // Reserve the separator as well, especially for single-line media
        // events where appending one extra byte would double the allocation.
        self.data.reserve(value.len() + 1);
        self.data.extend_from_slice(value);
        self.data.push(b'\n');
    }
}

fn label(bytes: &[u8]) -> String {
    // Keep enough bytes for the recorder to clip at a character boundary
    // and flag long fields, without duplicating an unbounded inherited ID.
    String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_LABEL + 4)]).into_owned()
}

#[derive(Default)]
pub(super) struct Frames {
    line: Vec<u8>,
    frame: Frame,
    last_id: String,
    started: bool,
    after_cr: bool,
    in_line: bool,
}

impl Frames {
    pub(super) fn push(&mut self, bytes: &[u8], mut emit: impl FnMut(Frame)) {
        for part in bytes.split_inclusive(|b| matches!(b, b'\r' | b'\n')) {
            // A lone CR terminates a line immediately, even at a chunk boundary.
            let paired_lf = self.after_cr && part == b"\n";
            self.after_cr = part.ends_with(b"\r");
            if paired_lf {
                continue;
            }
            let remaining = MAX_BYTES.saturating_sub(self.frame.size);
            self.frame.size = self.frame.size.saturating_add(part.len());
            let ended = self.after_cr || part.ends_with(b"\n");
            let body = &part[..part.len() - usize::from(ended)];
            let retained = &body[..remaining.min(body.len())];
            // Keep tracking line boundaries beyond the budget so a single
            // oversized frame never prevents inspection of later messages.
            if ended && !self.in_line {
                if body.is_empty() {
                    self.dispatch(&mut emit);
                } else {
                    self.end_line(retained);
                }
            } else {
                self.in_line = true;
                self.line.extend_from_slice(retained);
                if ended {
                    self.flush_line();
                }
            }
        }
    }

    // Some model gateways close the stream without a final blank line.
    // Permit one last payload only at an actual EOF.
    pub(super) fn finish(&mut self, mut emit: impl FnMut(Frame)) {
        if self.in_line {
            self.flush_line();
        }
        self.dispatch(&mut emit);
    }

    fn flush_line(&mut self) {
        self.in_line = false;
        let mut line = std::mem::take(&mut self.line);
        self.end_line(&line);
        if line.capacity() <= 64 * 1024 {
            line.clear();
            self.line = line;
        }
    }

    fn end_line(&mut self, mut line: &[u8]) {
        if !self.started {
            self.started = true;
            line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
        }
        let (field, value) = match line.iter().position(|&b| b == b':') {
            Some(n) => {
                let value = &line[n + 1..];
                (&line[..n], value.strip_prefix(b" ").unwrap_or(value))
            }
            None => (line, &[][..]),
        };
        let frame = &mut self.frame;
        match field {
            b"event" => frame.name = label(value),
            b"id" if !value.contains(&0) => self.last_id = label(value),
            b"data" => {
                if frame.heartbeat {
                    frame.data.clear();
                    frame.heartbeat = false;
                }
                frame.append(value);
            }
            // Standalone comments are useful timing markers for inspection.
            // Interleaved comments never modify the actual data payload.
            b"" if line.starts_with(b":") && (frame.heartbeat || frame.data.is_empty()) => {
                frame.heartbeat = true;
                frame.append(value);
            }
            _ => {}
        }
    }

    fn dispatch(&mut self, emit: &mut impl FnMut(Frame)) {
        let mut frame = std::mem::take(&mut self.frame);
        // An empty data field is still an event. ID/retry-only blocks are
        // control fields. Notify the model decoder of oversized blocks too.
        if frame.data.pop().is_none() && frame.size <= MODEL_LIMIT {
            return;
        }
        frame.id = self.last_id.clone();
        frame.truncated = frame.size > MAX_BYTES;
        emit(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_chunk_size_preserves_utf8_bom_and_line_endings() {
        let input = "\u{feff}event: 文本\r\ndata: 你好🌏\r\ndata: 再见\r\n\r\ndata:x\r\rdata:y\n\n";
        for width in 1..=input.len() {
            let mut frames = Frames::default();
            let mut events = Vec::new();
            for part in input.as_bytes().chunks(width) {
                frames.push(part, |frame| {
                    events.push((frame.name, String::from_utf8(frame.data).unwrap()));
                });
            }
            assert_eq!(
                events,
                [
                    ("文本".into(), "你好🌏\n再见".into()),
                    ("".into(), "x".into()),
                    ("".into(), "y".into()),
                ]
            );
            frames.finish(|_| panic!());
        }
    }

    #[test]
    fn fields_comments_spaces_and_name_reset() {
        let mut frames = Frames::default();
        let mut events = vec![];
        frames.push(
            b":ping\nevent: unused\nretry: 25\n\nDATA:ignored\n\ndata:\n\n",
            |e| events.push(e),
        );
        assert_eq!(events.len(), 2);
        assert!(events[0].heartbeat);
        assert_eq!(events[0].data, b"ping");
        assert!(events[1].data.is_empty() && !events[1].heartbeat);
        frames.push(
            b":ignored\ndata:  a:b \ndata\nid: 2\n:ignored\ndata:\tc\n\n",
            |e| events.push(e),
        );
        frames.push(b"event: a\nevent:b\ndata: c\r\r", |e| events.push(e));
        assert_eq!(events.len(), 4);
        assert_eq!(events[2].name, "");
        assert_eq!(events[2].data, b" a:b \n\n\tc");
        assert_eq!(events[3].name, "b");
        assert_eq!(events[3].data, b"c");
        assert_eq!(events[3].id, "2");
    }

    #[test]
    fn eof_dispatches_pending_payload_once() {
        for end in ["", "\r", "\n", "\r\n"] {
            let mut frames = Frames::default();
            frames.push(format!("data: [DONE]{end}").as_bytes(), |_| panic!());
            let mut count = 0;
            frames.finish(|frame| {
                count += 1;
                assert_eq!(frame.data, b"[DONE]");
            });
            frames.finish(|_| panic!());
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn budget_is_per_frame_and_applies_before_line_completion() {
        let mut frames = Frames::default();
        let large = vec![b'x'; 64 * 1024];
        frames.push(b"data:", |_| panic!());
        for _ in 0..(MAX_BYTES / large.len() + 1) {
            frames.push(&large, |_| panic!());
        }
        assert_eq!(frames.line.len(), MAX_BYTES);
        let mut count = 0;
        frames.push(b"\r\nignored\r\n\r\ndata: ok\n\n", |frame| {
            count += 1;
            if count == 1 {
                assert!(frame.truncated);
                assert_eq!(frame.data.len(), MAX_BYTES - 5);
            } else {
                assert!(!frame.truncated);
                assert_eq!(frame.data, b"ok");
            }
        });
        assert_eq!(count, 2);
    }
}
