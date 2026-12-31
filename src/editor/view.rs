//! Only visible rows are shaped. A movable byte window limits work for minified
//! JSON and giant URLs. All pointer hits use the same advances as the glyphs.
use super::{Editor, snap_right};
use folio_render::{Color, Faux, FontKind, Frame, Rect};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

mod json;

const INK: Color = Color::hex(0x17243c);
const ACCENT: Color = Color::hex(0x7356e5);
const SELECTION: Color = Color::hex(0xddd7ff);

struct Row {
    index: usize,
    text: String,
    stops: Vec<(usize, f32)>,
    composition: Option<(f32, f32)>,
    more: bool,
}

impl Row {
    fn position(&self, byte: usize) -> f32 {
        self.stops[self
            .stops
            .partition_point(|&(p, _)| p < byte)
            .min(self.stops.len() - 1)]
        .1
    }
    fn nearest(&self, x: f32) -> usize {
        let ix = self
            .stops
            .partition_point(|&(_, p)| p < x)
            .min(self.stops.len() - 1);
        if ix > 0 && x < 0.5 * (self.stops[ix - 1].1 + self.stops[ix].1) {
            self.stops[ix - 1].0
        } else {
            self.stops[ix].0
        }
    }

    fn shape(
        f: &mut Frame<'_>,
        spec: &Spec,
        index: usize,
        raw: &str,
        range: Range<usize>,
        composition: (&str, Range<usize>),
    ) -> Self {
        let lo = snap_right(raw, (range.start + spec.skip).min(range.end));
        let hi = snap_right(raw, (lo + spec.limit()).min(range.end));
        let (preedit, replace) = composition;
        let mut text = String::with_capacity(hi - lo);
        let mut stops = Vec::with_capacity(hi - lo + 1);
        let mut span = None;
        let mut count = 0;
        let mut add = |s: &str| -> usize {
            if spec.masked {
                text.push('•');
                1
            } else if s == "\t" {
                text.push_str("    ");
                4
            } else {
                text.push_str(s);
                s.chars().count()
            }
        };
        for (offset, g) in raw[lo..hi]
            .grapheme_indices(true)
            .chain(std::iter::once((hi - lo, "")))
        {
            let p = lo + offset;
            stops.push((p, count));
            if !preedit.is_empty() && p == replace.start {
                let start = count;
                for grapheme in preedit.graphemes(true) {
                    count += add(grapheme);
                }
                span = Some((start, count));
            }
            if !g.is_empty() && (preedit.is_empty() || !replace.contains(&p)) {
                count += add(g);
            }
        }
        let mut widths = f.advances_in(
            spec.font(),
            Faux::default(),
            spec.size,
            &text,
            0..text.len(),
        );
        let mut width = 0.;
        for x in &mut widths {
            let w = *x;
            *x = width;
            width += w;
        }
        widths.push(width);
        let at = |n: usize| widths.get(n).copied().unwrap_or(width);
        let stops = stops.into_iter().map(|(p, i)| (p, at(i))).collect();
        Self {
            index,
            text,
            stops,
            composition: span.map(|(a, b)| (at(a), at(b))),
            more: hi < range.end,
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Spec {
    rect: Rect,
    size: f32,
    multi: bool,
    masked: bool,
    skip: usize,
}

impl Spec {
    fn font(self) -> FontKind {
        if self.multi {
            FontKind::Mono
        } else {
            FontKind::Ui
        }
    }
    fn height(self) -> f32 {
        if self.multi {
            (self.size * 1.52).round().max(1.)
        } else {
            self.rect.h.max(1.)
        }
    }
    fn limit(self) -> usize {
        ((self.rect.w * 4.) as usize).max(1024)
    }
}

#[derive(Default)]
pub(super) struct View {
    spec: Spec,
    lines: Vec<Row>,
    x: f32,
    y: f32,
    composition: String,
    pending: Option<(f32, f32, bool)>,
}

impl View {
    pub(super) fn invalidate(&mut self) {
        self.lines.clear();
    }
    pub(super) fn page_lines(&self) -> isize {
        ((self.spec.rect.h / self.spec.height()) as isize - 1).max(1)
    }
    fn row(&self, index: usize) -> Option<&Row> {
        self.lines
            .get(index.checked_sub(self.lines.first()?.index)?)
    }
    fn hit(&self, x: f32, y: f32) -> usize {
        let index = ((y - self.spec.rect.y + self.y) / self.spec.height()).floor() as usize;
        let first = self.lines[0].index;
        let line = &self.lines[index.saturating_sub(first).min(self.lines.len() - 1)];
        line.nearest(x - self.spec.rect.x + self.x)
    }
}

impl Editor {
    pub(crate) fn gutter_right(&self) -> f32 {
        self.view.spec.rect.x
    }

    pub fn gutter_hit(&self, x: f32) -> bool {
        self.is_json() && x < self.gutter_right()
    }

    pub fn click(&mut self, x: f32, y: f32, shift: bool) {
        if self.view.lines.is_empty() {
            self.view.pending = Some((x, y, shift));
        } else {
            let mut byte = self.view.hit(x, y);
            let rect = self.view.spec.rect;
            if !shift && self.is_json() {
                if y >= rect.bottom()
                    && let Some((pos, _)) = self.diagnostic()
                {
                    self.set_head(snap_right(&self.value, pos), false);
                    return;
                }
                if self.gutter_hit(x) && self.toggle_fold(self.row(byte)) {
                    return;
                }
            }
            // Extend beyond the visible region during a drag. The next redraw
            // scrolls the new insertion point into view without moving the anchor.
            if shift {
                let row = self.row(byte);
                let line = self.line(row);
                if self.view.spec.multi && y < rect.y && row > 0 {
                    byte = self.line(row - 1).end;
                } else if self.view.spec.multi && y >= rect.bottom() && row + 1 < self.starts.len()
                {
                    byte = self.starts[row + 1];
                } else if x < rect.x && byte > line.start {
                    byte = super::prev(&self.value, byte);
                } else if x >= rect.right() && byte < line.end {
                    byte = super::next(&self.value, byte);
                }
            }
            if !self.preedit.is_empty() {
                self.preedit.clear();
            }
            self.set_head(byte, shift);
        }
    }

    pub fn wheel(&mut self, delta: f32) {
        if !self.view.spec.multi {
            self.wheel_x(delta);
            return;
        }
        self.view.y = (self.view.y + delta).max(0.);
        self.reveal = false;
    }

    pub fn wheel_x(&mut self, delta: f32) {
        self.view.x += delta;
        self.reveal = false;
    }

    fn layout(&mut self, f: &mut Frame<'_>, s: Spec, first: usize, last: usize) {
        let view = &mut self.view;
        if view.spec == s
            && view.lines.first().is_some_and(|row| row.index == first)
            && view.lines.last().is_some_and(|row| row.index == last)
            && view.composition == self.preedit
        {
            return;
        }
        view.spec = s;
        view.composition.clone_from(&self.preedit);
        view.invalidate();
        let selected = self.selection.range();
        for i in first..=last {
            let range = self.line(self.logical_row(i));
            let row = Row::shape(
                f,
                &s,
                i,
                &self.value,
                range,
                (&self.preedit, selected.clone()),
            );
            self.view.lines.push(row);
        }
    }

    /// The returned insertion point uses logical window coordinates so the host
    /// can update the system IME candidate window without inspecting text.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        f: &mut Frame<'_>,
        rect: Rect,
        size: f32,
        multi: bool,
        masked: bool,
        caret_visible: bool,
    ) -> (f32, f32) {
        if rect.w <= 0. || rect.h <= 0. {
            return (rect.x, rect.y);
        }
        let outer = rect;
        let json = self.is_json() && !masked && multi;
        let rect = if json {
            self.json_content_rect(outer)
        } else {
            outer
        };
        let mut spec = Spec {
            rect,
            size,
            multi,
            masked,
            skip: self.view.spec.skip,
        };
        let line_height = spec.height();
        let selected = self.selection.range();
        let composing = !self.preedit.is_empty();
        let pos = if composing {
            selected.start
        } else {
            self.selection.head
        };
        let caret_row = self.row(pos);
        let caret_line = self.visual_row(caret_row);
        let count = self.visible_lines();
        let total = count as f32 * line_height;
        let view = &mut self.view;
        let reveal = self.reveal
            || (view.spec.rect.w == 0. && view.pending.is_none())
            || view.composition != self.preedit
            || (view.spec.rect.w > 0.
                && (rect.w != view.spec.rect.w || rect.h != view.spec.rect.h));
        if reveal {
            let top = caret_line as f32 * line_height;
            view.y = view.y.min(top).max(top + line_height - rect.h);
            let column = pos - self.starts[caret_row];
            if (spec.skip > 0 && column < spec.skip + spec.limit() / 4)
                || column > spec.skip + spec.limit() * 3 / 4
            {
                spec.skip = column.saturating_sub(spec.limit() / 2);
                view.x = 0.;
            }
        }
        view.y = view.y.clamp(0., (total - rect.h).max(0.));
        let first = (view.y / line_height).floor() as usize;
        let last = ((view.y + rect.h) / line_height).ceil() as usize;
        let first = first.min(count - 1);
        let last = last.saturating_sub(1).clamp(first, count - 1);
        self.layout(f, spec, first, last);
        if let Some((x, y, shift)) = self.view.pending.take() {
            self.click(x, y, shift);
            return self.draw(f, outer, size, multi, masked, caret_visible);
        }
        let view = &mut self.view;
        if !reveal {
            // Shift the bounded text window during horizontal wheel scrolling.
            let right = view
                .lines
                .iter()
                .filter(|r| r.more)
                .max_by_key(|row| row.text.len());
            if let Some(line) = right
                && view.x + rect.w > line.position(usize::MAX)
            {
                let stop = line.stops.len() / 2;
                let dx = line.stops[stop].1;
                spec.skip += line.stops[stop].0 - line.stops[0].0;
                view.x -= dx;
            } else if view.x < 0. && spec.skip > 0 {
                let new_skip = spec.skip.saturating_sub(spec.limit() / 2);
                let idx = caret_line.clamp(first, last);
                let old_stop = view.row(idx).unwrap().stops[0].0;
                spec.skip = new_skip;
                self.layout(f, spec, first, last);
                self.view.x += self.view.row(idx).unwrap().position(old_stop);
            }
            self.layout(f, spec, first, last);
        }
        let view = &mut self.view;
        let caret_x = view
            .row(caret_line)
            .map(|line| {
                line.composition
                    .map_or_else(|| line.position(pos), |(_, end)| end)
            })
            .unwrap_or(0.);
        if reveal {
            view.x = view.x.min(caret_x).max(caret_x - rect.w + 2.);
        }
        let max_width = view
            .lines
            .iter()
            .map(|row| row.position(usize::MAX))
            .fold(caret_x, f32::max);
        view.x = view.x.clamp(0., (max_width - rect.w + 2.).max(0.));
        self.reveal = false;
        let view = &self.view;
        if json {
            self.json_gutter(f, outer);
        }
        let left = rect.x - view.x;
        let caret_height = (size * 1.23).min(line_height).min(rect.h);
        let inset = (line_height - caret_height) * 0.5;
        for line in &view.lines {
            let y = rect.y + line.index as f32 * line_height - view.y;
            if !composing && !selected.is_empty() {
                let row = self.logical_row(line.index);
                let start = self.starts[row];
                let next = self.starts.get(row + 1).copied().unwrap_or(usize::MAX);
                if selected.start < next && selected.end > start {
                    let x = left + line.position(selected.start);
                    let mut x2 = left + line.position(selected.end);
                    if selected.end >= next {
                        x2 += size * 0.45;
                    }
                    if x2 > x {
                        f.rect_clipped(
                            Rect::new(x, y, x2 - x, line_height),
                            crate::theme::paint(SELECTION),
                            2.,
                            rect,
                        );
                    }
                }
            }
            if json && !composing {
                self.json_line(f, line, left, y);
            } else {
                f.text(
                    spec.font(),
                    size,
                    left,
                    y + line_height * 0.5 + size * 0.348,
                    &line.text,
                    crate::theme::paint(INK),
                    rect,
                );
            }
            if let Some((a, b)) = line.composition {
                f.rect_clipped(
                    Rect::new(left + a, y + line_height - inset - 1., b - a, 1.),
                    crate::theme::paint(ACCENT),
                    0.,
                    rect,
                );
            }
        }
        if total > rect.h && rect.h > 28. {
            let thumb = (rect.h * rect.h / total).max(16.);
            let y = rect.y + (rect.h - thumb) * view.y / (total - rect.h);
            f.rect_clipped(
                Rect::new(rect.right() - 4., y, 3., thumb),
                crate::theme::paint(INK).alpha(0.23),
                1.5,
                rect,
            );
        }
        let x = left + caret_x;
        let y = rect.y + caret_line as f32 * line_height - view.y + inset;
        if (caret_visible || composing) && (selected.is_empty() || composing) {
            f.rect_clipped(
                Rect::new(x, y, 1.55, caret_height),
                crate::theme::paint(ACCENT),
                0.75,
                rect,
            );
        }
        (
            x.clamp(rect.x, rect.right()),
            y.clamp(rect.y, rect.bottom()),
        )
    }
}
