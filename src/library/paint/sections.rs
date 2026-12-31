use super::*;
use crate::resources::Action as Resource;
use apikit_core::ProjectDoc;

pub(super) fn header(u: &mut Ui, w: &Work, b: Rect, section: Section, drop: bool) {
    let state = &w.library;
    let tree = &state.tree;
    let count = tree.count(section);
    let (icon, create, tip) = match section {
        Section::Interfaces => ("api", Action::NewRequest(String::new()), "新建 HTTP 接口"),
        Section::Models => ("box", Action::Add(Create::Model), "新建数据模型"),
        Section::Documents => ("file", Action::Add(Create::Markdown), "新建 Markdown 文档"),
        Section::Quick => ("bolt", Action::Quick, "新建快捷请求"),
    };
    let open = tree.open(section.key());
    let hot = u.hover(b) && !state.dragging();
    if hot || drop {
        let heat = u.io.motion.heat(b, hot);
        u.fill(b, if drop { PALE } else { WHITE.alpha(0.76 * heat) }, 9.);
    }
    if drop {
        u.border(b, ACCENT.alpha(0.4), 9.);
    }
    let color = if hot || drop { ACCENT } else { MUTED };
    u.icon(r(b.x + 5., b.y + 8., 17., 17.), icon, color);
    let width = u.width(section.name(), 13.6);
    u.text(
        r(b.x + 29., b.y, width + 3., b.h),
        section.name(),
        13.6,
        if drop { ACCENT } else { INK },
        true,
    );
    u.icon(
        r(b.x + 34. + width, b.y + 10., 13., 13.),
        if open { "down" } else { "right" },
        color,
    );
    u.hit(b, fold(tree, section.key()));
    let can_add = (hot || count == 0) && !state.dragging();
    if can_add {
        u.tool(
            r(b.right() - 30., b.y + 3., 26., 26.),
            "plus",
            act(create),
            tip,
        );
    }
    if count > 0 && (!can_add || b.w > 185.) {
        let edge = if can_add { b.right() - 29. } else { b.right() };
        let text = count.to_string();
        let width = (u.width(&text, 11.5) + 14.).max(24.);
        let badge = r(edge - width - 6., b.y + 6., width, 21.);
        u.fill(badge, MUTED.alpha(0.062), 8.);
        u.center(badge, &text, 11.5, MUTED, false);
    }
}

pub(super) fn model(u: &mut Ui, b: Rect, key: &str) {
    resource(u, b, "braces", key, Resource::EditModel(key.to_owned()));
}

pub(super) fn document(u: &mut Ui, b: Rect, d: &ProjectDoc) {
    resource(u, b, "file", &d.name, Resource::EditDoc(d.id.clone()));
}

fn resource(u: &mut Ui, b: Rect, icon: &str, title: &str, a: Resource) {
    let hot = u.hover(b);
    if hot {
        let heat = u.io.motion.heat(b, hot);
        u.fill(b, WHITE.alpha(0.8 * heat), 9.);
        u.io.hint = title.into();
    }
    let color = if hot { ACCENT } else { MUTED };
    u.icon(r(b.x + 26., b.y + 8., 16., 16.), icon, color);
    let avail = (b.w - if hot { 82. } else { 58. }).max(1.);
    let text = folio_cpui::truncate_end(
        &title[..title.floor_char_boundary(title.len().min(1024))],
        avail,
        |s| u.width(s, 13.3),
    );
    u.text(
        r(b.x + 49., b.y, avail, b.h),
        &text,
        13.3,
        if hot { ACCENT } else { INK },
        false,
    );
    let model = matches!(a, Resource::EditModel(_));
    u.hit(b, A::Resource(a));
    if hot && model {
        u.tool(
            r(b.right() - 30., b.y + 3., 26., 26.),
            "eye",
            A::Model(title.to_owned()),
            "预览与复制 JSON",
        );
    } else if hot {
        u.icon(r(b.right() - 25., b.y + 9., 14., 14.), "edit", color);
    }
}
