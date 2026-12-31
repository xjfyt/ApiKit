//! Reorder by insertion gaps. Only commit on release so a cancelled drag
//! leaves the scenario, open panel and any invalid editor drafts untouched.
use super::{steps::ROW, *};
use crate::workbench::Work;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Drag {
    layout: Layout,
    held: Option<Held>,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Layout {
    pub area: Rect,
    pub count: usize,
    pub expanded: usize,
    pub extra: f32,
    pub max_offset: f32,
}

struct Held {
    from: usize,
    project: usize,
    scene: String,
    steps: Vec<String>,
    start: (f32, f32),
    cursor: (f32, f32),
    active: bool,
    last: Instant,
}

impl Held {
    fn update(&mut self, x: f32, y: f32) {
        self.cursor = (x, y);
        self.active |= (x - self.start.0).hypot(y - self.start.1) >= 4.;
    }
}

impl Layout {
    fn line(&self, slot: usize, offset: f32) -> f32 {
        self.area.y - offset
            + slot as f32 * ROW
            + if slot > self.expanded { self.extra } else { 0. }
    }

    fn target(&self, held: &Held, offset: f32) -> Option<(usize, f32)> {
        let (x, y) = held.cursor;
        if !held.active || !self.area.contains(x, y) || held.from >= self.count {
            return None;
        }
        // Only the 82px headers are handles. Treat the entire rule editor
        // as the gap after its header, including while it animates.
        let local = y - self.area.y + offset;
        let panel = (self.expanded + 1) as f32 * ROW;
        let row = (local - (local - panel).clamp(0., self.extra)) / ROW;
        // A drop exactly on another handle should reach it in either direction.
        let slot = if row < held.from as f32 {
            (row - 0.5).ceil() as usize
        } else {
            (row + 0.5).floor() as usize
        }
        .min(self.count);
        let to = slot - usize::from(slot > held.from);
        Some((to, self.line(slot, offset)))
    }
}

fn current(w: &Work) -> Option<&Scenario> {
    if w.nav != 1
        || w.auto.page != 0
        || w.auto.graph
        || w.suites.open
        || w.running.is_some()
        || w.modal.is_some()
        || w.popup.is_some()
        || w.auto.delete_target.is_some()
    {
        return None;
    }
    w.p().scenarios.get(w.auto.scene)
}

pub fn press(w: &mut Work, h: &A, x: f32, y: f32) {
    w.auto.cancel_drag();
    let A::Auto(Action::DragStep(from)) = h else {
        return;
    };
    let Some(scene) = current(w) else { return };
    let layout = &w.auto.drag.layout;
    if scene.steps.len() < 2
        || scene.steps.len() != layout.count
        || *from >= layout.count
        || !layout.area.contains(x, y)
    {
        return;
    }
    w.auto.drag.held = Some(Held {
        from: *from,
        project: w.project,
        scene: scene.id.clone(),
        steps: scene.steps.clone(),
        start: (x, y),
        cursor: (x, y),
        active: false,
        last: Instant::now(),
    });
}

pub fn moved(w: &mut Work, x: f32, y: f32) -> bool {
    let Some(h) = &mut w.auto.drag.held else {
        return false;
    };
    h.update(x, y);
    true
}

pub fn release(w: &mut Work, x: f32, y: f32) -> Option<A> {
    let mut h = w.auto.drag.held.take()?;
    h.update(x, y);
    let layout = w.auto.drag.layout;
    if let Some(scene) = current(w)
        && w.project == h.project
        && scene.id == h.scene
        && scene.steps == h.steps
        && scene.steps.len() == layout.count
        && let Some((to, _)) = layout.target(&h, w.auto.offset.clamp(0., layout.max_offset))
        && to != h.from
    {
        return Some(view(Action::MoveStep(h.from, to)));
    }
    Some(A::Idle)
}

impl Automation {
    pub fn cancel_drag(&mut self) -> bool {
        self.drag.held.take().is_some()
    }
}

impl Drag {
    pub(super) fn layout(&mut self, ui: &mut Ui, layout: Layout, offset: &mut f32) {
        self.layout = layout;
        let Some(h) = self.held.as_mut() else { return };
        let now = Instant::now();
        let dt = now.duration_since(h.last).as_secs_f32().min(0.05);
        h.last = now;
        let (x, y) = h.cursor;
        let area = layout.area;
        if !h.active || !area.contains(x, y) {
            return;
        }
        let band = (area.h * 0.25).min(48.);
        let speed = ((y - area.bottom() + band).max(0.) - (area.y + band - y).max(0.)) / band;
        *offset = (*offset + speed * 630. * dt).clamp(0., layout.max_offset);
        if (speed > 0. && *offset < layout.max_offset) || (speed < 0. && *offset > 0.) {
            let tick = now + Duration::from_millis(16);
            ui.io.motion.next = Some(ui.io.motion.next.map_or(tick, |t| t.min(tick)));
        }
    }

    pub(super) fn paint(&self, ui: &mut Ui, offset: f32, scene: &Scenario) {
        let Some(h) = self.held.as_ref().filter(|h| h.active) else {
            return;
        };
        ui.io.hint.clear();
        let area = self.layout.area;
        let Some((to, line)) = self.layout.target(h, offset) else {
            return;
        };
        let top = self.layout.line(h.from, offset);
        let source = r(area.x + 45., top + 5., area.w - 56., ROW - 10.);
        ui.fill(source, ACCENT.alpha(0.1), 13.);
        ui.border(source, ACCENT.alpha(0.7), 13.);
        if to == h.from || area.h < 42. || area.w < 165. {
            return;
        }
        let line = line.clamp(area.y + 4., area.bottom() - 4.);
        let reason = flow::can_move(scene, h.from, to).err();
        let tint = if reason.is_some() { RED } else { ACCENT };
        ui.fill(r(area.x + 17., line - 1.3, area.w - 27., 2.6), tint, 1.3);
        ui.fill(r(area.x + 13., line - 4., 8., 8.), tint, 4.);
        // Anchor the label to the gap, leaving the destination's name and
        // method visible even when dragging directly over its handle.
        let label = reason.unwrap_or_else(|| format!("第 {} 步  →  第 {} 步", h.from + 1, to + 1));
        let width = (ui.width(&label, 12.5) + 26.).min(area.w - 54.);
        let badge = r(
            area.x + 45.,
            (line - 14.).clamp(area.y + 4., area.bottom() - 32.),
            width,
            28.,
        );
        ui.glass(badge, 10.);
        ui.fill(badge, tint, 10.);
        ui.center(badge, &label, 12.5, Color::hex(0xfefeff), true);
    }
}

#[cfg(test)]
mod tests;
