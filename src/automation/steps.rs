//! Scenario steps reference requests by stable ID. Moving or renaming a request
//! never changes the order or meaning of an existing scenario.
use super::*;
use apikit_core::Request;

const ROW: f32 = 78.;

fn selector(p: &Project) -> A {
    let choices = p
        .requests
        .iter()
        .enumerate()
        .map(|(i, req)| {
            let name = if req.name.is_empty() {
                "未命名接口"
            } else {
                &req.name
            };
            let label = if req.folder.is_empty() {
                format!("{}   {name}", req.method)
            } else {
                format!("{}   {} / {name}", req.method, req.folder)
            };
            (label, view(Action::Append(i)))
        })
        .collect();
    A::Select(choices)
}

fn draw_step(
    ui: &mut Ui<'_, '_>,
    b: Rect,
    index: usize,
    n: usize,
    request: Option<(usize, &Request)>,
) {
    let x = b.x + 17.;
    let mid = b.y + b.h * 0.5;
    if index > 0 {
        ui.fill(
            r(x - 0.7, b.y, 1.4, mid - b.y - 12.),
            ACCENT.alpha(0.18),
            0.,
        )
    }
    if index + 1 < n {
        ui.fill(
            r(x - 0.7, mid + 12., 1.4, b.bottom() - mid - 12.),
            ACCENT.alpha(0.18),
            0.,
        )
    }
    let no = r(x - 13., mid - 13., 26., 26.);
    ui.fill(no, PALE, 13.);
    ui.center(
        no,
        &(index + 1).to_string(),
        if index < 999 { 12. } else { 9. },
        ACCENT,
        true,
    );
    let card = r(b.x + 46., b.y + 5., b.w - 48., b.h - 10.);
    let hover = ui.hover(card);
    ui.gradient(
        card,
        13.,
        WHITE,
        if hover {
            PALE.alpha(0.53)
        } else {
            BACK.alpha(0.63)
        },
        164.,
    );
    ui.border(card, if hover { ACCENT.alpha(0.42) } else { LINE }, 13.);
    let control = card.right() - 99.;
    if let Some((req_idx, req)) = request {
        let color = method_color(&req.method);
        let badge = r(card.x + 13., mid - 12., 65., 24.);
        ui.fill(badge, color.alpha(0.09), 8.);
        ui.center(badge, &req.method, 11.7, color, true);
        let text_x = card.x + 92.;
        let detail = b.w > 610.;
        let w = control - text_x - if detail { 137. } else { 32. };
        let title = if req.name.trim().is_empty() {
            "未命名接口"
        } else {
            &req.name
        };
        ui.text(r(text_x, mid - 23., w, 23.), title, 14., INK, true);
        let url = req.url.split(['?', '#']).next().unwrap_or("");
        let safe = if url.contains('@') {
            "含私密参数的地址"
        } else {
            url
        };
        ui.mono(r(text_x, mid + 1., w, 20.), safe, 11.8, MUTED, false);
        let action = A::Open(req_idx);
        let open = r(card.x, card.y, control - card.x - 6., card.h);
        ui.hit(open, action.clone());
        if ui.hover(open) {
            ui.io.hint = "打开引用的接口，编辑请求和后置操作".into()
        }
        if detail {
            let extracts = req
                .rules
                .iter()
                .filter(|rule| rule.op == "capture" || !rule.capture.is_empty())
                .count();
            let asserts = req.rules.iter().filter(|rule| rule.op != "capture").count();
            ui.center(
                r(control - 136., mid - 11., 102., 22.),
                &format!("{asserts} 断言   {extracts} 提取"),
                12.,
                MUTED,
                false,
            );
        }
        ui.tool(
            r(control - 32., mid - 14., 28., 28.),
            "edit",
            action,
            "编辑原接口",
        );
    } else {
        ui.text(
            r(card.x + 12., mid - 12., control - card.x - 17., 24.),
            "接口已移除，请重新添加步骤",
            13.,
            RED,
            true,
        );
    }
    if index > 0 {
        ui.tool(
            r(control, mid - 14., 28., 28.),
            "up",
            view(Action::Up(index)),
            "上移步骤",
        );
    }
    if index + 1 < n {
        ui.tool(
            r(control + 30., mid - 14., 28., 28.),
            "down",
            view(Action::Down(index)),
            "下移步骤",
        );
    }
    ui.tool(
        r(control + 60., mid - 14., 28., 28.),
        "trash",
        view(Action::Remove(index)),
        "从场景移除，不删除接口",
    );
}

pub(super) fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    auto: &mut Automation,
    scene: &Scenario,
    project: &Project,
    running: bool,
) {
    let x = area.x;
    let y = area.y;
    let right = area.right();
    let n = scene.steps.len();
    let rows = scene.data.len().max(1);
    ui.text(r(x, y + 16., 65., 34.), "场景名称", 13., MUTED, false);
    let input = r(x + 69., y + 16., (area.w - 318.).clamp(104., 355.), 34.);
    ui.fill(input, BACK, 9.);
    ui.border(input, LINE, 9.);
    ui.input(
        input,
        F::Auto(Field::Name),
        &scene.name,
        "未命名场景",
        false,
        false,
    );
    if !running {
        ui.tool(
            r(input.right() + 7., y + 18., 30., 30.),
            "more",
            A::Select(vec![
                ("复制场景".into(), view(Action::Duplicate)),
                ("删除场景…".into(), view(Action::AskDelete)),
            ]),
            "场景操作",
        );
    }
    if !running && auto.delete_target.as_ref() == Some(&scene.id) {
        let confirm = r(x, y + 70., area.w, 56.);
        ui.fill(confirm, RED.alpha(0.06), 12.);
        ui.text(
            r(x + 15., y + 70., area.w - 212., 56.),
            "删除当前场景和测试数据？原接口与历史报告将保留。",
            13.,
            INK,
            true,
        );
        ui.button(
            r(right - 183., y + 82., 73., 32.),
            "取消",
            "",
            false,
            view(Action::CancelDelete),
        );
        ui.button(
            r(right - 100., y + 82., 88., 32.),
            "删除",
            "trash",
            true,
            view(Action::ConfirmDelete),
        );
        return;
    }
    let policy = r(right - 205., y + 17., 205., 32.);
    let selected = scene.stop_on_fail;
    let toggle = r(policy.right() - 38., policy.y + 5., 37., 22.);
    ui.text(
        r(policy.x, policy.y, 162., policy.h),
        "一行失败后停止整个场景",
        13.,
        if selected { INK } else { MUTED },
        false,
    );
    ui.fill(
        toggle,
        if selected {
            ACCENT
        } else {
            Color::hex(0xd1d6e4)
        },
        11.,
    );
    let knob = ui.slide(
        "fail-policy",
        r(if selected { 17. } else { 2. }, 2., 18., 18.),
    );
    ui.fill(
        r(toggle.x + knob.x, toggle.y + knob.y, knob.w, knob.h),
        Color::hex(0xfefeff),
        9.,
    );

    ui.hit(policy, view(Action::StopOnFail));
    if ui.hover(policy) {
        ui.io.hint = "关闭时，当前行失败后继续执行下一行数据".into();
    }
    ui.text(r(x, y + 72., 94., 32.), "测试步骤", 16., INK, true);
    if area.w > 488. {
        ui.text(
            r(x + 80., y + 72., area.w - 204., 32.),
            &format!(
                "{n} 步  ×  {rows} 轮    ·    预计 {} 次请求",
                n.saturating_mul(rows)
            ),
            12.5,
            SOFT,
            false,
        );
    }
    if !project.requests.is_empty() && n > 0 {
        ui.button(
            r(right - 109., y + 72., 109., 32.),
            "添加步骤",
            "plus",
            false,
            selector(project),
        );
    }
    let area = r(x, y + 113., area.w, area.h - 120.);
    if n == 0 {
        if project.requests.is_empty() {
            empty(
                ui,
                area,
                "link",
                "还没有已保存的接口",
                "先在接口管理中保存请求，再将它添加到场景。",
                Some(("快捷请求", A::New)),
            );
        } else {
            empty(
                ui,
                area,
                "layers",
                "编排第一个测试步骤",
                "选择要引用的接口，后置断言和提取规则会一同执行。",
                Some(("添加步骤", selector(project))),
            );
        }
        return;
    }
    let h = n as f32 * ROW + 44.;
    auto.offset = auto.offset.clamp(0., (h - area.h).max(0.));
    let prev = ui.clip;
    ui.clip = prev.intersect(area);
    let start = (auto.offset / ROW).floor() as usize;
    let end = (start + (area.h / ROW).ceil() as usize + 1).min(n);
    for i in start..end {
        let req = project
            .requests
            .iter()
            .enumerate()
            .find(|(_, r)| r.id == scene.steps[i]);
        draw_step(
            ui,
            r(x, area.y + i as f32 * ROW - auto.offset, area.w - 9., ROW),
            i,
            n,
            req,
        );
    }
    let hint_y = area.y + n as f32 * ROW - auto.offset + 8.;
    ui.text(
        r(x + 46., hint_y, area.w - 55., 27.),
        "点击步骤编辑原接口。保存后，引用它的场景将使用最新配置。",
        12.2,
        SOFT,
        false,
    );
    ui.clip = prev;
    ui.scrollbar(r(area.x, area.y, area.w + 6., area.h), h, auto.offset);
}
