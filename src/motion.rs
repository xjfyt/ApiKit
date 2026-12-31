//! Finite, time-based tracks. No frame timer runs while the interface is idle.
//! Keys describe a small fixed set of controls, never the user's data or IDs.
use folio_render::Rect;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Page,
    Request,
    Response,
    Sheet,
    Popup,
    Toast,
    Sidebar,
    Code,
}

#[derive(Clone, Copy)]
struct Slide {
    start: Instant,
    from: Rect,
    target: Rect,
    seen: u64,
}

fn ease(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

impl Slide {
    fn at(self, now: Instant) -> (Rect, bool) {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / 0.20;
        if t >= 1. || self.from == self.target {
            return (self.target, false);
        }
        let p = ease(t);
        let v = |a: f32, b: f32| a + p * (b - a);
        let (f, b) = (self.from, self.target);
        (
            Rect::new(v(f.x, b.x), v(f.y, b.y), v(f.w, b.w), v(f.h, b.h)),
            true,
        )
    }
}

pub struct Motion {
    now: Instant,
    pub next: Option<Instant>,
    enabled: bool,
    frame: u64,
    slides: HashMap<&'static str, Slide>,
    entries: HashMap<Part, Instant>,
    press: Option<(Rect, Instant)>,
    hover: Option<(Rect, Instant)>,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            now: Instant::now(),
            next: None,
            enabled: true,
            frame: 0,
            slides: HashMap::new(),
            entries: HashMap::new(),
            press: None,
            hover: None,
        }
    }
}
impl Motion {
    pub fn begin(&mut self, enabled: bool) {
        self.begin_at(enabled, Instant::now());
    }
    fn begin_at(&mut self, enabled: bool, now: Instant) {
        self.now = now;
        self.frame += 1;
        self.next = None;
        self.enabled = enabled;
        if !enabled {
            self.slides.clear();
            self.entries.clear();
            self.press = None;
            self.hover = None;
        }
    }
    fn tick(&mut self) {
        self.next = Some(self.now + Duration::from_millis(16));
    }
    pub fn start(&mut self, part: Part) {
        self.entries.insert(part, Instant::now());
    }
    pub fn show(&mut self, part: Part) -> f32 {
        if !self.enabled {
            return 1.;
        }
        let Some(start) = self.entries.get(&part) else {
            return 1.;
        };
        let elapsed = self.now.saturating_duration_since(*start).as_secs_f32();
        let seconds = match part {
            Part::Sheet | Part::Page | Part::Sidebar => 0.21,
            Part::Toast => 0.19,
            Part::Popup => 0.13,
            _ => 0.17,
        };
        if elapsed < seconds {
            self.tick();
        }
        ease(elapsed / seconds)
    }
    pub fn slide(&mut self, key: &'static str, target: Rect) -> Rect {
        if !self.enabled {
            return target;
        }
        let initial = Slide {
            start: self.now,
            from: target,
            target,
            seen: self.frame,
        };
        let state = self.slides.entry(key).or_insert(initial);
        if state.seen + 1 < self.frame {
            *state = initial;
        } else if state.target != target {
            *state = Slide {
                from: state.at(self.now).0,
                ..initial
            };
        }
        state.seen = self.frame;
        let (rect, moving) = state.at(self.now);
        if moving {
            self.tick();
        }
        rect
    }
    pub fn point(&mut self, rect: Option<Rect>) {
        self.hover = rect.map(|r| (r, Instant::now()));
    }
    pub fn press(&mut self, rect: Rect) {
        self.press = Some((rect, Instant::now()));
    }
    pub fn heat(&mut self, b: Rect, over: bool) -> f32 {
        if !over {
            return 0.;
        }
        if let Some((area, at)) = self.hover
            && b == area
            && self.enabled
        {
            let t = self.now.saturating_duration_since(at).as_secs_f32() / 0.12;
            if t < 1. {
                self.tick();
            }
            return ease(t);
        }
        1.
    }
    // Release smoothly even for a press and release arriving in the same frame.
    pub fn depression(&mut self, b: Rect, held: bool) -> f32 {
        if let Some((area, at)) = self.press
            && b == area
            && self.enabled
        {
            let t = self.now.saturating_duration_since(at).as_secs_f32();
            if t < 0.175 {
                self.tick();
                if t < 0.055 {
                    return ease((t + 0.012) / 0.067);
                }
                if !held {
                    return 1. - ease((t - 0.055) / 0.12);
                }
            }
        }
        if held { 1. } else { 0. }
    }
    pub fn toast_opacity(&mut self, age: f32) -> f32 {
        if !self.enabled {
            return 1.;
        }
        if age > 2.45 {
            self.tick();
            ((2.65 - age) / 0.20).clamp(0., 1.)
        } else {
            self.show(Part::Toast)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_motion_is_continuous_and_stops_at_rest() {
        let mut m = Motion::default();
        let t = Instant::now();
        let (a, b) = (Rect::new(2., 2., 22., 22.), Rect::new(30., 2., 22., 22.));
        m.begin_at(true, t);
        assert_eq!(m.slide("test", a), a);
        assert!(m.next.is_none());
        m.begin_at(true, t);
        assert_eq!(m.slide("test", b), a);
        assert!(m.next.is_some());
        m.begin_at(true, t + Duration::from_millis(70));
        let mid = m.slide("test", b);
        assert!(mid.x > a.x && mid.x < b.x);
        assert_eq!(m.slide("test", a), mid);
        m.begin_at(true, t + Duration::from_millis(280));
        assert_eq!(m.slide("test", a), a);
        assert!(m.next.is_none());
        m.start(Part::Sheet);
        m.begin(false);
        assert_eq!(m.show(Part::Sheet), 1.);
        assert_eq!(m.slide("test", b), b);
        assert!(m.next.is_none());
    }
}
