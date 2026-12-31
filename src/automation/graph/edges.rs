//! Connections use rounded corners and arrowheads in logical pixels. Keep
//! return paths bounded to the viewport even for thousand-step spans.
use super::*;
use folio_render::{LineCap, LineJoin, Path, StrokeStyle};

fn stroke(ui: &mut Ui, path: &Path, color: Color) {
    let style = StrokeStyle::new(1.5)
        .cap(LineCap::Round)
        .join(LineJoin::Round);
    ui.f.stroke_path(path, style, crate::theme::paint(color), ui.clip);
}

pub(super) fn grid(ui: &mut Ui, b: Rect) {
    ui.fill(b, BACK.alpha(0.6), 14.);
    let mut y = b.y + 16.;
    while y < b.bottom() - 10. {
        let mut x = b.x + 16.;
        while x < b.right() - 10. {
            ui.fill(r(x, y, 1.8, 1.8), SOFT.alpha(0.23), 0.9);
            x += 24.;
        }
        y += 24.;
    }
}

fn pin(ui: &mut Ui, x: f32, y: f32, color: Color) {
    ui.fill(r(x - 4., y - 4., 8., 8.), color, 4.);
    ui.fill(r(x - 2., y - 2., 4., 4.), WHITE, 2.);
}

fn arrow(path: &mut Path, x: f32, y: f32) {
    path.move_to(x - 4., y - 5.)
        .line_to(x, y)
        .line_to(x + 4., y - 5.);
}

pub(super) fn down(ui: &mut Ui, x: f32, y: f32, s: Spacing) {
    let mut path = Path::new();
    path.move_to(x, y - s.gap).line_to(x, y - 4.);
    arrow(&mut path, x, y - 4.);
    stroke(ui, &path, SOFT.alpha(0.85));
}

pub(super) fn lane(ui: &mut Ui, band: Rect, x: f32, color: Color, label: &str, s: Spacing) -> Rect {
    let cx = band.x + band.w / 2.;
    let bend = (x - cx).signum() * 10.;
    let split = band.y + (s.fork + CAP) / 2. - 2.;
    let top = band.y + s.fork;
    let end = band.bottom();
    let mut path = Path::new();
    path.move_to(cx, band.y + CAP)
        .line_to(cx, split - 10.)
        .quad_to(cx, split, cx + bend, split)
        .line_to(x - bend, split)
        .quad_to(x, split, x, split + 10.)
        .line_to(x, top - 4.);
    arrow(&mut path, x, top - 4.);
    path.move_to(x, top + s.card)
        .line_to(x, end - 10.)
        .quad_to(x, end, x - bend, end)
        .line_to(cx, end);
    stroke(ui, &path, color.alpha(0.66));
    let width = ui.width(label, 11.5) + 19.;
    let tag = r((x + cx - width) / 2., split - 11., width, 22.);
    ui.fill(tag, WHITE, 11.);
    ui.fill(tag, color.alpha(0.08), 11.);
    ui.border(tag, color.alpha(0.18), 11.);
    ui.center(tag, label, 11.5, color, true);
    pin(ui, cx, end, SOFT);
    tag
}

pub(super) fn cycle(ui: &mut Ui, b: Rect, cycle: &Cycle, count: usize, s: Spacing) {
    let start = (b.y - 4.).max(ui.clip.y - 24.);
    let end = (b.bottom() + 8.).min(ui.clip.bottom() + 24.);
    let frame = r(b.x - 33., start, b.w + 66., end - start);
    ui.fill(frame, ACCENT.alpha(0.038), 18.);
    ui.border(frame, ACCENT.alpha(0.18), 18.);

    let first = cycle.first + 1;
    let range = if cycle.end == first {
        first.to_string()
    } else {
        format!("{first}–{}", cycle.end)
    };
    let label = format!("循环 {count} 轮   ·   步骤 {range}");
    let cx = b.x + b.w / 2.;
    let header = nodes::chip(ui, cx, b.y, b.w - 18., &label, "refresh", ACCENT);
    nodes::edit(ui, header, cycle.first, "编辑循环范围和轮数");
    down(ui, cx, b.y, s);
    let right = b.right() + 19.;
    let top = (b.y + CAP / 2.).max(ui.clip.y - 24.);
    let exit = b.bottom().min(ui.clip.bottom() + s.exit + 4.);
    let tip = header.right() + 4.;
    let mut path = Path::new();
    path.move_to(cx, exit - s.exit)
        .line_to(cx, exit)
        .line_to(right - 10., exit)
        .quad_to(right, exit, right, exit - 10.)
        .line_to(right, top + 10.)
        .quad_to(right, top, right - 10., top)
        .line_to(tip, top)
        .move_to(tip + 5., top - 4.)
        .line_to(tip, top)
        .line_to(tip + 5., top + 4.);
    stroke(ui, &path, ACCENT.alpha(0.70));
    pin(ui, cx, exit, ACCENT);
}
