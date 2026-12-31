//! The picker lives below the add button, without masking the entire editor.
use super::*;

fn module_name(w: &Work) -> &str {
    w.p()
        .modules
        .iter()
        .find(|m| m.id == w.library.module_id)
        .map_or("默认模块", |m| m.name.as_str())
}
fn search(u: &mut Ui, b: Rect, w: &Work) {
    let field = r(b.x, b.y, b.w - 72., 32.);
    let clear = !w.filter.is_empty();
    u.fill(field, WHITE.alpha(0.68), 10.);
    u.border(field, MUTED.alpha(0.12), 10.);
    u.icon(r(field.x + 8., field.y + 8., 16., 16.), "search", SOFT);
    u.hit(field, A::Focus(F::Filter));
    u.input(
        r(
            field.x + 22.,
            field.y,
            field.w - if clear { 46. } else { 24. },
            field.h,
        ),
        F::Filter,
        &w.filter,
        if field.w < 103. {
            "搜索"
        } else if field.w < 150. {
            "搜索资源"
        } else {
            "名称、路径或方法"
        },
        false,
        false,
    );
    if clear {
        u.tool(
            r(field.right() - 25., field.y + 4., 24., 24.),
            "close",
            A::ClearFilter,
            "清空搜索",
        );
    }
    let filter = r(field.right() + 5., field.y, 30., 32.);
    if w.library.scope == Scope::All {
        u.fill(filter, WHITE.alpha(0.68), 10.);
        u.border(filter, MUTED.alpha(0.12), 10.);
    } else {
        u.fill(filter, PALE, 10.);
        u.border(filter, ACCENT.alpha(0.3), 10.);
    }
    u.tool(
        filter,
        "filter",
        act(Action::Filters),
        "按资源类型或请求方法筛选",
    );
    let add = r(b.right() - 32., b.y, 32., 32.);
    u.button(add, "", "plus", true, act(Action::Create));
    if u.hover(add) {
        u.io.hint = "新建或导入".into();
    }
}

pub fn sidebar(u: &mut Ui, b: Rect, w: &mut Work) {
    if b.w < 125. || b.h < 175. {
        w.tree_area = Rect::default();
        return;
    }
    catalog::follow_tab(w);
    u.glass(b, 20.);
    u.text(
        r(b.x + 15., b.y + 7., b.w - 81., 36.),
        "接口管理",
        16.2,
        INK,
        true,
    );
    paint::toggle_button(u, w, r(b.right() - 70., b.y + 11., 28., 28.));
    u.tool(
        r(b.right() - 39., b.y + 11., 28., 28.),
        "panel",
        A::Panel,
        "收起侧栏",
    );
    let input = r(b.x + 10., b.y + 48., b.w - 20., 32.);
    search(u, input, w);
    let picker = r(b.x + 9., input.bottom() + 8., b.w - 18., 32.);
    let hot = u.hover(picker);
    if hot {
        let heat = u.io.motion.heat(picker, hot);
        u.fill(picker, WHITE.alpha(0.77 * heat), 9.);
        u.io.hint = "切换或管理模块".into();
    }
    u.icon(
        r(picker.x + 6., picker.y + 8., 16., 16.),
        "layers",
        if hot { ACCENT } else { MUTED },
    );
    let space = picker.w - 48.;
    let title = module_name(w);
    let text = folio_cpui::truncate_end(
        &title[..title.floor_char_boundary(title.len().min(1024))],
        space,
        |s| u.width(s, 13.),
    );
    u.text(
        r(picker.x + 28., picker.y, space, picker.h),
        &text,
        13.,
        if hot { ACCENT } else { MUTED },
        true,
    );
    let advance = u.width(&text, 13.);
    u.icon(
        r(picker.x + 32. + advance, picker.y + 9., 14., 14.),
        "down",
        MUTED,
    );
    u.hit(picker, act(Action::Modules));
    let mut start = picker.bottom() + 3.;
    if w.library.scope != Scope::All {
        let scope = w.library.scope.name();
        let width = (u.width(scope, 12.) + 40.).min(b.w - 22.);
        let pill = r(b.x + 12., start, width, 24.);
        u.fill(pill, PALE, 10.);
        u.text(
            r(pill.x + 9., pill.y, pill.w - 27., pill.h),
            scope,
            12.,
            ACCENT,
            true,
        );
        u.icon(
            r(pill.right() - 20., pill.y + 6., 12., 12.),
            "close",
            ACCENT,
        );
        if u.hover(pill) {
            u.io.hint = "取消筛选".into();
        }
        u.hit(pill, act(Action::Filter(Scope::All)));
        start += 30.;
    }
    let area = r(b.x + 6., start, b.w - 12., b.bottom() - start - 9.);
    w.tree_area = area;
    draw(u, w, area);
}

fn item(u: &mut Ui, b: Rect, title: &str, icon: &str, accent: u32, a: A) {
    let hot = u.hover(b);
    let heat = u.io.motion.heat(b, hot);
    let down =
        u.io.motion
            .depression(b, hot && u.io.pressed.as_ref() == Some(&a));
    let lift = 1.25 * heat - 2.0 * down;
    if hot {
        u.fill(b.inset(1.5 * down, 1.5 * down), PALE.alpha(heat), 10.);
    }
    let c = Color::hex(accent);
    let side = 23. + lift;
    let badge = r(
        b.x + 20.5 - side * 0.5,
        b.y + (b.h - side) * 0.5 - lift * 0.5,
        side,
        side,
    );
    u.f.shadow(badge, 7., 3. + heat, 1. + heat, c.alpha(0.22), None);
    u.gradient(badge, 7., c.mix(WHITE, 0.78), c, 158.);
    u.border(badge, WHITE.alpha(0.33), 7.);
    u.icon(badge.inset(3.2, 3.2), icon, WHITE);
    u.text(
        r(b.x + 41., b.y, b.w - 45., b.h),
        title,
        13.8,
        if hot { ACCENT } else { INK },
        hot,
    );
    u.hit(b, a);
}

pub fn create_menu(u: &mut Ui, w: &mut Work) {
    let bounds = u.f.bounds();
    let anchor = if w.library.menu_anchor.w > 0. {
        w.library.menu_anchor
    } else {
        u.io.hits.rect_of(&act(Action::Create)).unwrap_or_default()
    };
    let width = 392.;
    let height = 388.;
    let x = anchor.x.clamp(8., (bounds.w - width - 8.).max(8.));
    let y = (anchor.bottom() + 6.).min(bounds.h - height - 8.).max(8.);
    let progress = u.io.motion.show(crate::motion::Part::Sheet);
    let b = r(x, y - 6. * (1. - progress), width, height);
    u.io.fields.clear();
    u.io.hint.clear();
    u.clip = bounds;
    u.hit(bounds, A::Dismiss);
    u.f.shadow(
        b,
        18.,
        26.,
        7.,
        Color::hex(0x141838).alpha(0.18),
        Some(u.f.covered(b, 18.)),
    );
    u.gradient(b, 18., Color::hex(0xfbfaff), Color::hex(0xf3f6ff), 149.);
    u.border(b, WHITE, 18.);
    u.border(b.inset(-0.5, -0.5), MUTED.alpha(0.12), 18.);
    u.hit(b, A::Idle);
    u.clip = b;
    u.text(r(b.x + 18., b.y + 6., 45., 31.), "新建", 13., MUTED, true);
    u.text(
        r(b.x + 62., b.y + 6., width - 112., 31.),
        module_name(w),
        12.,
        SOFT,
        false,
    );
    u.tool(
        r(b.right() - 38., b.y + 6., 26., 26.),
        "close",
        A::Dismiss,
        "关闭",
    );
    let half = (width - 24.) * 0.5;
    // The top three rows create requests, the next two create persistent project
    // resources. Keep both groups aligned when the panel follows the anchor.
    let projects = r(b.x + 7., b.y + 178., width - 14., 91.);
    u.fill(projects, WHITE.alpha(0.56), 13.);
    u.border(projects, LINE.alpha(0.38), 13.);
    for (i, (title, icon, color, action)) in [
        (
            "HTTP 接口",
            "api",
            0x287bec,
            act(Action::NewRequest(String::new())),
        ),
        ("快捷请求", "bolt", 0x06a973, act(Action::Quick)),
        ("WebSocket", "websocket", 0xe46020, A::OpenRealtime(false)),
        ("Socket.IO", "socketio", 0xc88a0d, A::OpenRealtime(true)),
        ("GraphQL", "graphql", 0xd33987, A::OpenProtocol(false)),
        ("MCP (HTTP)", "mcp", 0x445573, A::OpenProtocol(true)),
        ("数据模型", "box", 0x7c58da, act(Action::Add(Create::Model))),
        (
            "Markdown 文档",
            "file",
            0x417cba,
            act(Action::Add(Create::Markdown)),
        ),
        (
            "接口目录",
            "folder",
            0xd68a24,
            act(Action::Add(Create::Folder)),
        ),
        ("模块", "layers", 0x5762cf, act(Action::Add(Create::Module))),
    ]
    .into_iter()
    .enumerate()
    {
        let cell = r(
            b.x + 10. + (i % 2) as f32 * (half + 4.),
            b.y + 43. + (i / 2) as f32 * 42. + if i >= 6 { 14. } else { 0. },
            half,
            39.,
        );
        item(u, cell, title, icon, color, action);
    }
    u.text(
        r(b.x + 18., b.y + 273., width - 36., 28.),
        "导入",
        12.,
        MUTED,
        true,
    );
    u.line(b.x + 55., b.y + 287., width - 72.);
    for (i, (title, icon, what, key)) in [
        ("导入项目…", "download", Create::Import, "O"),
        ("导入 cURL", "terminal", Create::Curl, "I"),
    ]
    .into_iter()
    .enumerate()
    {
        let row = r(b.x + 10., b.y + 300. + i as f32 * 39., width - 20., 38.);
        let hot = u.hover(row);
        if hot {
            let heat = u.io.motion.heat(row, hot);
            u.fill(row, PALE.alpha(heat), 10.);
        }
        u.icon(
            r(row.x + 11., row.y + 11., 18., 18.),
            icon,
            if hot { ACCENT } else { MUTED },
        );
        u.text(
            r(row.x + 41., row.y, row.w - 124., row.h),
            title,
            13.5,
            if hot { ACCENT } else { INK },
            hot,
        );
        let shortcut = if cfg!(target_os = "macos") {
            format!("⌘ {key}")
        } else {
            format!("Ctrl {key}")
        };
        let key_width = u.width(&shortcut, 12.4);
        u.text(
            r(row.right() - key_width - 12., row.y, key_width + 4., row.h),
            &shortcut,
            12.4,
            MUTED,
            false,
        );
        u.hit(row, act(Action::Add(what)));
    }
}
