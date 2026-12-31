//! Passive, time-based playback of a retained SSE log. No network calls, disk
//! cache, or per-frame transcript snapshots are involved.
mod chart;
mod clock;
mod controls;
mod frame;
#[cfg(test)]
mod tests;

use super::{markdown::Markdown, placeholder};
use crate::ui::*;
use apikit_core::{
    Response,
    llm::{Output, Playback},
};
use chart::Chart;
use clock::Clock;
use frame::Frame;
use std::{
    fmt::Write,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Start,
    Toggle,
    Step(bool),
    Speed(usize),
    Seek,
}

fn action(a: Action) -> A {
    A::Resp(super::Action::Replay(a))
}

/// Keep just one prefix decoder. Seeking backwards rebuilds that prefix over
/// several redraws if necessary instead of retaining O(n²) text snapshots.
#[derive(Default)]
struct Transcript {
    decoder: Playback,
    cursor: usize,
    pending: bool,
    clipped: bool,
    output: Option<Output>,
}

impl Transcript {
    fn update(&mut self, res: &Response, count: usize) -> bool {
        if (self.cursor == count && !self.pending)
            || res.llm.is_none()
            || count == res.stream.events.len()
        {
            return true;
        }
        if count < self.cursor {
            *self = Self::default();
        }
        let mut bytes = 0;
        let started = Instant::now();
        for (i, e) in res.stream.events[self.cursor..count]
            .iter()
            .take(128)
            .enumerate()
        {
            if e.data.len() > 256 * 1024 || !self.decoder.push(e) {
                self.clipped = true;
            }
            self.cursor += 1;
            bytes += e.data.len();
            // Check wall time in small batches, so normal single-step seeks
            // remain deterministic even if the UI thread was descheduled.
            if bytes >= 96 * 1024 || (i % 8 == 7 && started.elapsed() >= Duration::from_millis(3)) {
                break;
            }
        }
        let ready = self.cursor == count;
        self.pending = !ready;
        self.output = if ready { self.decoder.snapshot() } else { None };
        ready
    }

    fn current<'a>(&'a self, res: &'a Response, count: usize) -> Option<&'a Output> {
        if count == res.stream.events.len() {
            // Use the authoritative final document, including final corrections,
            // media frames skipped by playback and any prefix evicted from SSE.
            res.llm.as_ref()
        } else if count == self.cursor {
            self.output.as_ref()
        } else {
            None
        }
    }
}

#[derive(Default)]
struct Layout {
    chart: Chart,
    transcript: Transcript,
    markdown: Markdown,
    frame: Frame,
}

#[derive(Default)]
pub(super) struct Replay {
    clock: Option<Clock>,
    rail: Rect,
    follow: bool,
    layout: Option<Box<Layout>>,
}

impl Replay {
    pub(super) fn pause(&mut self) {
        if let Some(clock) = &mut self.clock {
            clock.pause();
        }
    }

    pub(super) fn release_layout(&mut self) {
        self.pause();
        self.layout = None;
    }

    pub(super) fn seek(&mut self, x: f32) {
        if self.rail.w > 0.
            && let Some(clock) = &mut self.clock
        {
            clock.seek((x - self.rail.x) / self.rail.w);
            self.follow = true;
        }
    }

    pub(super) fn apply(&mut self, a: Action, res: &Response) {
        if matches!(a, Action::Toggle | Action::Step(_) | Action::Start) {
            self.follow = true;
        }
        self.clock
            .get_or_insert_with(|| Clock::new(res))
            .apply(a, Instant::now());
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, _dx: f32, dy: f32) -> bool {
        if let Some(layout) = &mut self.layout
            && layout.frame.wheel(x, y, dy)
        {
            return true;
        }
        if dy < 0. {
            self.follow = false;
        }
        false
    }

    pub(super) fn text(&self, res: &Response) -> String {
        let count = self
            .clock
            .as_ref()
            .map_or(res.stream.events.len(), |c| c.count);
        let pos = self.clock.as_ref().map_or(res.elapsed_ms, |c| c.position);
        let mut text = format!(
            "本地回放  {pos} ms   ·   {count} / {} 条事件\n",
            res.stream.events.len()
        );
        if let Some(layout) = &self.layout {
            let _ = writeln!(text, "{}", layout.chart.label());
            if let Some(m) = layout.transcript.current(res, count) {
                let _ = writeln!(text, "{}", m.text);
            }
        } else if count == res.stream.events.len()
            && let Some(m) = &res.llm
        {
            let _ = writeln!(text, "{}", m.text);
        }
        if let Some(e) = count.checked_sub(1).and_then(|i| res.stream.events.get(i)) {
            let _ = writeln!(
                text,
                "#{}  {} ms  +{} ms  {}\n{}",
                e.seq, e.elapsed_ms, e.delta_ms, e.name, e.data
            );
        }
        text
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        res: &Response,
        offset: &mut f32,
    ) {
        if area.w < 1. || area.h < 1. || res.stream.is_empty() {
            return;
        }
        let old = ui.clip;
        ui.clip = old.intersect(area);
        let layout = self.layout.get_or_insert_with(|| {
            Box::new(Layout {
                chart: Chart::new(res),
                ..Default::default()
            })
        });
        let clock = self.clock.get_or_insert_with(|| Clock::new(res));
        let now = Instant::now();
        clock.advance(now);
        let ready = layout.transcript.update(res, clock.count);
        // Animation preferences apply to decoration. An explicitly started
        // playback still advances with motion disabled. Schedule only while
        // visible and playing, no extra worker or idle timer.
        if !ready || clock.playing() {
            let at = now + Duration::from_millis(if ready { 33 } else { 16 });
            ui.io.motion.next = Some(ui.io.motion.next.map_or(at, |n| n.min(at)));
        }

        let b = area.inset(12., 0.);
        let h = (area.h * 0.2).clamp(38., 66.);
        let rail = r(b.x, b.y + 40., b.w, h);
        self.rail = rail;
        controls::toolbar(ui, r(b.x, b.y, b.w, 40.), clock, res);
        layout.chart.draw(ui, rail, clock.position);
        ui.hit(rail, action(Action::Seek));
        let info = r(b.x, rail.bottom() + 1., b.w, 27.);
        controls::metrics(
            ui,
            info,
            res,
            &layout.chart.label(),
            layout.transcript.clipped && clock.count < res.stream.events.len(),
        );
        ui.line(b.x, info.bottom(), b.w);
        let top = info.bottom() + 3.;
        let body = r(b.x, top, b.w, (b.bottom() - top).max(0.));
        if body.h < 3. || body.w < 32. {
            ui.clip = old;
            return;
        }
        let mut right = body;
        if res.llm.is_some() {
            let w = (body.w * 0.52).floor();
            let left = r(body.x, body.y, w - 8., body.h);
            let x = body.x + w + 4.;
            right = r(x, body.y, body.right() - x, body.h);
            ui.fill(r(x - 4., top + 2., 1., body.h - 2.), LINE, 0.);
            let current = layout.transcript.current(res, clock.count);
            let answer = current.map_or("", |m| m.text.as_str());
            if !answer.is_empty() {
                layout.markdown.draw(ui, left, answer, offset, self.follow);
            } else {
                *offset = 0.;
                let hint = if !ready {
                    "正在还原正文…"
                } else if clock.count == 0 {
                    "点击播放以还原响应"
                } else if clock.finished() {
                    "没有返回正文"
                } else if current.is_some_and(|m| !m.tools.is_empty()) {
                    "正在接收工具调用"
                } else if current.is_some_and(|m| !m.reasoning.is_empty()) {
                    "正在接收思考内容"
                } else {
                    "等待正文…"
                };
                placeholder(ui, left, hint, "clock");
            }
        }
        layout.frame.draw(ui, right, res, clock.count);
        ui.clip = old;
    }
}
