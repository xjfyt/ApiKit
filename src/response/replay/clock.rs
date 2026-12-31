//! Keep wall clock time and the event cursor separate: two frames in a
//! single network packet must still be individually inspectable by stepping.
use super::Action;
use apikit_core::Response;
use std::time::Instant;

pub(super) const SPEEDS: [f64; 7] = [0.25, 0.5, 1., 1.5, 2., 4., 8.];

pub(super) struct Clock {
    pub position: u64,
    pub duration: u64,
    pub count: usize,
    times: Vec<u64>,
    speed: usize,
    started: Option<(Instant, u64)>,
    partial: bool,
}

impl Clock {
    pub fn new(res: &Response) -> Self {
        let times: Vec<_> = res.stream.events.iter().map(|e| e.elapsed_ms).collect();
        let duration = times
            .last()
            .copied()
            .unwrap_or_default()
            .max(res.elapsed_ms);
        Self {
            position: duration,
            duration,
            count: times.len(),
            times,
            speed: 2,
            started: None,
            partial: res.stream.dropped > 0,
        }
    }

    pub fn playing(&self) -> bool {
        self.started.is_some()
    }

    pub fn finished(&self) -> bool {
        self.position == self.duration && self.count == self.times.len()
    }

    pub fn speed(&self) -> f64 {
        SPEEDS[self.speed]
    }

    pub fn seek(&mut self, fraction: f32) {
        self.started = None;
        self.at((self.duration.max(1) as f64 * fraction.clamp(0., 1.) as f64).round() as u64);
        if fraction <= 0. {
            self.count = 0;
        }
    }

    fn at(&mut self, ms: u64) {
        self.position = ms.min(self.duration);
        self.count = self.times.partition_point(|t| *t <= self.position);
    }

    pub fn pause(&mut self) {
        self.started = None;
    }

    pub fn advance(&mut self, now: Instant) {
        if let Some((at, start)) = self.started {
            let elapsed = now.saturating_duration_since(at).as_secs_f64();
            self.at(start.saturating_add((elapsed * 1000. * self.speed()) as u64));
            if self.finished() {
                self.pause();
            }
        }
    }

    pub fn apply(&mut self, a: Action, now: Instant) {
        let running = self.playing();
        self.advance(now);
        match a {
            Action::Toggle if running => self.pause(),
            Action::Toggle => {
                if self.finished() {
                    self.count = 0;
                    self.position = 0;
                }
                // Do not wait through a possibly hours-long, evicted prefix.
                if self.partial && self.count == 0 {
                    self.at(self.times.first().copied().unwrap_or_default());
                }
                self.started = Some((now, self.position));
            }
            Action::Speed(index) if index < SPEEDS.len() => {
                self.speed = index;
                if self.playing() {
                    self.started = Some((now, self.position));
                }
            }
            Action::Step(forward) => {
                self.pause();
                self.count = if forward {
                    (self.count + 1).min(self.times.len())
                } else {
                    self.count.saturating_sub(1)
                };
                self.position = self.current_time();
            }
            Action::Start => self.seek(0.),
            Action::Speed(_) | Action::Seek => {}
        }
    }

    fn current_time(&self) -> u64 {
        self.count
            .checked_sub(1)
            .and_then(|i| self.times.get(i))
            .copied()
            .unwrap_or_default()
    }
}
