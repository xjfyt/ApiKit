//! The visible loop range is absolute and inclusive. Keep the underlying
//! relative span on its first step, even if that request is disabled.
use super::*;
use apikit_core::StepOptions;

fn range(scene: &Scenario, start: usize) -> String {
    let head = &scene.options[start];
    let end = start.saturating_add(head.loop_steps);
    if end == start + 1 {
        format!("第 {end} 步")
    } else {
        format!("第 {}–{end} 步", start + 1)
    }
}

pub(super) fn caption(ui: &mut Ui, right: f32, mid: f32, scene: &Scenario, i: usize) -> (f32, f32) {
    let op = scene.options.get(i).map_or("", |opt| opt.op.as_str());
    let owner = flow::loop_owner(scene, i);
    if op.is_empty() && owner.is_none() {
        return (right, mid);
    }
    let mut left = right;
    if let Some(start) = owner {
        let head = &scene.options[start];
        let text = format!("{} · {} 轮", range(scene, start), head.loop_count);
        let width = ui.width(&text, 11.6) + 18.;
        let tag = r(left - width, mid - 26., width, 20.);
        ui.fill(tag, ACCENT.alpha(0.08), 7.);
        ui.center(tag, &text, 11.6, ACCENT, true);
        ui.hit(tag, view(Action::EditStep(start)));
        if ui.hover(tag) {
            ui.io.hint = format!("编辑从第 {} 步开始的循环区段", start + 1);
        }
        left = tag.x - 6.;
    }
    if !op.is_empty() {
        let (label, tint, w) = if op == "else" {
            ("ELSE", BLUE, 46.)
        } else {
            ("IF", GREEN, 30.)
        };
        let tag = r(left - w, mid - 26., w, 20.);
        left = tag.x;
        ui.fill(tag, tint.alpha(0.10), 7.);
        ui.center(tag, label, 11.6, tint, true);
        ui.hit(tag, view(Action::EditStep(i)));
        if ui.hover(tag) {
            ui.io.hint = if op == "else" {
                "编辑否则分支"
            } else {
                "编辑执行条件"
            }
            .into();
        }
    }
    (left, mid + 13.)
}

pub(super) fn loop_row(
    ui: &mut Ui,
    row: Rect,
    scene: &Scenario,
    i: usize,
    opt: &StepOptions,
    invalid: Option<&flow::Invalid>,
) {
    let x = row.x;
    let y = row.y;
    let on = flow::looping(opt);
    let owner = flow::loop_owner(scene, i).filter(|&k| k != i);
    let toggle = r(x, y, 104., row.h);
    ui.text(r(x, y, 60., row.h), "循环区段", 12.8, MUTED, false);
    // A covered step inherits the enclosing loop. A switch in the off
    // position would suggest that this step is excluded from the loop.
    if !on && let Some(k) = owner {
        let text = format!(
            "{} · 共 {} 轮",
            range(scene, k),
            scene.options[k].loop_count
        );
        let tag = r(x + 72., y + 3., ui.width(&text, 12.5) + 22., 26.);
        ui.fill(tag, ACCENT.alpha(0.09), 8.);
        ui.center(tag, &text, 12.5, ACCENT, true);
        let edit = r(row.right() - 86., y, 86., row.h);
        if ui.hover(edit) {
            ui.fill(edit, PALE, 8.);
        }
        ui.center(edit, "编辑循环", 12.7, ACCENT, true);
        ui.hit(edit, view(Action::EditStep(k)));
        return;
    }
    if !on && opt.op == "else" {
        ui.text(
            r(x + 72., y, row.w - 72., row.h),
            "请从上一条 IF 或更早的步骤开始循环",
            12.5,
            MUTED,
            false,
        );
        return;
    }
    let track = r(x + 72., y + 6., 32., 20.);
    ui.fill(track, if on { ACCENT } else { SOFT.alpha(0.35) }, 10.);
    let knob = ui.slide("step-loop", r(if on { 14. } else { 2. }, 2., 16., 16.));
    ui.fill(
        r(track.x + knob.x, track.y + knob.y, 16., 16.),
        Color::hex(0xfefeff),
        8.,
    );
    ui.hit(toggle, view(Action::ToggleLoop(i)));
    if ui.hover(toggle) {
        ui.io.hint = if on {
            "关闭循环，保留每一步的执行规则"
        } else {
            "从当前步骤开始，按顺序循环执行一段步骤"
        }
        .into();
    }
    let start = toggle.right() + 16.;
    if !on {
        let hint = r(start, y, row.right() - start, row.h);
        ui.text(
            hint,
            "从当前步骤开始，按顺序循环执行一段步骤",
            12.5,
            MUTED,
            false,
        );
        return;
    }
    let last = invalid.and_then(|v| v.loop_end.as_ref().map(|(s, _)| s.as_str()));
    let count = invalid.and_then(|v| v.loop_count.as_deref());
    let prefix = format!("从第 {} 步到第", i + 1);
    let width = ui.width(&prefix, 12.5);
    let end = r(start + width + 9., y, 72., row.h);
    let repetitions = r(end.right() + 55., y, 62., row.h);
    ui.text(r(start, y, width + 5., row.h), &prefix, 12.5, INK, false);
    rules::input(
        ui,
        end,
        Field::Step(i, StepField::LoopEnd),
        last.unwrap_or(&i.saturating_add(opt.loop_steps).to_string()),
        "终点",
        last.is_some(),
    );
    ui.text(
        r(end.right() + 8., y, 53., row.h),
        "步，共",
        12.5,
        INK,
        false,
    );
    rules::input(
        ui,
        repetitions,
        Field::Step(i, StepField::LoopCount),
        count.unwrap_or(&opt.loop_count.to_string()),
        "2–100",
        count.is_some(),
    );
    ui.text(
        r(repetitions.right() + 8., y, 19., row.h),
        "轮",
        12.5,
        INK,
        false,
    );
    if ui.hover(end) {
        ui.io.hint = format!(
            "包含终点步骤，可填 {} 至 {}。IF 与 ELSE 需在同一区段内",
            i + 1,
            scene.steps.len()
        );
    } else if ui.hover(repetitions) {
        ui.io.hint = "包括第一轮，共 2 至 100 轮".into();
    }
}
