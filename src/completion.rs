//! Ephemeral request completions. No document text or expanded variable
//! values are kept here. Revalidate against the live draft on acceptance.
mod context;
mod saved;
mod sources;
#[cfg(test)]
mod tests;

use crate::{App, editor::Editor, motion::Part, request::Field, ui::*, workbench::Work};
use sources::{Choices, choices, supported};
use winit::keyboard::{Key, NamedKey};

const ROW: f32 = 31.;
const VISIBLE: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    Pick(usize),
    Close,
}

#[derive(Default)]
pub struct State(Option<Menu>);

impl State {
    pub fn clear(&mut self) {
        self.0 = None;
    }

    pub fn site(&self) -> Option<std::ops::Range<usize>> {
        self.0
            .as_ref()
            .filter(|m| m.field == F::Req(Field::Body))
            .map(|m| m.choices.range.clone())
    }
}

struct Menu {
    choices: Choices,
    field: F,
    uid: String,
    caret: usize,
    selected: usize,
    first: usize,
    bounds: Rect,
    manual: bool,
}

impl Menu {
    fn valid(&self, f: &Focus, w: &Work) -> bool {
        self.field == f.field
            && self.caret == f.editor.caret_byte()
            && supported(f, w)
            && self.uid == w.tab().uid
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        self.first = self.first.clamp((index + 1).saturating_sub(VISIBLE), index);
    }
}

fn open(io: &mut Interact, w: &Work, manual: bool) {
    let previous = io.completion.0.take();
    let Some(f) = io.focus.as_ref() else {
        return;
    };
    let Some(choices) = choices(f, w, manual) else {
        return;
    };
    if previous.is_none() {
        io.motion.start(Part::Popup);
    }
    io.completion.0 = Some(Menu {
        choices,
        field: f.field.clone(),
        uid: w.tab().uid.clone(),
        caret: f.editor.caret_byte(),
        selected: 0,
        first: 0,
        bounds: Rect::default(),
        manual,
    });
}

pub fn typed(io: &mut Interact, w: &Work) {
    open(io, w, false)
}

fn manual(app: &mut App) {
    open(&mut app.io, &app.work, true);
    if app.io.completion.0.is_none() {
        app.work
            .notice("当前位置暂无补全项，可在对象、值或变量名中使用");
    }
}

pub fn apply(app: &mut App, action: Action) {
    let menu = app.io.completion.0.take();
    match action {
        Action::Open => {
            let field = F::Req(Field::Body);
            if !app.io.fields.contains(&field)
                || app.work.tab().request.body_kind != "json"
                || app
                    .io
                    .focus
                    .as_ref()
                    .is_some_and(|f| !f.editor.preedit.is_empty())
            {
                return;
            }
            if app.io.focus.as_ref().is_none_or(|f| f.field != field) {
                app.io.pending = None;
                app.io.json_preview = None;
                app.io.focus = Some(Focus {
                    field,
                    editor: Editor::json(app.work.tab().request.body.clone(), false, false),
                    multi: true,
                    secret: false,
                    caret: (0., 0.),
                });
            }
            manual(app);
        }
        Action::Close => {}
        Action::Pick(index) => {
            let Some((menu, focus)) = menu.zip(app.io.focus.as_mut()) else {
                return;
            };
            if !menu.valid(focus, &app.work) {
                return;
            }
            let Some(fresh) = choices(focus, &app.work, menu.manual) else {
                return;
            };
            let Some(item) = fresh.items.get(index) else {
                return;
            };
            if fresh.range != menu.choices.range || Some(item) != menu.choices.items.get(index) {
                return;
            }
            focus
                .editor
                .complete(fresh.range, &item.insert, item.slot.clone());
            app.sync();
        }
    }
}

pub fn key(app: &mut App, key: &Key, repeat: bool) -> bool {
    let modifiers = app.modifiers;
    if modifiers.control_key()
        && !modifiers.alt_key()
        && !modifiers.super_key()
        && (key == &Key::Named(NamedKey::Space) || matches!(key, Key::Character(c) if c==" "))
        && app
            .io
            .focus
            .as_ref()
            .is_some_and(|f| supported(f, &app.work))
    {
        if !repeat {
            manual(app);
        }
        return true;
    }
    let Some(menu) = app.io.completion.0.as_mut() else {
        return false;
    };
    if app
        .io
        .focus
        .as_ref()
        .is_none_or(|f| !menu.valid(f, &app.work))
    {
        app.io.completion.clear();
        return false;
    }
    let count = menu.choices.items.len();
    match key {
        Key::Named(NamedKey::Escape) => app.io.completion.clear(),
        Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Super | NamedKey::Alt) => {
            return false;
        }
        _ if !modifiers.is_empty() => {
            app.io.completion.clear();
            return false;
        }
        Key::Named(NamedKey::ArrowDown) => menu.select((menu.selected + 1) % count),
        Key::Named(NamedKey::ArrowUp) => menu.select((menu.selected + count - 1) % count),
        Key::Named(NamedKey::Tab | NamedKey::Enter) => {
            let index = menu.selected;
            if !repeat {
                apply(app, Action::Pick(index));
            }
        }
        Key::Character(_) => return false,
        _ => {
            app.io.completion.clear();
            return false;
        }
    }
    true
}

pub fn wheel(io: &mut Interact, dy: f32) -> bool {
    let Some(menu) = io.completion.0.as_mut() else {
        return false;
    };
    if !menu.bounds.contains(io.cursor.0, io.cursor.1) {
        io.completion.clear();
        return false;
    }
    if dy != 0. {
        let last = menu.choices.items.len().saturating_sub(1);
        menu.first = menu
            .first
            .saturating_add_signed(dy.signum() as isize)
            .min((last + 1).saturating_sub(VISIBLE));
        menu.selected = menu
            .selected
            .clamp(menu.first, (menu.first + VISIBLE - 1).min(last));
    }
    true
}

pub fn draw(ui: &mut Ui, w: &Work) {
    let Some(mut menu) = ui.io.completion.0.take() else {
        return;
    };
    let Some(focus) = &ui.io.focus else {
        return;
    };
    if !menu.valid(focus, w) || !ui.io.fields.contains(&menu.field) {
        return;
    }
    let (x, y) = focus.caret;
    let n = menu.choices.items.len();
    let width = 324f32.min(ui.clip.w - 18.);
    let height = n.min(VISIBLE) as f32 * ROW + 41.;
    if width < 224. || height > ui.clip.h - 20. {
        return;
    }
    let x = (x - 12.).clamp(9., ui.clip.w - width - 9.);
    let y = if y + height + 32. < ui.clip.h {
        y + 22.
    } else {
        (y - height - 6.).max(8.)
    };
    let b = r(
        x,
        y - (1. - ui.io.motion.show(Part::Popup)) * 3.,
        width,
        height,
    );
    menu.bounds = b;
    if ui.hover(b) {
        ui.io.hint.clear();
    }
    ui.hit(b, A::Completion(Action::Close));
    ui.f.shadow(b, 14., 20., 5., INK.alpha(0.16), Some(ui.f.covered(b, 14.)));
    ui.gradient(b, 14., Color::hex(0xfafbff), Color::hex(0xf3f6ff), 155.);
    ui.border(b, WHITE.alpha(0.94), 14.);
    ui.border(b.inset(-0.5, -0.5), MUTED.alpha(0.15), 14.5);
    ui.text(
        r(x + 15., b.y, 123., 33.),
        menu.choices.heading,
        12.,
        MUTED,
        true,
    );
    if width > 278. {
        ui.text(
            r(b.right() - 139., b.y, 130., 33.),
            "↑↓ 选择   Tab / ↵ 填入",
            11.6,
            MUTED,
            false,
        );
    }
    let list = r(x + 6., b.y + 34., width - 12., height - 41.);
    for (i, item) in menu
        .choices
        .items
        .iter()
        .enumerate()
        .skip(menu.first)
        .take(VISIBLE)
    {
        let row = r(list.x, list.y + (i - menu.first) as f32 * ROW, list.w, ROW);
        let selected = menu.selected == i;
        let hot = ui.hover(row);
        if selected || hot {
            ui.fill(row, PALE.alpha(if selected { 1. } else { 0.55 }), 8.);
        }
        let tint = match item.badge {
            "#" | "[]" => BLUE,
            "Aa" | "{{ }}" => GREEN,
            _ => ACCENT,
        };
        let badge = r(row.x + 6., row.y + 5.5, 34., 20.);
        ui.fill(badge, tint.alpha(0.09), 6.);
        ui.center(badge, item.badge, 11., tint, true);
        let name = r(row.x + 49., row.y, row.w - 120., ROW);
        let label = folio_cpui::truncate_middle(&item.label, name.w, |s| ui.width(s, 13.));
        ui.text(
            name,
            &label,
            13.,
            if selected { ACCENT } else { INK },
            selected,
        );
        let sw = ui.width(item.source, 11.6) + 3.;
        ui.text(
            r(row.right() - sw - 10., row.y, sw, ROW),
            item.source,
            11.6,
            MUTED,
            false,
        );
        ui.hit(row, A::Completion(Action::Pick(i)));
    }
    ui.scrollbar(list, n as f32 * ROW, menu.first as f32 * ROW);
    ui.io.completion.0 = Some(menu);
}
