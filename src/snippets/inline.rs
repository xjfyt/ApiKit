//! Embedded in the response. The strip scrolls separately from the code,
//! whose viewport also stays independent of the expandable request details.
use super::{Action, CLIENTS, NamedKey, State};
use crate::{client_icons, motion::Part, ui::*};

fn language(index: usize) -> &'static str {
    match CLIENTS[index].language {
        "cURL" => "Shell",
        name => name,
    }
}
fn library(index: usize) -> &'static str {
    match CLIENTS[index].language {
        "cURL" => "cURL",
        _ => CLIENTS[index].library,
    }
}
fn languages() -> impl DoubleEndedIterator<Item = usize> {
    (0..CLIENTS.len()).filter(|&i| !(0..i).any(|prev| language(prev) == language(i)))
}
impl State {
    pub fn inline_key(&self, key: Option<NamedKey>) -> Option<Action> {
        let current = language(self.selected);
        let mut indices = languages();
        let index = indices.position(|i| language(i) == current)?;
        match key? {
            NamedKey::ArrowLeft => languages().nth(index.checked_sub(1)?).map(Action::Select),
            NamedKey::ArrowRight => indices.next().map(Action::Select),
            NamedKey::PageUp => Some(Action::Page(-1)),
            NamedKey::PageDown => Some(Action::Page(1)),
            _ => None,
        }
    }
    pub fn inline_wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        if self.list.contains(x, y) {
            self.list_offset += if dx.abs() > dy.abs() { dx } else { dy };
            true
        } else if self.viewport.contains(x, y) {
            self.scroll_x += dx;
            self.scroll_y += dy;
            true
        } else {
            false
        }
    }
}

fn strip(u: &mut Ui<'_, '_>, b: Rect, s: &mut State) {
    let current = language(s.selected);
    let mut left = 0.;
    let mut active = Rect::default();
    let cells: Vec<_> = languages()
        .map(|index| {
            let label = language(index);
            let cell = r(left, 0., u.width(label, 12.8).ceil() + 40., b.h);
            if label == current {
                active = cell;
            }
            left = cell.right();
            (index, cell)
        })
        .collect();
    let overflow = left > b.w;
    let viewport = r(b.x, b.y, if overflow { b.w - 59. } else { b.w }, b.h);
    if s.reveal || viewport.w != s.list.w {
        s.list_offset = s.list_offset.min(active.x).max(active.right() - viewport.w);
        s.reveal = false;
    }
    s.list_offset = s.list_offset.clamp(0., (left - viewport.w).max(0.));
    s.list = viewport;
    u.line(b.x, b.bottom() - 1., b.w);
    let old = u.clip;
    u.clip = old.intersect(viewport);
    let offset = viewport.x - s.list_offset.round();
    for (i, cell) in cells {
        let b = r(cell.x + offset, viewport.y, cell.w, cell.h);
        if b.x < viewport.x - 0.5 || b.right() > viewport.right() + 0.5 {
            continue;
        }
        let label = language(i);
        let on = label == current;
        let hot = u.hover(b);
        if hot && !on {
            let amount = u.io.motion.heat(b, hot);
            u.fill(b.inset(1., 3.5), ACCENT.alpha(0.068 * amount), 8.);
        }
        let icon = r(b.x + 8., b.y + (b.h - 18.) * 0.5, 18., 18.);
        client_icons::draw(u, icon, label);
        u.text(
            r(icon.right() + 5., b.y, b.w - 32., b.h),
            label,
            12.8,
            if hot || on { ACCENT } else { MUTED },
            on,
        );
        u.hit(
            b,
            A::Snippet(Action::Select(if on { s.selected } else { i })),
        );
    }
    let pos = u.slide("code-language", active.inset(6., 0.));
    u.fill(
        r(offset + pos.x, b.bottom() - 2.5, pos.w, 2.5),
        ACCENT,
        1.25,
    );
    u.clip = old;
    if overflow {
        u.fill(r(viewport.right() + 1., b.y + 8., 1., b.h - 16.), LINE, 0.);
        for (index, (icon, delta, active, tip)) in [
            ("left", -1, s.list_offset > 0.1, "向左查看更多语言"),
            (
                "right",
                1,
                s.list_offset + viewport.w < left - 0.1,
                "向右查看更多语言",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let button = r(
                viewport.right() + 3. + index as f32 * 27.,
                b.y + (b.h - 26.) * 0.5,
                26.,
                26.,
            );
            if active {
                u.tool(button, icon, A::Snippet(Action::ScrollTabs(delta)), tip);
            } else {
                u.icon(button.inset(5., 5.), icon, SOFT.alpha(0.35));
            }
        }
    }
}

fn libraries(u: &mut Ui<'_, '_>, b: Rect, state: &State) {
    let mut x = b.x;
    let name = language(state.selected);
    for i in (0..CLIENTS.len()).filter(|&i| language(i) == name) {
        let label = library(i);
        let width = u.width(label, 12.).ceil() + 18.;
        let rect = r(x, b.y + 3., width, b.h - 6.);
        let on = state.selected == i;
        let hot = u.hover(rect);
        if on || hot {
            u.fill(rect, if on { PALE } else { ACCENT.alpha(0.055) }, 6.);
        }
        u.center(rect, label, 12., if on { ACCENT } else { MUTED }, on);
        u.hit(rect, A::Snippet(Action::Select(i)));
        x += width + 3.;
    }
    if state.code.is_empty() {
        return;
    }
    let copy = r(b.right() - 90., b.y + 1., 90., b.h - 2.);
    let wrap = r(copy.x - 93., b.y, 86., b.h);
    if wrap.x > x {
        let check = r(wrap.x + 5., wrap.y + (wrap.h - 13.) * 0.5, 13., 13.);
        if state.wrap {
            u.fill(check, ACCENT, 4.);
            u.icon(check.inset(1., 1.), "check", WHITE);
        } else {
            u.border(
                check,
                if u.hover(wrap) {
                    ACCENT
                } else {
                    MUTED.alpha(0.55)
                },
                4.,
            );
        }
        u.text(
            r(check.right() + 6., wrap.y, wrap.w - 25., wrap.h),
            "自动换行",
            12.,
            MUTED,
            false,
        );
        u.hit(wrap, A::Snippet(Action::Wrap));
    }
    let hover = u.hover(copy);
    u.fill(copy, if hover { PALE } else { ACCENT.alpha(0.085) }, 8.);
    u.icon(
        r(copy.x + 10., copy.y + (copy.h - 15.) * 0.5, 15., 15.),
        "copy",
        ACCENT,
    );
    u.text(
        r(copy.x + 30., copy.y, 58., copy.h),
        "复制代码",
        12.5,
        ACCENT,
        true,
    );
    u.hit(copy, A::Snippet(Action::Copy));
}

pub fn draw(u: &mut Ui<'_, '_>, area: Rect, state: &mut State) {
    if area.h <= 0. {
        return;
    }
    state.ensure_generated();
    let old = u.clip;
    u.clip = old.intersect(area);
    u.fill(area, Color::hex(0xf6f8fc).alpha(0.50), 12.);
    u.border(area, LINE.alpha(0.9), 12.);
    let strip_area = r(area.x + 6., area.y + 1., area.w - 12., 36.);
    strip(u, strip_area, state);
    let tools = r(area.x + 10., strip_area.bottom() + 3., area.w - 20., 29.);
    libraries(u, tools, state);
    let mut y = tools.bottom() + 5.;
    state.viewport = Rect::default();
    if !state.error.is_empty() {
        let hint = r(area.x + 12., y, area.w - 24., (area.bottom() - y).max(0.));
        u.center(hint, &state.error, 12.5, RED, false);
        if u.hover(hint) {
            u.io.hint = state.error.clone();
        }
    } else {
        if !state.warnings.is_empty() || state.preview.clipped {
            let b = r(area.x + 12., y, area.w - 24., 22.);
            let tip = state
                .warnings
                .first()
                .map_or("预览已截短，复制时将包含完整代码", String::as_str);
            let msg = folio_cpui::truncate_end(tip, b.w - 30., |s| u.width(s, 12.));
            let tone = method_color("POST");
            u.fill(b, tone.alpha(0.08), 6.);
            u.icon(r(b.x + 5., b.y + 4., 14., 14.), "info", tone);
            u.text(r(b.x + 25., b.y, b.w - 30., b.h), &msg, 12., MUTED, false);
            if u.hover(b) {
                u.io.hint = if state.warnings.is_empty() {
                    tip.into()
                } else {
                    state.warnings.join(" · ")
                };
            }
            y += 25.;
        }
        let code = r(
            area.x + 4.,
            y,
            area.w - 8.,
            (area.bottom() - y - 5.).max(0.),
        );
        state.viewport = code;
        if code.h > 0. {
            let opacity = u.io.motion.show(Part::Code);
            u.layer(code.intersect(u.clip), opacity, |ui| {
                state.preview.paint(
                    ui,
                    code,
                    &state.code,
                    state.wrap,
                    &mut state.scroll_x,
                    &mut state.scroll_y,
                );
            });
        }
    }
    u.clip = old;
}
