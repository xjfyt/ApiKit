use super::{Action, Page, Viewer, document::Field};
use crate::ui::*;
use folio_render::FontKind;

const FONT: f32 = 13.5;
const ROW: f32 = 22.0;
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
        if let Some((state, rest)) = text.split_once(' ') {
            let tone = match state {
                "通过" => GREEN,
                "失败" => RED,
                _ => SOFT,
            };
            emit(state, tone);
            emit(rest, INK);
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

fn actions(ui: &mut Ui<'_, '_>, b: Rect, field: &Field) {
    ui.gradient(b, 7., Color::hex(0xf1edff), Color::hex(0xf8f6ff), 170.);
    ui.tool(
        r(b.x + 1., b.y, 25., b.h),
        "link",
        A::Copy(field.path.clone()),
        "复制 JSON 路径",
    );
    for (n, (text, rule)) in [
        ("设为断言", field.assertion()),
        ("提取变量", field.capture()),
    ]
    .into_iter()
    .enumerate()
    {
        let btn = r(b.x + 29. + n as f32 * 68., b.y, 66., b.h);
        if ui.hover(btn) {
            ui.fill(btn, ACCENT.alpha(0.12), 7.);
            ui.io.hint = field.path.clone();
        }
        ui.center(btn, text, 12., ACCENT, true);
        ui.hit(btn, A::AddRule(rule));
    }
}

pub(super) fn rows(ui: &mut Ui<'_, '_>, area: Rect, v: &mut Viewer) {
    if area.h <= 0. || area.w <= 0. {
        return;
    }
    let Some(doc) = &v.document else {
        return;
    };
    let saved_clip = ui.clip;
    ui.clip = ui.clip.intersect(area);
    let count = doc.lines.len();
    let gutter = 36. + (count.ilog10() as f32 * 6.).min(28.);
    let width = (area.w - gutter - 16.).max(1.);
    let height = count as f32 * ROW;
    let max_x =
        (doc.max_width as f32 * ui.f.measure(FontKind::Mono, FONT, "0") - width + 16.).max(0.);
    if v.jump {
        if let Some(hit) = doc
            .matches
            .get(v.current)
            .and_then(|start| doc.hits.get(*start))
        {
            let line = &doc.lines[hit.line];
            let text = &doc.text[line.span.clone()];
            let x = ui.f.measure(FontKind::Mono, FONT, &text[..hit.span.start]);
            v.offset = hit.line as f32 * ROW - area.h * 0.42;
            v.horizontal = x - width * 0.35;
        }
        v.jump = false;
    }
    v.offset = v.offset.clamp(0., (height - area.h).max(0.));
    v.horizontal = v.horizontal.clamp(0., max_x);
    let first = (v.offset / ROW).floor() as usize;
    let end = ((v.offset + area.h) / ROW).ceil() as usize;
    let selected = v.selected;
    for index in first..count.min(end) {
        let line = &doc.lines[index];
        let y = area.y + index as f32 * ROW - v.offset;
        let row = r(area.x, y, area.w - 7., ROW);
        let area_code = r(row.x + gutter + 5., y, width, ROW);
        let hover = ui.hover(row);
        let field = doc.field(line.number).filter(|_| !line.continued);
        ui.hit(row, A::Resp(Action::Hover(index)));
        if hover || selected == Some(index) {
            ui.fill(
                r(row.x + gutter - 2., y, row.w - gutter, ROW),
                PALE.alpha(if selected == Some(index) { 0.85 } else { 0.54 }),
                5.,
            );
        }
        if !line.continued {
            ui.center(
                r(row.x, y, gutter - 5., ROW),
                &(line.number + 1).to_string(),
                12.,
                if hover { ACCENT } else { SOFT },
                false,
            );
        } else {
            ui.center(r(row.x, y, gutter - 5., ROW), "·", 13., SOFT, false);
        }
        let text = &doc.text[line.span.clone()];
        let x = area_code.x - v.horizontal;
        let old = ui.clip;
        ui.clip = ui.clip.intersect(area_code);
        let mut hit_idx = doc.hits.partition_point(|h| h.line < index);
        let mut cursor = 0;
        let mut pen = x;
        while let Some(hit) = doc.hits.get(hit_idx).filter(|h| h.line == index) {
            pen +=
                ui.f.measure(FontKind::Mono, FONT, &text[cursor..hit.span.start]);
            if pen >= area_code.right() {
                break;
            }
            let size = ui.f.measure(FontKind::Mono, FONT, &text[hit.span.clone()]);
            let color = if hit.match_index == v.current {
                Color::hex(0xffcf70)
            } else {
                Color::hex(0xffeab0)
            };
            ui.fill(r(pen - 0.8, y + 2., size + 1.6, ROW - 4.), color, 3.);
            cursor = hit.span.end;
            pen += size;
            hit_idx += 1;
        }
        content(ui, area_code, text, v.page, doc.json && !line.continued, x);
        ui.clip = old;
        if hover || selected == Some(index) {
            if let Some(field) = field {
                actions(ui, r(row.right() - 173., y, 167., ROW), field);
            } else {
                let b = r(row.right() - 34., y, 28., ROW);
                ui.fill(b, WHITE, 6.);
                ui.tool(b, "copy", A::Copy(text.to_owned()), "复制此行");
            }
        }
    }
    if max_x > 0. {
        let w = (width * width / (width + max_x)).max(32.).min(width);
        ui.fill(
            r(
                area.x + gutter + (width - w) * v.horizontal / max_x,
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
