//! The model transcript is a view of the server's response, never a prompt.
//! Only text from the response is rendered. Tool output is inert source.
use super::{Action, Section, Viewer, placeholder};
use crate::ui::*;
use apikit_core::{Response, llm::Output};

pub(super) fn source(res: &Response, section: Section) -> &str {
    let Some(m) = res.llm.as_ref() else { return "" };
    match section {
        Section::Answer | Section::Source => &m.text,
        Section::Reasoning => &m.reasoning,
        Section::Tools => &m.tools,
    }
}

fn tokens(m: &Output) -> Option<String> {
    match (m.input_tokens, m.output_tokens, m.total_tokens) {
        (Some(i), Some(o), _) => Some(format!("↑ {i}    ↓ {o}")),
        (_, _, Some(total)) => Some(format!("{total} tokens")),
        (Some(n), _, _) => Some(format!("↑ {n}")),
        (_, Some(n), _) => Some(format!("↓ {n}")),
        _ => None,
    }
}

fn button(ui: &mut Ui<'_, '_>, area: Rect, text: &str, action: Action, on: bool) {
    let hot = ui.hover(area);
    if on || hot {
        ui.fill(area, if on { PALE } else { ACCENT.alpha(0.06) }, 8.);
    }
    ui.center(area, text, 12.3, if on || hot { ACCENT } else { MUTED }, on);
    ui.hit(area, A::Resp(action));
}

fn clean(text: &str) -> &str {
    let line = text.lines().next().unwrap_or_default();
    &line[..line.floor_char_boundary(line.len().min(256))]
}

// Small panes put controls on their own row so protocol names, TTFT and usage
// stay visible even on a narrow window with an expanded request tree.
pub(super) fn header(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    v: &Viewer,
    res: &Response,
    running: bool,
) -> f32 {
    let m = res.llm.as_ref().expect("model page");
    let lhs = area.x + 16.;
    let mut y = area.y;
    let sections = [
        (Section::Answer, "正文", true),
        (Section::Source, "源码", true),
        (Section::Reasoning, "思考", !m.reasoning.is_empty()),
        (Section::Tools, "工具", !m.tools.is_empty()),
    ];
    let extra = if running {
        73.
    } else if v.offset > 18. {
        31.
    } else {
        0.
    };
    let can_split = !v.search && !res.stream.is_empty();
    let buttons = sections.iter().filter(|s| s.2).count() as f32 * 49.
        + extra
        + if can_split { 84. } else { 0. };
    let stacked = area.w - buttons < 440.;
    let right = area.right() - 14.;
    let mut x = lhs;
    let limit = if stacked { right } else { right - buttons - 8. };
    let proto = clean(&m.protocol);
    let badge = r(x, y + 8., (ui.width(proto, 12.3) + 20.).min(156.), 24.);
    ui.fill(badge, ACCENT.alpha(0.09), 8.);
    ui.center(badge, proto, 12.3, ACCENT, true);
    x = badge.right() + 10.;
    let mode = if running {
        "接收中"
    } else if !m.error.is_empty() || !res.error.is_empty() || !m.complete {
        "未完成"
    } else if m.streaming {
        "流式"
    } else {
        "非流式"
    };
    let color = if running {
        ACCENT
    } else if mode == "未完成" {
        RED
    } else {
        GREEN
    };
    let w = ui.width(mode, 12.).ceil() + 19.;
    let stream = r(x, y, w, 40.);
    ui.fill(r(x + 2., y + 17., 6., 6.), color, 3.);
    ui.text(r(x + 14., y, w - 12., 40.), mode, 12., color, false);
    if ui.hover(stream) || ui.hover(badge) {
        ui.io.hint = format!(
            "{}   {}   {}",
            m.protocol,
            clean(&m.model),
            clean(&m.finish_reason)
        );
    }
    x += w + 9.;
    let ttft = m
        .first_token_ms
        .map(|ms| format!("首 Token  {}", super::timing::ms(Some(ms))));
    let usage = tokens(m);
    let needed = ttft
        .iter()
        .chain(usage.iter())
        .map(|s| ui.width(s, 12.5) + 24.)
        .sum::<f32>();
    if !m.model.is_empty() && limit - x - needed > 65. {
        let model = clean(&m.model);
        let width = (limit - x - needed - 10.).min(190.);
        let label = folio_cpui::truncate_middle(model, width, |s| ui.width(s, 12.3));
        let w = ui.width(&label, 12.3).ceil() + 4.;
        let cell = r(x, y, w, 40.);
        ui.text(cell, &label, 12.3, MUTED, false);
        if ui.hover(cell) {
            ui.io.hint = model.to_owned();
        }
        x += w + 10.;
    }
    for (text, hint) in [
        (
            ttft,
            "从请求开始到首个可见文字增量，不含角色、空白和思考事件",
        ),
        (usage, "↑ 输入 Token    ↓ 输出 Token    由服务端返回"),
    ] {
        let Some(label) = text else { continue };
        let w = ui.width(&label, 12.5).ceil() + 8.;
        if x + w > limit {
            continue;
        }
        ui.fill(r(x, y + 13., 1., 14.), LINE, 0.);
        let cell = r(x + 8., y + 5., w, 30.);
        ui.center(
            cell,
            &label,
            12.5,
            if ui.hover(cell) { ACCENT } else { MUTED },
            false,
        );
        if ui.hover(cell) {
            ui.io.hint = hint.into();
        }
        ui.hit(cell, A::Resp(Action::Tab(super::Page::Timing)));
        x += w + 16.;
    }
    if stacked {
        y += 32.;
    }
    x = if stacked { lhs } else { right - buttons };
    for (section, label, show) in sections {
        if !show {
            continue;
        }
        button(
            ui,
            r(x, y + 7., 46., 26.),
            label,
            Action::Section(section),
            v.section == section,
        );
        x += 49.;
    }
    if can_split {
        let split = r(x + 3., y + 7., 78., 26.);
        button(ui, split, "SSE 分屏", Action::Split, !v.split_off);
        if ui.hover(split) {
            ui.io.hint = if v.split_off {
                "并排显示模型输出与事件流"
            } else {
                "收起右侧事件流"
            }
            .into();
        }
        x += 84.;
    }
    if running {
        button(
            ui,
            r(x + 2., y + 7., 70., 26.),
            if v.detached {
                "继续跟随"
            } else {
                "跟随输出"
            },
            Action::Follow,
            !v.detached,
        );
    } else if v.offset > 18. {
        ui.tool(
            r(x + 1., y + 6., 28., 28.),
            "up",
            A::Resp(Action::Top),
            "回到开头",
        );
    }
    y += 40.;
    ui.line(lhs, y, area.w - 32.);
    let error = if !res.error.is_empty() {
        &res.error
    } else {
        &m.error
    };
    let warning = if !error.is_empty() {
        clean(error)
    } else if !running && m.streaming && !m.complete {
        "流已结束，未收到完整的结束事件"
    } else {
        ""
    };
    if !warning.is_empty() {
        let b = r(lhs, y + 4., area.w - 32., 26.);
        ui.fill(b, RED.alpha(0.065), 8.);
        ui.text(r(b.x + 10., b.y, b.w - 20., b.h), warning, 12.5, RED, false);
        y += 32.;
    }
    y + 3.
}

pub(super) fn draw(ui: &mut Ui<'_, '_>, area: Rect, v: &mut Viewer, res: &Response, running: bool) {
    let text = source(res, v.section);
    if text.is_empty() {
        let label = if running {
            "等待正文…"
        } else {
            "没有返回可显示的正文"
        };
        placeholder(ui, area, label, if running { "clock" } else { "file" });
    } else {
        v.markdown
            .draw(ui, area, text, &mut v.offset, running && !v.detached);
    }
}
