//! Inline execution rules. Values are scoped to this step, never the request.
use super::*;
use apikit_core::StepOptions;

pub(super) const BASE: f32 = 126.;

pub(super) fn height(opt: Option<&StepOptions>) -> f32 {
    BASE + opt.map_or(0., groups::height)
}

pub(super) fn input(ui: &mut Ui, b: Rect, field: Field, value: &str, hint: &str, invalid: bool) {
    ui.fill(b, WHITE.alpha(0.9), 8.);
    ui.border(b, if invalid { RED.alpha(0.75) } else { LINE }, 8.);
    ui.input(b, F::Auto(field), value, hint, false, false);
}

fn condition(ui: &mut Ui, b: Rect, i: usize, opt: &StepOptions) {
    ui.text(r(b.x, b.y, 60., b.h), "执行条件", 12.8, MUTED, false);
    if opt.op == "groups" {
        groups::draw(ui, b, i, opt);
        return;
    }
    let more = r(b.right() - 87., b.y, 87., b.h);
    groups::mode(ui, more, "条件组", i, GroupAction::Start);
    let b = r(b.x, b.y, b.w - 96., b.h);
    let menu = r(b.x + 72., b.y, 110., b.h);
    ui.fill(menu, if ui.hover(menu) { PALE } else { WHITE }, 8.);
    ui.border(menu, LINE, 8.);
    let mut label = "未识别条件";
    let mut choices = Vec::new();
    for (op, name) in flow::OPERATORS {
        let mark = if opt.op == op {
            label = name;
            "✓  "
        } else {
            ""
        };
        choices.push((format!("{mark}{name}"), view(Action::StepCondition(i, op))));
    }
    ui.text(menu.inset(11., 0.), label, 13., INK, true);
    ui.icon(r(menu.right() - 25., b.y + 8., 16., 16.), "down", MUTED);
    ui.hit(menu, A::Select(choices));

    let x = menu.right() + 10.;
    let width = b.right() - x;
    if opt.op.is_empty() {
        ui.text(
            r(x + 3., b.y, width - 3., b.h),
            "每行数据都会执行此步骤",
            12.5,
            MUTED,
            false,
        );
        return;
    }
    let compare = flow::compare(&opt.op);
    let variable = r(
        x,
        b.y,
        if compare { (width - 10.) * 0.5 } else { width },
        b.h,
    );
    let keys = r(variable.right() - 29., variable.y + 2., 28., 28.);
    input(
        ui,
        r(variable.x, variable.y, variable.w - 31., variable.h),
        Field::Step(i, StepField::Variable),
        &opt.variable,
        "变量名，如 sku",
        runner::validate_step(opt).is_err(),
    );
    if ui.hover(variable) {
        ui.io.hint = "使用当前行、环境或前序提取的变量名，无需双花括号".into();
    }
    ui.tool(
        keys,
        "braces",
        view(Action::ChooseVariable(i)),
        "从前序提取、测试数据或环境中选择变量",
    );
    if compare {
        let target = r(variable.right() + 10., b.y, variable.w, b.h);
        input(
            ui,
            target,
            Field::Step(i, StepField::Expected),
            &opt.expected,
            "比较值，可留空",
            false,
        );
        if ui.hover(target) {
            ui.io.hint = "按原文比较，不替换变量。变量不存在时跳过此步骤".into();
        }
    }
}

pub(super) fn panel(
    ui: &mut Ui,
    b: Rect,
    i: usize,
    opt: &StepOptions,
    invalid: Option<&flow::Invalid>,
    error: Option<&str>,
) {
    let x = b.x + 16.;
    let y = b.y + 12.;
    let w = b.w - 32.;
    ui.line(x, b.y, w);
    condition(ui, r(x, y, w, 32.), i, opt);
    let second = y + 42. + groups::height(opt);
    let repeat = invalid.and_then(|v| v.repeat.as_deref());
    let delay = invalid.and_then(|v| v.delay.as_deref());
    ui.text(r(x, second, 60., 32.), "执行次数", 12.8, MUTED, false);
    let count = r(x + 72., second, 74., 32.);
    input(
        ui,
        count,
        Field::Step(i, StepField::Repeat),
        repeat.unwrap_or(&opt.repeat.max(1).to_string()),
        "1–100",
        repeat.is_some(),
    );
    ui.text(
        r(count.right() + 8., second, 20., 32.),
        "次",
        12.5,
        MUTED,
        false,
    );
    ui.text(
        r(x + 205., second, 60., 32.),
        "每次等待",
        12.8,
        MUTED,
        false,
    );
    let wait = r(x + 277., second, 96., 32.);
    input(
        ui,
        wait,
        Field::Step(i, StepField::Delay),
        delay.unwrap_or(&opt.delay_ms.to_string()),
        "0–60000",
        delay.is_some(),
    );
    ui.text(
        r(wait.right() + 8., second, 35., 32.),
        "ms",
        12.5,
        MUTED,
        false,
    );
    let reset = r(b.right() - 103., second, 88., 32.);
    if ui.hover(reset) {
        ui.fill(reset, PALE, 8.);
        ui.io.hint = "清除执行条件和等待时间，恢复为执行一次".into();
    }
    ui.center(reset, "恢复默认", 12.7, ACCENT, true);
    let reset_action = view(Action::ResetStep(i));
    if opt.op == "groups" {
        ui.hit(
            reset,
            A::Select(vec![("移除全部条件并恢复默认".into(), reset_action)]),
        );
    } else {
        ui.hit(reset, reset_action);
    }
    let (note, color) = if let Some(msg) = error {
        (msg, RED)
    } else if opt.disabled {
        ("此步骤已停用。勾选步骤后，以上规则生效。", MUTED)
    } else if !opt.op.is_empty() {
        (
            "每行只判断一次条件，满足时按次数执行，每次请求前先等待。",
            MUTED,
        )
    } else {
        ("执行 1 至 100 次，每次请求前最多等待 60,000 毫秒。", MUTED)
    };
    ui.text(r(x, second + 36., w, 22.), note, 12., color, false);
}

pub(super) fn disclosure(
    ui: &mut Ui,
    right: f32,
    mid: f32,
    i: usize,
    opt: &StepOptions,
    opened: bool,
    error: Option<&str>,
) -> Rect {
    let mut parts = Vec::new();
    if opt.op == "groups" {
        parts.push(format!("{} 组", opt.groups.len()));
    } else if !opt.op.is_empty() {
        parts.push("条件".to_owned());
    }
    if opt.repeat > 1 {
        parts.push(format!("{} 次", opt.repeat));
    }
    if opt.delay_ms > 0 {
        parts.push(format!("{} ms", opt.delay_ms));
    }
    let text = if error.is_some() {
        "检查规则".to_owned()
    } else if opened {
        "收起规则".to_owned()
    } else if opt.disabled {
        "已停用".to_owned()
    } else if parts.is_empty() {
        "执行规则".to_owned()
    } else {
        parts.join(" · ")
    };
    let width = (ui.width(&text, 12.3) + 60.).clamp(113., 210.);
    let b = r(right - width, mid - 15., width, 30.);
    let active = ui.hover(b) || opened || !parts.is_empty() && !opt.disabled;
    let c = if error.is_some() {
        RED
    } else if active {
        ACCENT
    } else {
        MUTED
    };
    ui.fill(b, c.alpha(if active { 0.10 } else { 0.05 }), 9.);
    ui.icon(
        r(b.x + 9., b.y + 7., 16., 16.),
        if error.is_some() { "alert" } else { "sliders" },
        c,
    );
    ui.center(r(b.x + 26., b.y, b.w - 48., b.h), &text, 12.3, c, true);
    ui.icon(
        r(b.right() - 21., b.y + 8., 14., 14.),
        if opened { "up" } else { "down" },
        c,
    );
    if ui.hover(b) {
        ui.io.hint = error
            .unwrap_or("设置执行条件、执行次数和每次请求前的等待时间")
            .into();
    }
    ui.hit(b, view(Action::EditStep(i)));
    b
}
