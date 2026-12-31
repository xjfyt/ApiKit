use super::*;
use apikit_core::StepOptions;

fn sequence(
    ui: &mut Ui,
    b: Rect,
    i: usize,
    count: usize,
    color: Color,
    opened: bool,
    draggable: bool,
) {
    let x = b.x + 17.;
    let mid = b.y + ROW * 0.5;
    if i > 0 {
        ui.fill(
            r(x - 0.8, b.y, 1.6, mid - b.y - 15.),
            ACCENT.alpha(0.22),
            0.,
        );
    }
    if i + 1 < count {
        ui.fill(
            r(x - 0.8, mid + 15., 1.6, b.bottom() - mid - 15.),
            ACCENT.alpha(0.22),
            0.,
        );
        ui.icon(
            r(x - 6., b.bottom() - 12., 12., 12.),
            "down",
            ACCENT.alpha(0.6),
        );
    }
    let node = r(x - 14., mid - 14., 28., 28.);
    if draggable {
        let grip = node.inset(-3., -6.);
        ui.hit(grip, view(Action::DragStep(i)));
        if ui.hover(grip) {
            ui.io.hint = "拖动调整步骤顺序".into();
            ui.fill(node.inset(-1., -1.), ACCENT, 15.);
            for dx in [-3., 3.] {
                for dy in [-5., 0., 5.] {
                    ui.fill(
                        r(x + dx - 1.5, mid + dy - 1.5, 3., 3.),
                        Color::hex(0xfefeff),
                        1.5,
                    );
                }
            }
            return;
        }
    }
    ui.fill(node, if opened { color } else { color.alpha(0.10) }, 14.);
    ui.border(node, color.alpha(0.15), 14.);
    ui.center(
        node,
        &(i + 1).to_string(),
        if i < 999 { 12. } else { 8.5 },
        if opened { Color::hex(0xfefeff) } else { color },
        true,
    );
}

fn request(ui: &mut Ui, b: Rect, req_idx: usize, req: &Request, disabled: bool) {
    let color = if disabled {
        SOFT
    } else {
        method_color(&req.method)
    };
    let mid = b.y + b.h * 0.5;
    let badge = r(b.x + 4., mid - 12., 65., 24.);
    ui.fill(badge, color.alpha(0.09), 8.);
    ui.center(badge, &req.method, 11.7, color, true);
    let x = badge.right() + 13.;
    let detail = b.w > 410.;
    let width = b.right() - x - if detail { 116. } else { 6. };
    let title = if req.name.trim().is_empty() {
        "未命名接口"
    } else {
        &req.name
    };
    let short = folio_cpui::truncate_end(
        &title[..title.floor_char_boundary(title.len().min(1024))],
        width - 4.,
        |t| ui.width(t, 14.),
    );
    ui.text(
        r(x, mid - 23., width, 23.),
        &short,
        14.,
        if disabled { SOFT } else { INK },
        true,
    );
    let url = req.url.split(['?', '#']).next().unwrap_or("");
    let safe = if url.contains('@') {
        "含私密参数的地址"
    } else {
        url
    };
    ui.mono(
        r(x, mid + 1., width, 20.),
        safe,
        11.8,
        if disabled { SOFT } else { MUTED },
        false,
    );
    ui.hit(b, A::Open(req_idx));
    if ui.hover(b) {
        ui.io.hint = "打开引用的接口，编辑请求和后置操作".into();
    }
    if detail {
        let extracts = req
            .rules
            .iter()
            .filter(|rule| rule.op == "capture" || !rule.capture.is_empty())
            .count();
        let asserts = req.rules.iter().filter(|rule| rule.op != "capture").count();
        ui.center(
            r(b.right() - 113., mid - 11., 108., 22.),
            &format!("{asserts} 断言   {extracts} 提取"),
            12.,
            MUTED,
            false,
        );
    }
}

pub(super) fn draw(
    ui: &mut Ui,
    b: Rect,
    i: usize,
    scene: &Scenario,
    editor: &flow::Editor,
    req: Option<(usize, &Request)>,
    draggable: bool,
) {
    let default = StepOptions::default();
    let opt = scene.options.get(i).unwrap_or(&default);
    let error = editor.issue(scene, i);
    let opened = editor.opened == Some(i);
    let c = if error.is_some() {
        RED
    } else if opt.disabled {
        SOFT
    } else {
        ACCENT
    };
    sequence(ui, b, i, scene.steps.len(), c, opened, draggable);
    let height = if opened { b.h } else { ROW };
    let card = r(b.x + 45., b.y + 5., b.w - 47., height - 10.);
    let hover = ui.hover(card);
    let bottom = if opened {
        PALE.alpha(0.55)
    } else if hover {
        PALE.alpha(0.36)
    } else {
        BACK.alpha(0.63)
    };
    ui.gradient(card, 13., WHITE, bottom, 164.);
    ui.border(
        card,
        if hover || opened || error.is_some() {
            c.alpha(0.42)
        } else {
            LINE
        },
        13.,
    );
    let mid = b.y + ROW * 0.5;
    let enabled = r(card.x + 7., mid - 15., 30., 30.);
    let check = enabled.inset(7., 7.);
    if ui.hover(enabled) {
        ui.fill(enabled, PALE, 9.);
        ui.io.hint = if opt.disabled {
            "启用此步骤"
        } else {
            "停用此步骤，保留执行规则"
        }
        .into();
    }
    if opt.disabled {
        ui.border(check, SOFT, 5.);
    } else {
        ui.fill(check, ACCENT, 5.);
        ui.icon(check.inset(1., 1.), "check", Color::hex(0xfefeff));
    }
    ui.hit(enabled, view(Action::ToggleStep(i)));
    let controls = card.right() - 99.;
    let (left, pill_y) = branches::caption(ui, controls - 9., mid, scene, i);
    let pill = rules::disclosure(ui, controls - 9., pill_y, i, opt, opened, error.as_deref());
    let open = r(
        enabled.right(),
        mid - 29.,
        left.min(pill.x) - enabled.right() - 8.,
        58.,
    );
    if let Some((idx, item)) = req {
        request(ui, open, idx, item, opt.disabled);
    } else {
        ui.text(open, "接口已移除，请重新添加步骤", 13., RED, true);
    }
    if i > 0 {
        ui.tool(
            r(controls, mid - 14., 28., 28.),
            "up",
            view(Action::Up(i)),
            "上移步骤",
        );
    }
    if i + 1 < scene.steps.len() {
        ui.tool(
            r(controls + 30., mid - 14., 28., 28.),
            "down",
            view(Action::Down(i)),
            "下移步骤",
        );
    }
    ui.tool(
        r(controls + 60., mid - 14., 28., 28.),
        "trash",
        view(Action::Remove(i)),
        "从场景移除，不删除接口",
    );
    if opened && b.h > ROW {
        let panel = r(card.x, card.y + ROW - 10., card.w, b.h - ROW);
        let clip = panel.intersect(ui.clip);
        if clip.h > 0. {
            ui.layer(clip, (panel.h / rules::BASE).min(1.), |ui| {
                rules::panel(
                    ui,
                    panel,
                    scene,
                    i,
                    opt,
                    editor.invalid(scene, i),
                    error.as_deref(),
                );
            });
        }
    }
}
