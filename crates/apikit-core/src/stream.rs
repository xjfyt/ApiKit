//! Bounded, display-only event history. Snapshots share immutable payloads
//! with the live receiver and with any event pinned by the inspector.

use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Arc};

const MAX_EVENTS: usize = 4096;
pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_LABEL: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    /// One-based index in the original stream, independent of retention.
    pub seq: usize,
    /// Request-relative time when the frame became available to the client.
    pub elapsed_ms: u64,
    /// Time since the previous frame. Zero for the first or coalesced frames.
    pub delta_ms: u64,
    /// Explicit event name or a display label inferred from the payload.
    pub name: String,
    /// Effective last-event ID, including any ID inherited from a prior frame.
    pub id: String,
    /// Joined data lines, or the comment text for a heartbeat.
    pub data: String,
    pub truncated: bool,
}

impl Event {
    fn size(&self) -> usize {
        self.data.len() + self.id.len() + self.name.len()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Log {
    pub events: Vec<Arc<Event>>,
    pub total: usize,
    pub dropped: usize,
}

impl Log {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct Recorder {
    events: VecDeque<Arc<Event>>,
    bytes: usize,
    total: usize,
}

impl Recorder {
    pub(crate) fn push(&mut self, mut event: Event) {
        self.total += 1;
        event.seq = self.total;
        if let Some(previous) = self.events.back() {
            event.delta_ms = event.elapsed_ms.saturating_sub(previous.elapsed_ms);
        }
        // UTF-8 replacement characters and inherited IDs can make the
        // displayed event larger than its wire representation.
        for label in [&mut event.name, &mut event.id] {
            if label.len() > MAX_LABEL {
                label.truncate(label.floor_char_boundary(MAX_LABEL));
                label.shrink_to_fit();
                event.truncated = true;
            }
        }
        let limit = MAX_BYTES - event.name.len() - event.id.len();
        if event.data.len() > limit {
            event.data.truncate(event.data.floor_char_boundary(limit));
            event.truncated = true;
        }
        if event.data.capacity() > event.data.len() + 8 {
            event.data.shrink_to_fit();
        }
        self.bytes += event.size();
        self.events.push_back(Arc::new(event));
        while self.events.len() > MAX_EVENTS || self.bytes > MAX_BYTES {
            self.bytes -= self.events.pop_front().unwrap().size();
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub(crate) fn snapshot(&self) -> Log {
        Log {
            events: self.events.iter().cloned().collect(),
            total: self.total,
            dropped: self.total - self.events.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Decoder;

    #[test]
    fn timeline_keeps_coalescing_heartbeats_and_last_event_id() {
        let mut decoder = Decoder::default();
        decoder.push(b": ping\r\n\r\nid: 1\r\nevent: update\r\ndata: fir", 12);
        let first = decoder.stream();
        assert_eq!(first.total, 1);
        let ping = &first.events[0];
        assert_eq!(
            (ping.name.as_str(), ping.data.as_str()),
            ("heartbeat", "ping")
        );
        assert_eq!((ping.seq, ping.elapsed_ms, ping.delta_ms), (1, 12, 0));
        decoder.push(
            b"st\r\ndata: second\r\n\r\nid: bad\0id\ndata: plain\n\n",
            51,
        );
        decoder.push(b"id:\nretry: 1\n\ndata: [DONE]", 53);
        assert_eq!(decoder.stream().total, 3);
        decoder.finish(200);
        let log = decoder.stream();
        assert!(decoder.snapshot().is_none());
        assert_eq!((log.total, log.dropped), (4, 0));
        assert!(Arc::ptr_eq(ping, &log.events[0]));
        let update = &log.events[1];
        assert_eq!(
            (update.seq, update.elapsed_ms, update.delta_ms),
            (2, 51, 39)
        );
        assert_eq!(update.name, "update");
        assert_eq!(update.id, "1");
        assert_eq!(update.data, "first\nsecond");
        let plain = &log.events[2];
        assert_eq!(plain.name, "message");
        assert_eq!(plain.id, "1");
        assert_eq!(plain.delta_ms, 0);
        let done = &log.events[3];
        assert_eq!(done.name, "done");
        assert_eq!(done.id, "");
        assert_eq!((done.elapsed_ms, done.delta_ms), (53, 2));
        assert_eq!(
            serde_json::from_slice::<Log>(&serde_json::to_vec(&log).unwrap()).unwrap(),
            log
        );
    }

    #[test]
    fn timeline_and_model_decoder_share_frames_not_state() {
        let mut d = Decoder::default();
        let delta = r#"{"type":"response.output_text.delta","delta":"茶🍵"}"#;
        for packet in format!("\u{feff}data: {delta}\n\n").as_bytes().chunks(1) {
            d.push(packet, 31);
        }
        d.push(b"event: custom\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n", 43);
        d.finish(100);
        let model = d.snapshot().unwrap();
        assert_eq!(model.text, "茶🍵");
        assert!(model.complete);
        let log = d.stream();
        assert_eq!(log.events[0].name, "response.output_text.delta");
        assert_eq!(log.events[0].data, delta);
        assert_eq!(log.events[1].name, "custom");
        assert_eq!(model.first_token_ms, Some(log.events[0].elapsed_ms));
    }

    #[test]
    fn declared_stream_handles_bare_data_and_json_fallback() {
        let mut d = Decoder::default();
        d.expect_events();
        d.push(b"data\n\n", 42);
        let log = d.stream();
        assert_eq!(log.total, 1);
        assert_eq!(log.events[0].data, "");
        let mut d = Decoder::default();
        d.expect_events();
        d.push(br#"{"choices":[{"message":{"content":"fallback"}}]}"#, 7);
        d.finish(8);
        assert!(d.stream().is_empty());
        assert_eq!(d.snapshot().unwrap().text, "fallback");
    }

    #[test]
    fn clipped_labels_remain_valid_across_id_inheritance_and_reset() {
        let mut d = Decoder::default();
        let label = "界".repeat(MAX_LABEL);
        d.push(
            format!("id: {label}\nevent: {label}\ndata:x\n\ndata:y\n\nid:\ndata:z\n\n").as_bytes(),
            4,
        );
        let log = d.stream();
        let first = &log.events[0];
        assert!(first.truncated);
        assert_eq!(first.name.len(), MAX_LABEL / 3 * 3);
        assert_eq!(first.id, first.name);
        assert!(log.events[1].truncated);
        assert_eq!(log.events[1].id, first.id);
        assert!(!log.events[2].truncated);
        assert!(log.events[2].id.is_empty());
    }

    #[test]
    fn large_media_does_not_break_the_surrounding_response() {
        let mut d = Decoder::default();
        d.push(
            b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"image\"}\n\n",
            5,
        );
        let data = format!(
            r#"{{"b64_json":"{}","type":"response.image_generation_call.partial_image"}}"#,
            "a".repeat(2 * 1024 * 1024)
        );
        d.push(format!("data: {data}\n\n").as_bytes(), 10);
        d.push(
            b"data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n",
            12,
        );
        d.finish(12);
        let log = d.stream();
        assert_eq!(
            log.events[1].name,
            "response.image_generation_call.partial_image"
        );
        assert_eq!(log.events[1].data, data);
        assert!(!log.events[1].truncated);
        assert!(d.snapshot().unwrap().complete);
    }

    #[test]
    fn rolling_log_caps_count_and_bytes_without_restarting_sequence_or_timing() {
        let mut d = Decoder::default();
        for i in 1..=MAX_EVENTS + 3 {
            d.push(b"data:x\n\n", i as u64);
        }
        let log = d.stream();
        assert_eq!(
            (log.events.len(), log.total, log.dropped),
            (MAX_EVENTS, MAX_EVENTS + 3, 3)
        );
        assert_eq!((log.events[0].seq, log.events[0].delta_ms), (4, 1));

        let mut rec = Recorder::default();
        for elapsed_ms in 1..=3 {
            rec.push(Event {
                data: "a".repeat(MAX_BYTES / 2),
                elapsed_ms,
                ..Default::default()
            });
        }
        let log = rec.snapshot();
        assert_eq!((log.events.len(), log.total, log.dropped), (2, 3, 1));
        assert_eq!((log.events[0].seq, log.events[0].delta_ms), (2, 1));
    }
}
