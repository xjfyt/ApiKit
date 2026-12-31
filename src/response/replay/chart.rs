//! Replay charts use recorded arrival times. Only cumulative output usage
//! samples support token rates. Ordinary SSE frames are counted separately.
use crate::ui::*;
use apikit_core::Response;
use serde::Deserialize;
use serde_json::value::RawValue;

const MAX_BARS: usize = 72;

#[derive(Debug)]
struct Bar {
    start: u64,
    end: u64,
    count: u64,
}

impl Bar {
    fn rate(&self) -> f64 {
        self.count as f64 * 1000. / (self.end - self.start) as f64
    }
}

#[derive(Default)]
pub(super) struct Chart {
    bars: Vec<Bar>,
    peak: f64,
    tokens: bool,
    end: u64,
    ttft: Option<u64>,
}

// Skip arbitrary text, tools, images and other data without building a DOM.
fn output(data: &str) -> Option<u64> {
    #[derive(Deserialize)]
    struct Envelope<'a> {
        #[serde(borrow, alias = "usageMetadata")]
        usage: Option<&'a RawValue>,
        response: Option<&'a RawValue>,
        message: Option<&'a RawValue>,
    }
    #[derive(Deserialize)]
    struct Usage {
        #[serde(alias = "completion_tokens", alias = "candidatesTokenCount")]
        output_tokens: u64,
    }
    let outer: Envelope<'_> = serde_json::from_str(data).ok()?;
    let usage = outer.usage.or_else(|| {
        let inner = outer.response.or(outer.message)?;
        serde_json::from_str::<Envelope>(inner.get()).ok()?.usage
    })?;
    Some(
        serde_json::from_str::<Usage>(usage.get())
            .ok()?
            .output_tokens,
    )
}

fn token_bars(res: &Response) -> Option<Vec<Bar>> {
    res.llm.as_ref().filter(|m| m.streaming)?;
    let mut budget = 2 * 1024 * 1024usize;
    let mut samples = Vec::new();
    for event in &res.stream.events {
        let data = &event.data;
        budget = budget.checked_sub(data.len())?;
        if event.truncated || data.len() > 64 * 1024 {
            return None;
        }
        if event.name == "heartbeat" || !data.contains("\"usage") {
            continue;
        }
        let Some(n) = output(data) else { continue };
        if let Some((at, previous)) = samples.last_mut() {
            // A counter reset makes this stream ambiguous. Coalesced frames
            // contribute the latest total, never a zero-duration rate.
            if n < *previous || event.elapsed_ms < *at {
                return None;
            }
            if *at == event.elapsed_ms {
                *previous = n;
                continue;
            }
        }
        samples.push((event.elapsed_ms, n));
    }
    if samples.len() < 2 || samples.first()?.1 == samples.last()?.1 {
        return None;
    }
    // Merge adjacent measurements for dense streams. All endpoints remain
    // actual observations, including any long gaps between samples.
    let stride = (samples.len() - 1).div_ceil(MAX_BARS);
    let bars = (0..samples.len() - 1)
        .step_by(stride)
        .map(|i| {
            let (start, before) = samples[i];
            let (end, after) = samples[(i + stride).min(samples.len() - 1)];
            Bar {
                start,
                end,
                count: after - before,
            }
        })
        .collect();
    Some(bars)
}

fn event_bars(res: &Response, end: u64) -> Vec<Bar> {
    let log = &res.stream;
    let Some(first) = log.events.first() else {
        return vec![];
    };
    // A rolled log cannot tell us how busy the missing prefix was.
    let start = if log.dropped > 0 { first.elapsed_ms } else { 0 };
    let span = end.saturating_sub(start);
    if span == 0 {
        return vec![];
    }
    // Aim for 125 ms bins. Resolve short bursts down to 25 ms without
    // exaggerating a coalesced batch as a series of 1 ms spikes.
    let len = (span / 125)
        .clamp(10, MAX_BARS as u64)
        .min((span / 25).max(1)) as usize;
    let boundary = |i: usize| start + (i as u128 * span as u128 / len as u128) as u64;
    let mut bars: Vec<_> = (0..len)
        .map(|i| Bar {
            start: boundary(i),
            end: boundary(i + 1),
            count: 0,
        })
        .collect();
    let mut i = 0;
    for e in &log.events {
        while i + 1 < len && e.elapsed_ms >= bars[i].end {
            i += 1;
        }
        bars[i].count += 1;
    }
    bars
}

fn rate_label(value: f64) -> String {
    if value > 0. && value < 0.1 {
        "<0.1".into()
    } else if value >= 1_000_000. {
        format!("{value:.1e}")
    } else if value.fract() == 0. || value >= 1000. {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

impl Chart {
    pub(super) fn new(res: &Response) -> Self {
        let last = res.stream.events.last().map_or(0, |e| e.elapsed_ms);
        let end = res.elapsed_ms.max(last);
        let usage = token_bars(res);
        let tokens = usage.is_some();
        let observed = if res.truncated || !res.error.is_empty() {
            last
        } else {
            end
        };
        let bars = usage.unwrap_or_else(|| event_bars(res, observed));
        let peak = bars.iter().map(Bar::rate).fold(0., f64::max);
        Self {
            bars,
            peak,
            tokens,
            end: end.max(1),
            ttft: res.llm.as_ref().and_then(|m| m.first_token_ms),
        }
    }

    fn unit(&self) -> &'static str {
        if self.tokens { "Token/s" } else { "事件/s" }
    }

    pub(super) fn label(&self) -> String {
        if self.bars.is_empty() {
            "暂无速率".into()
        } else {
            format!("{}   峰值 {}", self.unit(), rate_label(self.peak))
        }
    }

    pub(super) fn draw(&self, ui: &mut Ui<'_, '_>, area: Rect, position_ms: u64) {
        if area.w < 10. || area.h < 16. {
            return;
        }
        let old = ui.clip;
        ui.clip = old.intersect(area);
        let x = |ms: u64| area.x + area.w * (ms as f64 / self.end.max(1) as f64).min(1.) as f32;
        let hover = ui.hover(area);
        let y = area.bottom() - 6.;
        ui.fill(area, Color::hex(0xf5f6fb), 8.);
        for i in 1..4 {
            ui.fill(
                r(
                    area.x + area.w * i as f32 / 4.,
                    area.y + 3.,
                    1.,
                    area.h - 6.,
                ),
                LINE.alpha(0.72),
                0.,
            );
        }
        if hover {
            ui.io.hint = "该时间段没有可用采样，拖动可定位".into();
        }
        if let (Some(first), Some(last)) = (self.bars.first(), self.bars.last()) {
            // Keep unsampled spans visually distinct from observed silence.
            for (left, right) in [(area.x, x(first.start)), (x(last.end), area.right())] {
                if right - left > 2. {
                    let b = r(left, area.y, right - left, area.h);
                    ui.fill(b, SOFT.alpha(0.08), 6.);
                    if b.w > 48. {
                        ui.center(b, "无采样", 11., MUTED, false);
                    }
                }
            }
            ui.fill(
                r(x(first.start), y, x(last.end) - x(first.start), 1.),
                SOFT.alpha(0.34),
                0.,
            );
        }
        for b in &self.bars {
            let left = x(b.start);
            let width = x(b.end) - left;
            let over = hover && ui.mouse.0 >= left && ui.mouse.0 < left + width;
            let gap = (width * 0.18).min(3.);
            let w = (width - gap).max(1.);
            if b.count > 0 {
                let h = ((area.h - 13.) * (b.rate() / self.peak) as f32).max(1.);
                let bar = r(left + gap * 0.5, y - h, w, h);
                let radius = (w * 0.4).min(3.);
                ui.fill(bar, ACCENT.alpha(if over { 0.93 } else { 0.32 }), radius);
                if !over && position_ms > b.start {
                    let clip = ui.clip;
                    ui.clip = clip.intersect(r(area.x, area.y, x(position_ms) - area.x, area.h));
                    ui.fill(bar, ACCENT.alpha(0.69), radius);
                    ui.clip = clip;
                }
            }
            if over {
                let source = if self.tokens {
                    "服务端累计输出增量"
                } else {
                    "接收事件数"
                };
                ui.io.hint = format!(
                    "{}–{} ms    ·    {source} {}    ·    {} {}    ·    拖动定位",
                    b.start,
                    b.end,
                    b.count,
                    rate_label(b.rate()),
                    self.unit()
                );
            }
        }
        let mark = |ms| x(ms).clamp(area.x + 2., area.right() - 2.);
        if let Some(ms) = self.ttft {
            let left = mark(ms);
            let mut top = area.y + 6.;
            while top < y {
                ui.fill(r(left - 0.75, top, 1.5, 3.), GREEN.alpha(0.92), 0.5);
                top += 5.;
            }
            ui.fill(r(left - 4., area.y + 1., 8., 8.), WHITE, 4.);
            ui.fill(r(left - 3., area.y + 2., 6., 6.), GREEN, 3.);
            if hover && (ui.mouse.0 - left).abs() < 4. {
                ui.io.hint = format!("首 Token  {ms} ms    ·    从发送请求到第一段可见正文");
            }
        }
        if self.bars.is_empty() {
            ui.center(area, "采样时间不足，无法计算速率", 11.5, MUTED, false);
        }
        let playhead = mark(position_ms);
        ui.fill(r(playhead - 2., area.y, 4., area.h), WHITE.alpha(0.84), 2.);
        ui.fill(r(playhead - 1., area.y, 2., area.h), ACCENT, 1.);
        ui.fill(r(playhead - 4., y - 4., 8., 8.), ACCENT, 4.);
        if hover {
            ui.fill(
                r(ui.mouse.0 - 0.5, area.y, 1., area.h),
                MUTED.alpha(0.64),
                0.,
            );
        }
        ui.clip = old;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apikit_core::{llm::Output, stream::Event};
    use std::sync::Arc;

    fn sample(data: &[(u64, &str)], end: u64) -> Response {
        let mut res = Response {
            elapsed_ms: end,
            llm: Some(Output {
                streaming: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        res.stream.events = data
            .iter()
            .enumerate()
            .map(|(i, &(elapsed_ms, body))| {
                Arc::new(Event {
                    seq: i + 1,
                    elapsed_ms,
                    data: body.into(),
                    ..Default::default()
                })
            })
            .collect();
        res.stream.total = data.len();
        res
    }

    #[test]
    fn usage_measures_only_observed_increments() {
        let res = sample(
            &[
                (100, r#"{"message":{"usage":{"output_tokens":3}}}"#),
                (100, r#"{"usage":{"output_tokens":4}}"#),
                (300, r#"{"delta":{"text":"茶"}}"#),
                (600, r#"{"usage":{"output_tokens":24}}"#),
            ],
            900,
        );
        let c = Chart::new(&res);
        assert!(c.tokens);
        assert_eq!(c.bars.len(), 1);
        assert_eq!(
            (c.bars[0].start, c.bars[0].end, c.bars[0].count),
            (100, 600, 20)
        );
        assert_eq!(c.label(), "Token/s   峰值 40");
        assert_eq!(output(r#"{"usage":{"completion_tokens":8}}"#), Some(8));
        assert_eq!(
            output(r#"{"response":{"usage":{"output_tokens":7}}}"#),
            Some(7)
        );
        assert_eq!(
            output(r#"{"usageMetadata":{"candidatesTokenCount":9}}"#),
            Some(9)
        );
        assert_eq!(output(r#"{"usage":{"total_tokens":8}}"#), None);
    }

    #[test]
    fn falling_or_single_usage_and_large_events_fall_back_to_frame_counts() {
        let a = r#"{"usage":{"output_tokens":1}}"#;
        let b = r#"{"usage":{"output_tokens":40}}"#;
        let large = "x".repeat(65537);
        for events in [
            vec![(100, b)],
            vec![(100, a), (100, b)],
            vec![(100, b), (200, a)],
            vec![(100, a), (200, a)],
            vec![(100, a), (200, &large), (300, b)],
        ] {
            let c = Chart::new(&sample(&events, 300));
            assert!(!c.tokens);
            assert_eq!(
                c.bars.iter().map(|b| b.count).sum::<u64>(),
                events.len() as u64
            );
        }
        let c = Chart::new(&sample(&[(0, "A"), (0, "B")], 0));
        assert_eq!(c.label(), "暂无速率");
    }

    #[test]
    fn usage_budget_and_incomplete_frames_leave_frame_timing_intact() {
        let a = r#"{"usage":{"output_tokens":1}}"#;
        let b = r#"{"usage":{"output_tokens":40}}"#;
        let mut res = sample(&[(10, a), (20, b)], 100);
        Arc::make_mut(&mut res.stream.events[1]).truncated = true;
        let c = Chart::new(&res);
        assert!(!c.tokens);
        assert_eq!(c.bars.iter().map(|b| b.count).sum::<u64>(), 2);

        let packet = "x".repeat(65536);
        let mut stream = vec![(10, a), (20, b)];
        stream.extend((1..=32).map(|i| (20 + i, packet.as_str())));
        let c = Chart::new(&sample(&stream, 100));
        assert!(!c.tokens);
        assert_eq!(c.bars.iter().map(|b| b.count).sum::<u64>(), 34);
    }

    #[test]
    fn unknown_prefix_and_tail_do_not_become_zero_rate_bars() {
        let mut res = sample(&[(510, "A"), (510, "B"), (1230, "C")], 2000);
        res.stream.dropped = 10;
        res.truncated = true;
        let c = Chart::new(&res);
        assert_eq!(c.bars.first().unwrap().start, 510);
        assert_eq!(c.bars.first().unwrap().count, 2);
        assert_eq!(c.bars.last().unwrap().end, 1230);
        assert_eq!(c.end, 2000);
    }

    #[test]
    fn dense_samples_merge_without_multiplying_the_total() {
        let data: Vec<_> = (0..4000)
            .map(|i| format!(r#"{{"usage":{{"output_tokens":{i}}}}}"#))
            .collect();
        let events: Vec<_> = data
            .iter()
            .enumerate()
            .map(|(i, s)| (i as u64, s.as_str()))
            .collect();
        let c = Chart::new(&sample(&events, 4000));
        assert!(c.tokens && c.bars.len() <= MAX_BARS);
        assert_eq!(c.bars.iter().map(|b| b.count).sum::<u64>(), 3999);
        assert_eq!(c.peak, 1000.);
    }

    #[test]
    fn hover_reports_interval_and_preserves_clip_in_both_appearances() {
        let mut render =
            folio_render::Renderer::offscreen(460., 70., 1., WHITE, None, None).unwrap();
        let mut io = Interact::default();
        let mut res = sample(&[(100, "hello"), (200, "world")], 500);
        res.llm.as_mut().unwrap().first_token_ms = Some(100);
        let chart = Chart::new(&res);
        for dark in [0., 1.] {
            let _scope = crate::theme::enter(dark);
            render.invalidate();
            assert!(render.draw(|f| {
                let clip = f.bounds();
                let mut ui = Ui {
                    f,
                    io: &mut io,
                    clip,
                    mouse: (175., 28.),
                };
                let area = r(10., 10., 410., 44.);
                chart.draw(&mut ui, area, 200);
                assert!(ui.io.hint.contains("200–250 ms"));
                assert!(ui.io.hint.contains("20 事件/s"));
                assert_eq!(ui.clip, clip);
                ui.mouse = (92., 30.);
                chart.draw(&mut ui, area, 500);
                assert!(ui.io.hint.contains("首 Token  100 ms"));
            }));
        }
    }
}
