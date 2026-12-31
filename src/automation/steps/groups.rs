//! A disjunction of groups. Within a group all comparisons must hold.
use super::*;
use apikit_core::{StepCondition, StepOptions};

const HEADER: f32 = 42.;
const CLAUSE: f32 = 40.;
const FOOTER: f32 = 34.;

fn group_height(group: &[StepCondition]) -> f32 {
    HEADER + CLAUSE * group.len() as f32
}

pub(super) fn height(opt: &StepOptions) -> f32 {
    if opt.op == "groups" {
        FOOTER + opt.groups.iter().map(|v| group_height(v)).sum::<f32>()
    } else {
        0.
    }
}

// Distance to the new row from the bottom of the step card's title.
pub(super) fn bottom(opt: &StepOptions, g: usize, k: usize) -> Option<f32> {
    opt.groups.get(g)?.get(k)?;
    let prior: f32 = opt.groups[..g].iter().map(|v| group_height(v)).sum();
    Some(44. + prior + HEADER + CLAUSE * (k + 1) as f32)
}

pub(super) fn mode(ui: &mut Ui, b: Rect, label: &str, i: usize, edit: GroupAction) {
    let hot = ui.hover(b);
    ui.fill(b, ACCENT.alpha(if hot { 0.14 } else { 0.075 }), 9.);
    ui.icon(r(b.x + 8., b.y + 8., 16., 16.), "layers", ACCENT);
    ui.text(r(b.x + 30., b.y, b.w - 32., b.h), label, 12.8, ACCENT, true);
    if hot {
        ui.io.hint = if edit == GroupAction::Start {
            "将当前条件放入一组，添加「且」或「或」条件"
        } else {
            "保留比较内容，切回单条件"
        }
        .into();
    }
    ui.hit(b, view(Action::Group(i, edit)));
}

fn add(ui: &mut Ui, b: Rect, label: &str, i: usize, edit: GroupAction, enabled: bool) {
    let c = if enabled { ACCENT } else { SOFT };
    if ui.hover(b) {
        if enabled {
            ui.fill(b, PALE, 8.);
        } else {
            ui.io.hint = "每步最多 8 组，每组最多 8 条条件".into();
        }
    }
    ui.icon(r(b.x + 7., b.y + 6., 15., 15.), "plus", c);
    ui.text(r(b.x + 26., b.y, b.w - 26., b.h), label, 12.3, c, true);
    if enabled {
        ui.hit(b, view(Action::Group(i, edit)));
    }
}

fn operator(ui: &mut Ui, b: Rect, (i, g, k): (usize, usize, usize), current: &str) {
    ui.fill(b, if ui.hover(b) { PALE } else { WHITE }, 8.);
    ui.border(b, LINE, 8.);
    let mut label = "选择";
    let mut items = Vec::new();
    for (key, text) in flow::OPERATORS.into_iter().skip(1) {
        let mark = if current == key {
            label = text;
            "✓  "
        } else {
            ""
        };
        items.push((
            format!("{mark}{text}"),
            view(Action::Group(i, GroupAction::Operator(g, k, key))),
        ));
    }
    ui.text(b.inset(11., 0.), label, 12.8, INK, true);
    ui.icon(r(b.right() - 22., b.y + 8., 15., 15.), "down", MUTED);
    ui.hit(b, A::Select(items));
}

fn clause(
    ui: &mut Ui,
    b: Rect,
    (i, g, k): (usize, usize, usize),
    item: &StepCondition,
    remove: &str,
) {
    let comparing = flow::compare(&item.op);
    let field = |kind| Field::Step(i, kind);
    ui.center(
        r(b.x, b.y, 50., b.h),
        if k == 0 { "如果" } else { "并且" },
        12.5,
        if k == 0 { MUTED } else { ACCENT },
        true,
    );
    let x = b.x + 52.;
    let end = b.right() - 40.;
    let room = end - x - 132.;
    // Keep the operator column fixed while switching between comparison and presence tests.
    let key = r(x, b.y, room * 0.5, b.h);
    let name = &item.variable;
    let invalid = name.trim().is_empty()
        || name.trim().len() > 256
        || name.contains(['{', '}'])
        || name.contains(char::is_control);
    rules::input(
        ui,
        key,
        field(StepField::ClauseVariable(g, k)),
        name,
        "变量名",
        invalid,
    );
    let menu = r(key.right() + 2., key.y + 2., 28., 28.);
    ui.tool(
        menu,
        "braces",
        view(Action::ChooseClause(i, g, k)),
        "选择变量名",
    );
    let op = r(menu.right() + 5., b.y, 88., b.h);
    operator(ui, op, (i, g, k), &item.op);
    let value = r(op.right() + 9., b.y, end - op.right() - 9., b.h);
    if comparing {
        rules::input(
            ui,
            value,
            field(StepField::ClauseExpected(g, k)),
            &item.expected,
            "比较值，可留空",
            item.expected.contains(apikit_core::store::PRIVATE),
        );
        if ui.hover(value) {
            ui.io.hint = "按原文比较，不替换变量。变量不存在时此条件不成立".into();
        }
    } else {
        ui.text(value.inset(7., 0.), "空字符串也算存在", 12.2, MUTED, false);
    }
    ui.tool(
        r(b.right() - 33., b.y + 2., 28., 28.),
        "close",
        view(Action::Group(i, GroupAction::Remove(g, k))),
        remove,
    );
}

pub(super) fn draw(ui: &mut Ui, b: Rect, i: usize, opt: &StepOptions) {
    let label = "满足任意一组即可执行";
    ui.text(
        r(b.x + 72., b.y, b.w - 170., b.h),
        label,
        12.6,
        MUTED,
        false,
    );
    if opt.groups.len() == 1 && opt.groups[0].len() == 1 {
        mode(
            ui,
            r(b.right() - 87., b.y, 87., b.h),
            "单条件",
            i,
            GroupAction::Flatten,
        );
    }
    let mut y = b.y + 40.;
    for (g, group) in opt.groups.iter().enumerate() {
        let frame = r(b.x, y, b.w, group_height(group) - 8.);
        y += group_height(group);
        if frame.bottom() < ui.clip.y || frame.y > ui.clip.bottom() {
            continue;
        }
        ui.fill(frame, WHITE.alpha(0.64), 10.);
        ui.border(frame, ACCENT.alpha(0.20), 10.);
        let tag = r(
            frame.x + 9.,
            frame.y + 6.,
            if g == 0 { 59. } else { 83. },
            23.,
        );
        ui.fill(tag, ACCENT.alpha(0.09), 7.);
        let prefix = if g == 0 { "" } else { "或 · " };
        ui.center(tag, &format!("{prefix}第 {} 组", g + 1), 12.2, ACCENT, true);
        ui.text(
            r(tag.right() + 10., tag.y, 180., tag.h),
            if group.len() > 1 {
                "同时满足以下条件"
            } else {
                "满足以下条件"
            },
            12.,
            MUTED,
            false,
        );
        let extra = r(frame.right() - 108., frame.y + 4., 100., 27.);
        add(
            ui,
            extra,
            "添加条件",
            i,
            GroupAction::AddClause(g),
            group.len() < 8,
        );
        let remove = if group.len() > 1 {
            "删除这条条件"
        } else if opt.groups.len() > 1 {
            "删除这组条件"
        } else {
            "删除最后一条条件，改为始终执行"
        };
        for (k, item) in group.iter().enumerate() {
            let row = r(b.x, frame.y + 35. + CLAUSE * k as f32, b.w, 32.);
            if row.bottom() > ui.clip.y && row.y < ui.clip.bottom() {
                clause(ui, row, (i, g, k), item, remove);
            }
        }
    }
    add(
        ui,
        r(b.x, y - 2., 113., 27.),
        "添加条件组",
        i,
        GroupAction::AddGroup,
        opt.groups.len() < 8,
    );
}
