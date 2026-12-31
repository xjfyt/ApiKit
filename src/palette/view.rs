use super::{Action, Entry, Scope, State, Target};
use crate::{ui::*, workbench::Work};

const ROW: f32 = 50.;
const HEAD: f32 = 112.;
const FOOT: f32 = 48.;

fn action(a: Action) -> A {
    A::Palette(a)
}

pub(crate) fn draw(ui: &mut Ui<'_, '_>, w: &mut Work) {
    let old = ui.clip;
    let screen = ui.f.bounds();
    let width = (screen.w - 44.).clamp(400., 680.);
    let count = ((screen.h - 88. - HEAD - FOOT) / ROW).floor().clamp(3., 8.);
    let card = crate::dialogs::frame(ui, width, HEAD + ROW * count + FOOT);
    let state = &mut w.palette;
    state.update(&w.entry);
    state.visible = count as usize;
    header(ui, card, &w.entry);
    filters(ui, card, state);
    let body = r(card.x + 10., card.y + HEAD, card.w - 20., count * ROW);
    list(ui, body, state, &mut w.dialog_y);
    footer(
        ui,
        card,
        &super::catalog::label(&w.projects[w.project].name),
    );
    ui.clip = old;
}

fn header(ui: &mut Ui<'_, '_>, card: Rect, text: &str) {
    let b = r(card.x + 18., card.y + 15., card.w - 36., 40.);
    let lens = r(b.x, b.y + 9., 22., 22.);
    ui.icon(lens, "search", ACCENT);
    let esc = r(b.right() - 44., b.y + 6., 44., 28.);
    keycap(ui, esc, "Esc", ui.hover(esc));
    ui.hit(esc, A::Dismiss);
    if ui.hover(esc) {
        ui.io.hint = "关闭搜索".into();
    }
    let clear = !text.is_empty();
    let right = if clear { esc.x - 42. } else { esc.x - 12. };
    let field = r(lens.right() + 11., b.y, right - lens.right() - 11., b.h);
    ui.input(
        field,
        F::Dialog,
        text,
        if card.w < 510. {
            "查找项目或资源"
        } else {
            "搜索项目、接口路径、文档、测试或命令"
        },
        false,
        false,
    );
    if clear {
        // Clear stays outside the editable area so the caret and the end of
        // long pasted queries remain visible.
        ui.tool(
            r(esc.x - 37., b.y + 6., 28., 28.),
            "close",
            action(Action::Clear),
            "清空搜索",
        );
    }
}

fn keycap(ui: &mut Ui<'_, '_>, b: Rect, text: &str, on: bool) {
    ui.fill(b, if on { PALE } else { WHITE.alpha(0.85) }, 7.);
    ui.border(b, if on { ACCENT.alpha(0.25) } else { LINE }, 7.);
    ui.center(b, text, 11.8, if on { ACCENT } else { MUTED }, true);
}

fn filters(ui: &mut Ui<'_, '_>, card: Rect, s: &State) {
    let scopes = [
        (Scope::All, "全部"),
        (Scope::Projects, "项目"),
        (Scope::Tabs, "标签"),
        (Scope::Requests, "接口"),
        (Scope::Quick, "快捷"),
        (Scope::Modules, "模块"),
        (Scope::Folders, "目录"),
        (Scope::Documents, "文档"),
        (Scope::Models, "模型"),
        (Scope::Tests, "测试"),
        (Scope::Settings, "设置"),
        (Scope::Commands, "命令"),
    ];
    let available = card.w - 38.;
    let show_count = available >= 84. + 42. * scopes.len() as f32;
    let stride = ((available - if show_count { 84. } else { 0. }) / scopes.len() as f32).min(60.);
    let slot = |i: usize| {
        r(
            card.x + 15. + stride * i as f32,
            card.y + 67.,
            stride - 4.,
            28.,
        )
    };
    if let Some(i) = scopes.iter().position(|&(scope, _)| scope == s.scope) {
        let chip = ui.slide("palette-filter", slot(i));
        ui.fill(chip, PALE, 9.);
    }
    for (i, (scope, name)) in scopes.into_iter().enumerate() {
        let b = slot(i);
        let on = s.scope == scope;
        let hot = ui.hover(b);
        if !on && hot {
            ui.fill(b, ACCENT.alpha(0.06), 9.);
        }
        ui.center(b, name, 12.5, if on || hot { ACCENT } else { MUTED }, on);
        ui.hit(b, action(Action::Filter(scope)));
    }
    if show_count {
        let label = format!("{} 项", s.results.len());
        let width = ui.width(&label, 12.3).min(77.) + 1.;
        ui.text(
            r(card.right() - width - 20., card.y + 67., width, 28.),
            &label,
            12.3,
            MUTED,
            false,
        );
    }
    ui.line(card.x + 16., card.y + 105., card.w - 32.);
}

fn list(ui: &mut Ui<'_, '_>, area: Rect, state: &mut State, y: &mut f32) {
    let total = state.results.len();
    if total == 0 {
        *y = 0.;
        let mid = area.y + area.h * 0.46;
        let x = area.x + area.w * 0.5;
        ui.fill(r(x - 21., mid - 49., 42., 42.), PALE, 14.);
        ui.icon(r(x - 10., mid - 38., 20., 20.), "search", ACCENT);
        ui.center(
            r(area.x, mid + 1., area.w, 22.),
            "没有匹配的结果",
            14.,
            INK,
            true,
        );
        ui.center(
            r(area.x, mid + 25., area.w, 21.),
            if state.query.is_none() {
                "搜索内容过长，请缩短关键词"
            } else {
                match state.scope {
                    Scope::Commands => "试试新建、cURL 或管理环境",
                    Scope::Settings => "试试外观、代理或快捷键",
                    Scope::Projects => "输入本机项目名称中的一段",
                    Scope::Modules => "输入模块名称，或试试默认模块",
                    Scope::Folders => "试试其他模块名或目录名",
                    Scope::Documents => "试试模块名、文档标题或已保存的接口名称",
                    Scope::Models => "输入模块名或数据模型名称",
                    Scope::Tests => "试试场景、目录、数据集名称或报告日期",
                    Scope::Quick => "试试快捷请求的名称、方法或路径",
                    _ => "试试接口名、GET 或路径中的一段",
                }
            },
            12.8,
            MUTED,
            false,
        );
        return;
    }
    let old = ui.clip;
    ui.clip = old.intersect(area);
    let body = area.w - 8.;
    let height = ROW * total as f32;
    if std::mem::take(&mut state.reveal) {
        let top = state.selected as f32 * ROW;
        *y = (*y).min(top).max(top + ROW - area.h);
    }
    *y = y.clamp(0., (height - area.h).max(0.));
    let start = (*y / ROW).floor() as usize;
    let end = (((*y + area.h) / ROW).ceil() as usize).min(total);
    // Keep Return anchored to a visible item after wheel-only scrolling.
    let first = (*y / ROW).ceil() as usize;
    let last = (((*y + area.h) / ROW).floor() as usize).saturating_sub(1);
    state.selected = state.selected.clamp(first, last);
    let slot = |i: usize| r(area.x + 3., area.y + i as f32 * ROW - *y, body, ROW);
    let pointer_changed = state
        .mouse
        .replace(ui.mouse)
        .is_some_and(|previous| previous != ui.mouse);
    if pointer_changed && ui.hover(area) {
        let i = ((ui.mouse.1 - area.y + *y) / ROW) as usize;
        if i < end && ui.hover(slot(i)) {
            state.selected = i;
        }
    }
    let focus = slot(state.selected).inset(0., 1.);
    ui.gradient(focus, 12., Color::hex(0xece6ff), Color::hex(0xeceaff), 119.);
    ui.border(focus, ACCENT.alpha(0.085), 12.);
    for i in start..end {
        let row = &state.catalog[state.results[i].1];
        let rect = slot(i);
        item(ui, rect, row, i == state.selected);
        ui.hit(rect, action(Action::Pick(i)));
    }
    ui.scrollbar(area, height, *y);
    ui.clip = old;
}

fn item(ui: &mut Ui<'_, '_>, b: Rect, row: &Entry, on: bool) {
    let x = b.x + 79.;
    if let Some(method) = &row.method {
        let tone = method_color(method);
        let badge = r(b.x + 7., b.y + 13., 65., 24.);
        ui.fill(badge, tone.alpha(0.095), 7.);
        ui.center(badge, method, 11.7, tone, true);
    } else {
        let tone = match row.target {
            Target::Folder(..) | Target::Module(_) | Target::Resource(_) => BLUE,
            Target::Test(_) if row.icon == "alert" => RED,
            Target::Test(_) => GREEN,
            Target::Command(_) | Target::Project(_) => ACCENT,
            _ => MUTED,
        };
        let badge = r(b.x + 23., b.y + 9., 32., 32.);
        ui.fill(badge, tone.alpha(0.10), 10.);
        ui.icon(badge.inset(7., 7.), row.icon, tone);
    }
    let tag = r(b.right() - 114., b.y + 12., 66., 26.);
    let room = tag.x - x - 10.;
    let title = folio_cpui::truncate_end(&row.title, room, |s| ui.width(s, 13.5));
    let detail = folio_cpui::truncate_middle(&row.detail, room, |s| ui.width(s, 12.1));
    let hot = ui.hover(b);
    if hot && (title != row.title || detail != row.detail) {
        ui.io.hint = format!("{}   ·   {}", row.title, row.detail);
    }
    ui.text(
        r(x, b.y + 4., room, 22.),
        &title,
        13.5,
        if on { ACCENT } else { INK },
        true,
    );
    ui.text(r(x, b.y + 25., room, 19.), &detail, 12.1, MUTED, false);
    ui.center(tag, row.label, 12., if on { ACCENT } else { MUTED }, false);
    let enter = r(b.right() - 45., b.y + 13., 34., 24.);
    if on {
        keycap(ui, enter, "↵", true);
    } else if hot {
        ui.icon(enter.inset(10., 5.), "right", MUTED);
    }
}

fn footer(ui: &mut Ui<'_, '_>, card: Rect, project: &str) {
    let y = card.bottom() - FOOT;
    ui.line(card.x + 16., y + 6., card.w - 32.);
    let mut x = card.x + 20.;
    for (label, desc, width) in [
        ("↑ ↓", "选择", 38.),
        ("Enter", "打开", 47.),
        ("Esc", "关闭", 37.),
    ] {
        keycap(ui, r(x, y + 15., width, 22.), label, false);
        ui.text(
            r(x + width + 7., y + 15., 34., 22.),
            desc,
            12.,
            MUTED,
            false,
        );
        x += width + 50.;
    }
    let available = (card.right() - x - 44.).min(220.);
    if available > 50. {
        let title = folio_cpui::truncate_end(project, available, |v| ui.width(v, 12.3));
        let width = ui.width(&title, 12.3) + 3.;
        let right = card.right() - width - 19.;
        ui.icon(r(right - 21., y + 18., 15., 15.), "box", MUTED);
        ui.text(r(right, y + 15., width, 22.), &title, 12.3, MUTED, false);
    }
}
