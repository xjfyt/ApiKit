//! JSON paint uses the same glyph stops as hit testing, selection and IME.
//! The gutter never moves during a horizontal scroll.
use super::{ACCENT, Color, Editor, FontKind, Frame, INK, Rect, Row};
use crate::{
    icons,
    theme::paint,
    ui::{LINE, RED, SOFT, r},
};

impl Editor {
    pub(super) fn json_content_rect(&self, outer: Rect) -> Rect {
        let digits = self.starts.len().ilog10().max(1) - 1;
        let width = (44. + digits as f32 * 7.5).min(outer.w * 0.4);
        let footer = if outer.h >= 50. && self.diagnostic().is_some() {
            24.
        } else {
            0.
        };
        r(outer.x + width, outer.y, outer.w - width, outer.h - footer)
    }

    pub(super) fn json_gutter(&self, f: &mut Frame<'_>, outer: Rect) {
        let spec = self.view.spec;
        let area = spec.rect;
        let height = spec.height();
        let gutter = r(outer.x, outer.y, area.x - outer.x, area.h);
        f.rect_clipped(r(area.x - 6., area.y, 1., area.h), paint(LINE), 0., gutter);
        let error = self.diagnostic();
        let caret = self.row(self.selection.head);
        let preview = self.json.as_ref().unwrap().preview;
        for line in &self.view.lines {
            let y = area.y + line.index as f32 * height - self.view.y;
            let row = self.logical_row(line.index);
            let current = !preview && row == caret;
            if current {
                f.rect_clipped(
                    r(area.x, y, area.w, height),
                    paint(ACCENT).alpha(0.047),
                    3.,
                    area,
                );
            }
            let color = if error.is_some_and(|(p, _)| self.row(p) == row) {
                RED
            } else if current {
                ACCENT
            } else {
                SOFT
            };
            let number = (row + 1).to_string();
            let width = f.measure(FontKind::Mono, 11.5, &number);
            f.text(
                FontKind::Mono,
                11.5,
                area.x - 24. - width,
                y + height * 0.5 + 4.,
                &number,
                paint(color),
                gutter,
            );
            if self.fold_end(row).is_some() {
                let icon = if self.folded(row) { "right" } else { "down" };
                f.within(gutter, |f| {
                    icons::draw(
                        f,
                        icon,
                        r(area.x - 22., y + (height - 15.) * 0.5, 15., 15.),
                        paint(color),
                    )
                });
            }
        }
        if let Some((pos, message)) = error
            && outer.bottom() > area.bottom() + 1.
        {
            let row = self.row(pos);
            let column = self.error_column(pos);
            let footer = r(outer.x, area.bottom() + 2., outer.w, 22.);
            f.rect_clipped(footer, paint(RED).alpha(0.08), 6., outer);
            icons::draw(
                f,
                "alert",
                r(footer.x + 5., footer.y + 4., 14., 14.),
                paint(RED),
            );
            let text = format!("第 {} 行，第 {column} 列   ·   {message}", row + 1);
            let base = footer.y + 15.;
            f.text(
                FontKind::Ui,
                12.,
                footer.x + 24.,
                base,
                &text,
                paint(RED),
                r(footer.x, footer.y, (footer.w - 75.).max(0.), footer.h),
            );
            f.text(
                FontKind::Ui,
                12.,
                footer.right() - 61.,
                base,
                "点击定位",
                paint(RED),
                footer,
            );
        }
    }

    pub(super) fn json_line(&self, f: &mut Frame<'_>, line: &Row, left: f32, y: f32) {
        let spec = self.view.spec;
        let area = spec.rect;
        let baseline = y + spec.height() * 0.5 + spec.size * 0.348;
        let from = line.stops[0].0;
        let end = line.stops.last().unwrap().0;
        let syntax = self.syntax();
        let caret = self.selection.head;
        if !self.json.as_ref().unwrap().preview
            && self.selection.range().is_empty()
            && let Some((first, second)) = [Some(caret), caret.checked_sub(1)]
                .into_iter()
                .flatten()
                .find_map(|i| syntax.matching(i).map(|other| (i, other)))
        {
            for byte in [first, second] {
                if (from..end).contains(&byte) {
                    let start = line.position(byte);
                    let width = (line.position(byte + 1) - start).max(6.);
                    f.rect_clipped(
                        r(left + start, y + 1., width, spec.height() - 2.),
                        paint(ACCENT).alpha(0.22),
                        2.5,
                        area,
                    );
                }
            }
        }
        // Clamp token boundaries to grapheme stops. Tabs are four cells wide
        // in the editor and the original byte sequence is never rewritten.
        let mut cursor = from;
        let mut run = |until: usize, color: Color| {
            if until <= cursor {
                return;
            }
            let stop = line.stops.partition_point(|&(p, _)| p < until.min(end));
            let (until, right) = line.stops[stop];
            let x = left + line.position(cursor);
            if left + right >= area.x && x <= area.right() {
                let mut text = &self.value[cursor..until];
                let tabs;
                if text.contains('\t') {
                    tabs = text.replace('\t', "    ");
                    text = &tabs;
                }
                f.text(
                    FontKind::Mono,
                    spec.size,
                    x,
                    baseline,
                    text,
                    paint(color),
                    area,
                );
            }
            cursor = until;
        };
        for (span, color) in syntax.spans(from..end) {
            run(span.start, INK);
            run(span.end, color);
        }
        run(end, INK);
        let row = self.logical_row(line.index);
        if self.folded(row) && !line.more {
            f.text(
                FontKind::Mono,
                spec.size,
                left + line.position(end) + 8.,
                baseline,
                "…",
                paint(ACCENT),
                area,
            );
        }
        if let Some((p, _)) = self.diagnostic()
            && self.row(p) == row
            && (from..=end).contains(&p)
        {
            f.rect_clipped(
                r(left + line.position(p), y + spec.height() - 2., 8., 1.6),
                paint(RED),
                0.8,
                area,
            );
        }
    }
}
