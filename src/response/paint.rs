use super::reader::{self, FONT, ROW, Row, action};
use super::{Action, Page, Viewer, document::Field};
use crate::ui::*;
use folio_render::FontKind;

const STRING: Color = Color::hex(0x00835e);
const NUMBER: Color = Color::hex(0xb46113);

fn quoted_end(line: &str) -> Option<usize> {
    if !line.starts_with('"') {
        return None;
    }
    let mut escaped = false;
    for (n, b) in line.bytes().enumerate().skip(1) {
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            return Some(n + 1);
        }
    }
    None
}

// Pretty JSON has at most one scalar per visible line. Never tokenize offscreen text.
fn json_line(mut line: &str, mut emit: impl FnMut(&str, Color)) {
    let trimmed = line.trim_start();
    emit(&line[..line.len() - trimmed.len()], MUTED);
    line = trimmed;
    if let Some(n) = quoted_end(line)
        && let Some(rest) = line[n..].strip_prefix(": ")
    {
        emit(&line[..n], BLUE);
        emit(": ", MUTED);
        line = rest;
    }
    let scalar = line.strip_suffix(',').unwrap_or(line);
    let color = match scalar.as_bytes().first() {
        Some(b'"') => STRING,
        Some(b'-' | b'0'..=b'9') => NUMBER,
        Some(b't' | b'f' | b'n') => ACCENT,
        _ => MUTED,
    };
    emit(scalar, color);
    if line.len() != scalar.len() {
        emit(",", MUTED);
    }
}

fn content(ui: &mut Ui<'_, '_>, area: Rect, text: &str, page: Page, json: bool, x: f32) {
    let mut pen = x;
    let baseline = area.y + area.h * 0.5 + FONT * 0.348;
    let clip = ui.clip.intersect(area);
    let mut emit = |s: &str, c: Color| {
        if pen < clip.right() && !s.is_empty() {
            pen = ui.f.text(
                FontKind::Mono,
                FONT,
                pen,
                baseline,
                s,
                crate::theme::paint(c),
                clip,
            );
        }
    };
    if json {
        json_line(text, emit);
    } else if page == Page::Checks {
        if let Some((state, _)) = text.split_once(' ') {
            let tone = match state {
                "通过" => GREEN,
                "失败" => RED,
                _ => SOFT,
            };
            emit(state, tone);
            emit(&text[state.len()..], INK);
        } else {
            emit(text, INK);
        }
    } else if matches!(page, Page::Headers | Page::Cookies)
        && let Some(n) = text.find(if page == Page::Headers { ':' } else { '=' })
    {
        emit(&text[..n], BLUE);
        emit(&text[n..], INK);
    } else {
        emit(text, INK);
    }
}

fn actions(ui: &mut Ui<'_, '_>, b: Rect, available: f32, field: &Field<'_>, line: usize) {
    // Anchor the two rule buttons at the right edge. On narrow rows the
    // context menu stays available and inline controls never obscure text.
    let full = available >= 204.;
    let width = if full {
        192.
    } else if available >= 66. {
        54.
    } else {
        28.
    };
    let b = r(b.right() - width - 6., b.y, width, ROW);
    ui.gradient(b, 7., Color::hex(0xf1edff), Color::hex(0xf8f6ff), 170.);
    ui.tool(
        r(b.x + 1., b.y, 25., b.h),
        "copy",
        action(reader::Action::CopyValue(line)),
        "复制原始 JSON 值",
    );
    if width >= 54. {
        ui.tool(
            r(b.x + 27., b.y, 25., b.h),
            "link",
            A::Copy(field.path.to_owned()),
            "复制 JSON 路径",
        );
    }
    if !full {
        return;
    }
    for (n, (text, rule)) in [
        ("设为断言", field.assertion()),
        ("提取变量", field.capture()),
    ]
    .into_iter()
    .enumerate()
    {
        let btn = r(b.x + 54. + n as f32 * 68., b.y, 66., b.h);
        if ui.hover(btn) {
            ui.fill(btn, ACCENT.alpha(0.12), 7.);
            ui.io.hint = field.path.to_owned();
        }
        ui.center(btn, text, 12., ACCENT, true);
        ui.hit(btn, A::AddRule(rule));
    }
}

// The gutter remains still on horizontal scroll. Its arrows expose JSON
// structure even before the pointer reaches a row.
fn gutter(
    ui: &mut Ui<'_, '_>,
    b: Rect,
    number: Option<usize>,
    index: usize,
    folded: Option<bool>,
    active: bool,
) {
    let tone = if active || folded == Some(true) {
        ACCENT
    } else {
        SOFT
    };
    let label = number.map_or_else(|| "·".to_owned(), |n| n.to_string());
    ui.center(r(b.x, b.y, b.w - 5., ROW), &label, 12., tone, false);
    if let Some(closed) = folded {
        let arrow = r(b.right() - 1., b.y, 19., ROW);
        let hot = ui.hover(arrow);
        if hot {
            ui.fill(arrow.inset(0., 2.), PALE, 5.);
            ui.io.hint = if closed {
                "展开此节点"
            } else {
                "折叠此节点"
            }
            .into();
        }
        ui.icon(
            r(arrow.x + 2.5, arrow.y + 4., 14., 14.),
            if closed { "right" } else { "down" },
            if hot || closed { ACCENT } else { MUTED },
        );
        ui.hit(arrow, action(reader::Action::Fold(index)));
    }
}

fn selection(
    ui: &mut Ui<'_, '_>,
    row: &Row,
    b: Rect,
    x: f32,
    span: &std::ops::Range<usize>,
    selected: &std::ops::Range<usize>,
) {
    if selected.start > span.end || selected.end <= span.start {
        return;
    }
    let left = x + row.position(selected.start);
    let tail = if selected.end > span.end { 6. } else { 0. };
    let right = x + row.position(selected.end) + tail;
    if right > left {
        ui.fill(
            r(left, b.y + 1., right - left, ROW - 2.),
            Color::hex(0xddd7ff),
            2.,
        );
    }
}

pub(super) fn rows(ui: &mut Ui<'_, '_>, area: Rect, v: &mut Viewer) {
    if area.h <= 0. || area.w <= 0. {
        return;
    }
    let Some(doc) = &mut v.document else {
        return;
    };
    if doc.lines.is_empty() {
        return;
    }
    let saved_clip = ui.clip;
    ui.clip = ui.clip.intersect(area);
    let gutter_width = 34. + (doc.lines.len().ilog10() as f32 * 6.).min(28.);
    let leading = gutter_width + if doc.json { 20. } else { 5. };
    let width = (area.w - leading - 12.).max(1.);
    if v.jump {
        if let Some((index, byte)) = doc
            .matches
            .get(v.current)
            .and_then(|start| doc.hits.get(*start))
            .map(|h| (h.line(), h.span().start))
        {
            if doc.visible_index(index).is_none() {
                doc.reveal(index);
                v.reader = Default::default();
            }
            let line = &doc.lines[index];
            let text = &doc.text[line.span()];
            let x = ui.f.measure(FontKind::Mono, FONT, &text[..byte]);
            v.offset = doc.visible_index(index).unwrap_or(0) as f32 * ROW - area.h * 0.42;
            v.horizontal = x - width * 0.35;
        }
        v.jump = false;
    }
    let max_x =
        (doc.max_width as f32 * ui.f.measure(FontKind::Mono, FONT, "0") - width + 16.).max(0.);
    let count = doc.visible_count();
    let height = count as f32 * ROW;
    v.offset = v.offset.clamp(0., (height - area.h).max(0.));
    v.horizontal = v.horizontal.clamp(0., max_x);
    let first = (v.offset / ROW).floor() as usize;
    let end = ((v.offset + area.h) / ROW).ceil() as usize;
    let (x, y0) = (
        area.x + leading - v.horizontal,
        area.y + first as f32 * ROW - v.offset,
    );
    let bounds = ui.clip.intersect(r(area.x, area.y, area.w - 7., height));
    v.reader
        .layout(ui.f, doc, bounds, (x, y0), first..count.min(end));
    let selection_range = v.reader.range();
    for (offset, row) in v.reader.rows().enumerate() {
        let index = row.index;
        let line = &doc.lines[index];
        let y = y0 + offset as f32 * ROW;
        let b = r(area.x, y, area.w - 7., ROW);
        let code = r(b.x + leading, y, width, ROW);
        let hover = ui.hover(b);
        let active = v.selected == Some(index);
        let folded = doc.folded(index);
        ui.hit(b, A::Resp(Action::Hover(index)));
        if hover || active {
            ui.fill(
                r(code.x - 5., y, b.right() - code.x + 4., ROW),
                PALE.alpha(if active { 0.85 } else { 0.54 }),
                5.,
            );
        }
        gutter(
            ui,
            r(b.x, y, gutter_width, ROW),
            (!line.continued).then_some(line.number() + 1),
            index,
            folded,
            active || hover,
        );
        let span = line.span();
        let text = &doc.text[span.clone()];
        let old = ui.clip;
        ui.clip = ui.clip.intersect(code);
        if let Some(selected) = &selection_range {
            selection(ui, row, code, x, &span, selected);
        }
        let mut hit_idx = doc.hits.partition_point(|h| h.line() < index);
        while let Some(hit) = doc.hits.get(hit_idx).filter(|h| h.line() == index) {
            let fragment = hit.span();
            let left = x + row.position(span.start + fragment.start);
            if left >= code.right() {
                break;
            }
            let right = x + row.position(span.start + fragment.end);
            let color = if hit.match_index() == v.current {
                Color::hex(0xffcf70)
            } else {
                Color::hex(0xffeab0)
            };
            ui.fill(
                r(left - 0.8, y + 2., (right - left).max(1.) + 1.6, ROW - 4.),
                color,
                3.,
            );
            hit_idx += 1;
        }
        content(ui, code, text, v.page, doc.json && !line.continued, x);
        let mut end_x = x + row.position(span.end);
        if let Some(suffix) = doc.fold_suffix(index) {
            let chip = r(end_x + 4., y + 1., ui.width(&suffix, 12.) + 14., ROW - 2.);
            ui.fill(chip, PALE, 6.);
            ui.center(chip, &suffix, 12., ACCENT, true);
            ui.hit(chip, action(reader::Action::Fold(index)));
            end_x = chip.right();
        }
        ui.clip = old;
        if (hover || active) && !v.reader.dragging() && selection_range.is_none() {
            let space = b.right() - end_x;
            let field = doc.field(line.number());
            if let Some(field) = field.as_ref().filter(|_| !line.continued)
                && space >= 40.
            {
                actions(ui, b, space, field, line.number());
            } else if space >= 40. {
                let button = r(b.right() - 34., y, 28., ROW);
                ui.fill(button, WHITE, 6.);
                ui.tool(
                    button,
                    "copy",
                    action(reader::Action::CopyLine(line.number())),
                    "复制所在行",
                );
            }
            if hover && ui.io.hint.is_empty() {
                ui.io.hint = field.map_or_else(
                    || "拖动选择文字，右键查看更多操作".to_owned(),
                    |f| format!("{}    ·    右键复制值或路径", f.path),
                );
            }
        }
    }
    if max_x > 0. {
        let w = (width * width / (width + max_x)).max(32.).min(width);
        ui.fill(
            r(
                area.x + leading + (width - w) * v.horizontal / max_x,
                area.bottom() - 3.,
                w,
                3.,
            ),
            MUTED.alpha(0.25),
            1.5,
        );
    }
    ui.scrollbar(area, height, v.offset);
    ui.clip = saved_clip;
}
