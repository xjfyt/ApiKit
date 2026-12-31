//! Incremental SSE framing. The caller handles the JSON dialect and timing.
//! See https://html.spec.whatwg.org/multipage/server-sent-events.html#event-stream-interpretation

const MAX_FRAME: usize = 1024 * 1024;

#[derive(Default)]
pub(super) struct Frames {
    line: Vec<u8>,
    event: Vec<u8>,
    data: Vec<u8>,
    size: usize,
    started: bool,
    after_cr: bool,
}

impl Frames {
    pub(super) fn push(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(&str, &[u8]),
    ) -> Result<(), ()> {
        for &b in bytes {
            // A lone CR terminates a line immediately, even at a chunk boundary.
            let paired_lf = self.after_cr && b == b'\n';
            self.after_cr = b == b'\r';
            if paired_lf && self.size == 0 {
                continue;
            }
            // Count ignored fields and comments too. A long stream of small
            // events is fine, but an unterminated frame cannot grow forever.
            self.size += 1;
            if self.size > MAX_FRAME {
                return Err(());
            }
            if !paired_lf {
                match b {
                    b'\r' | b'\n' => self.end_line(&mut emit),
                    _ => self.line.push(b),
                }
            }
        }
        Ok(())
    }

    // Some model gateways close the stream without a final blank line.
    // Permit one last payload only at an actual EOF.
    pub(super) fn finish(&mut self, mut emit: impl FnMut(&str, &[u8])) -> Result<(), ()> {
        if self.size > MAX_FRAME {
            return Err(());
        }
        if !self.line.is_empty() {
            self.end_line(&mut emit);
        }
        self.dispatch(&mut emit);
        Ok(())
    }

    fn end_line(&mut self, emit: &mut impl FnMut(&str, &[u8])) {
        let mut line = self.line.as_slice();
        if !self.started {
            self.started = true;
            line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
        }
        if line.is_empty() {
            self.dispatch(emit);
        } else {
            let (field, value) = match line.iter().position(|&b| b == b':') {
                Some(n) => {
                    let value = &line[n + 1..];
                    (&line[..n], value.strip_prefix(b" ").unwrap_or(value))
                }
                None => (line, &[][..]),
            };
            match field {
                b"event" => {
                    self.event.clear();
                    self.event.extend_from_slice(value);
                }
                b"data" => {
                    self.data.extend_from_slice(value);
                    self.data.push(b'\n');
                }
                _ => {}
            }
        }
        self.line.clear();
    }

    fn dispatch(&mut self, emit: &mut impl FnMut(&str, &[u8])) {
        // Remove the one LF appended to the final data field. Single empty
        // payloads are heartbeats for our purposes.
        if self.data.len() > 1 {
            let event = String::from_utf8_lossy(&self.event);
            emit(&event, &self.data[..self.data.len() - 1]);
        }
        self.event.clear();
        self.data.clear();
        self.size = 0;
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
                frames
                    .push(part, |name, bytes| {
                        events.push((name.to_owned(), String::from_utf8(bytes.to_vec()).unwrap()));
                    })
                    .unwrap();
            }
            assert_eq!(
                events,
                [
                    ("文本".into(), "你好🌏\n再见".into()),
                    ("".into(), "x".into()),
                    ("".into(), "y".into()),
                ]
            );
            frames.finish(|_, _| panic!()).unwrap();
        }
    }

    #[test]
    fn fields_comments_spaces_and_name_reset() {
        let mut frames = Frames::default();
        let mut count = 0;
        frames
            .push(
                b":ping\nevent: unused\nretry: 25\n\nDATA:ignored\n\ndata:\n\n",
                |_, _| panic!(),
            )
            .unwrap();
        frames
            .push(b"data:  a:b \ndata\nid: 2\ndata:\tc\n\n", |name, data| {
                count += 1;
                assert_eq!(name, "");
                assert_eq!(data, b" a:b \n\n\tc");
            })
            .unwrap();
        frames
            .push(b"event: a\nevent:b\ndata: c\r\r", |name, data| {
                count += 1;
                assert_eq!((name, data), ("b", &b"c"[..]));
            })
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn eof_dispatches_pending_payload_once() {
        for end in ["", "\r", "\n", "\r\n"] {
            let mut frames = Frames::default();
            frames
                .push(format!("data: [DONE]{end}").as_bytes(), |_, _| panic!())
                .unwrap();
            let mut count = 0;
            frames
                .finish(|_, data| {
                    count += 1;
                    assert_eq!(data, b"[DONE]");
                })
                .unwrap();
            frames.finish(|_, _| panic!()).unwrap();
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn budget_is_per_frame_and_applies_before_line_completion() {
        let mut frames = Frames::default();
        let mut large = vec![b'x'; MAX_FRAME];
        large[..5].copy_from_slice(b"data:");
        large[MAX_FRAME - 2..].copy_from_slice(b"\n\n");
        let mut count = 0;
        for _ in 0..2 {
            frames.push(&large, |_, _| count += 1).unwrap();
        }
        assert_eq!(count, 2);
        frames.push(b"data:prefix\n", |_, _| panic!()).unwrap();
        assert!(frames.push(&large, |_, _| panic!()).is_err());
        assert!(frames.finish(|_, _| panic!()).is_err());
        assert!(
            Frames::default()
                .push(&vec![b'x'; MAX_FRAME + 1], |_, _| panic!())
                .is_err()
        );
    }
}
