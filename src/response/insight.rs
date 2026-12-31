//! Read-only projections of server-supplied steps and decisions. Arguments,
//! results, and suggested actions are inert text, including URLs and commands.
use crate::ui::*;
use apikit_core::{
    Response,
    insight::{Answer, Candidate, Decision, Step},
};
use folio_render::FontKind;
use std::{fmt::Write, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

const STEP: f32 = 46.;
const HEAD: f32 = 34.;
const GAP: f32 = 9.;
const LINE_H: f32 = 19.;
const SCORE_H: f32 = 31.;
const WARNING: &str = "仅展示部分内容，请查看原文";

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Toggle(usize),
    Candidates(usize),
}

#[derive(Default)]
pub(super) struct Panel {
    steps: Fold,
    answers: Fold,
    blocks: [Block; 2],
}

struct Fold {
    open: Option<usize>,
    reveal: bool,
}

impl Default for Fold {
    fn default() -> Self {
        Self {
            open: Some(0),
            reveal: false,
        }
    }
}

impl Fold {
    fn toggle(&mut self, i: usize) {
        self.open = (self.open != Some(i)).then_some(i);
        self.reveal = self.open.is_some();
    }

    fn scroll(&mut self, view: Rect, count: usize, detail: f32, offset: &mut f32) -> f32 {
        let height = HEAD + count as f32 * STEP + detail + 6.;
        if std::mem::take(&mut self.reveal)
            && let Some(i) = self.open
        {
            let top = HEAD + i as f32 * STEP;
            let bottom = top + STEP + detail;
            *offset = offset.clamp((bottom - view.h).min(top), top);
        }
        *offset = offset.clamp(0., (height - view.h).max(0.));
        height
    }
}

impl Panel {
    pub(super) fn apply(&mut self, action: Action) {
        match action {
            Action::Toggle(i) => self.steps.toggle(i),
            Action::Candidates(i) => self.answers.toggle(i),
        }
    }

    // Search and copy include folded rows. Keep wire names and unscaled scores.
    pub(super) fn text(&self, res: &Response, decision: bool) -> String {
        let Some(data) = &res.insight else {
            return String::new();
        };
        let mut out = String::new();
        if decision {
            let Some(d) = &data.decision else { return out };
            field(&mut out, "协议", &d.protocol);
            if d.answers.is_empty() {
                field(&mut out, "决策结果", &d.label);
                field(&mut out, "决策依据", &d.reason);
                field(&mut out, "动作", &d.action);
                scores(&mut out, d.confidence, &d.candidates, "得分");
            } else {
                field(&mut out, "模型", &d.model);
                field(&mut out, "Token", &usage(d));
                for a in &d.answers {
                    let _ = writeln!(out, "{}  ·  {}", a.id, a.kind);
                    field(&mut out, answer_title(a), &a.label);
                    scores(&mut out, a.confidence, &a.candidates, "概率");
                }
            }
        } else {
            for (i, s) in data.steps.iter().enumerate() {
                let _ = writeln!(out, "{}. {}", i + 1, s.name);
                field(&mut out, "类型", &s.kind);
                field(&mut out, "ID", &s.id);
                field(&mut out, "状态", &s.status);
                if let Some(ms) = s.elapsed_ms {
                    let _ = writeln!(out, "首次到达  {ms} ms");
                }
                if let Some(seq) = s.event_seq {
                    let _ = writeln!(out, "SSE  #{seq}");
                }
                field(&mut out, "输入", &s.input);
                field(&mut out, "输出", &s.output);
            }
        }
        if res.truncated || data.truncated {
            out.push_str(WARNING);
        }
        out
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        res: &Response,
        offset: &mut f32,
        decision: bool,
    ) {
        if area.w < 1. || area.h < 1. {
            return;
        }
        let old = ui.clip;
        ui.clip = old.intersect(area);
        let data = res.insight.as_ref();
        let mut view = area.inset(if area.w > 560. { 15. } else { 8. }, 0.);
        if (res.truncated || data.is_some_and(|d| d.truncated)) && view.h > 60. {
            let b = r(view.x, view.y, view.w, 26.);
            ui.icon(r(b.x + 2., b.y + 6., 14., 14.), "info", MUTED);
            ui.text(
                r(b.x + 23., b.y, b.w - 23., b.h),
                WARNING,
                12.,
                MUTED,
                false,
            );
            view.y += b.h;
            view.h -= b.h;
            ui.clip = ui.clip.intersect(view);
        }
        let height = if decision && let Some(d) = data.and_then(|v| v.decision.as_ref()) {
            if d.answers.is_empty() {
                self.decision(ui, view, d, offset)
            } else {
                self.answers(ui, view, d, offset)
            }
        } else if !decision && let Some(d) = data.filter(|v| !v.steps.is_empty()) {
            self.steps(ui, view, &d.steps, offset)
        } else {
            *offset = 0.;
            super::placeholder(ui, view, "暂无可显示的内容", "list");
            0.
        };
        ui.clip = old.intersect(area);
        ui.scrollbar(r(area.x, view.y, area.w, view.h), height, *offset);
        ui.clip = old;
    }
}

fn field(out: &mut String, name: &str, value: &str) {
    if !value.is_empty() {
        let _ = writeln!(out, "{name}  {value}");
    }
}

fn scores(out: &mut String, confidence: Option<f64>, items: &[Candidate], metric: &str) {
    if let Some(score) = confidence {
        let _ = writeln!(out, "置信度  {score}");
    }
    for c in items {
        let _ = write!(out, "候选项  {}", c.label);
        if let Some(score) = c.score {
            let _ = write!(out, "    {metric}  {score}");
        }
        out.push('\n');
    }
}

fn fitted(ui: &mut Ui<'_, '_>, b: Rect, text: &str, size: f32, color: Color, bold: bool) {
    if b.w <= 0. {
        return;
    }
    let line = text.lines().next().unwrap_or_default();
    let label = folio_cpui::truncate_end(line, b.w - 3., |s| ui.width(s, size));
    ui.text(b, &label, size, color, bold);
    if ui.hover(b) && label != text {
        ui.io.hint = line.to_owned();
    }
}

// Only cache the two visible fields. Shape each payload once per change,
// preserving long JSON strings, explicit line breaks and whole graphemes.
#[derive(Default)]
struct Block {
    text: String,
    bullets: Option<String>,
    viewport: (f32, f32, Style),
    lines: Vec<Range<usize>>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Style {
    #[default]
    Text,
    Code,
    Action,
}

impl Block {
    fn code(&self) -> bool {
        self.viewport.2 == Style::Code
            || (self.viewport.2 == Style::Action
                && self.bullets.is_none()
                && self.text.starts_with(['[', '{']))
    }

    fn measure(&mut self, ui: &mut Ui<'_, '_>, text: &str, width: f32, style: Style) -> f32 {
        if text.is_empty() {
            return 0.;
        }
        let viewport = (width, ui.f.scale(), style);
        if self.viewport != viewport || self.text != text {
            self.viewport = viewport;
            text.clone_into(&mut self.text);
            // Format simple action lists for reading, but keep the original
            // JSON for copying. Never reinterpret tool arguments as actions.
            self.bullets = if style == Style::Action && text.starts_with('[') {
                serde_json::from_str::<Vec<String>>(text)
                    .ok()
                    .filter(|v| !v.is_empty())
                    .map(|v| format!("•  {}", v.join("\n•  ")))
            } else {
                None
            };
            let text = self.bullets.as_deref().unwrap_or(text);
            self.lines.clear();
            let kind = if self.code() {
                FontKind::Mono
            } else {
                FontKind::Ui
            };
            let advances =
                ui.f.advances_in(kind, Default::default(), 12.7, text, 0..text.len());
            let mut widths = advances.into_iter();
            let mut start = 0;
            let mut used = 0.;
            for (i, g) in text.grapheme_indices(true) {
                let w: f32 = widths.by_ref().take(g.chars().count()).sum();
                if matches!(g, "\n" | "\r" | "\r\n") {
                    self.lines.push(start..i);
                    start = i + g.len();
                    used = 0.;
                    continue;
                }
                if start < i && used + w > width - 24. {
                    self.lines.push(start..i);
                    start = i;
                    used = 0.;
                }
                used += w;
            }
            if start < text.len() {
                self.lines.push(start..text.len());
            }
        }
        39. + LINE_H * self.lines.len() as f32
    }

    fn draw(&self, ui: &mut Ui<'_, '_>, b: Rect, title: &str, icon: &str, tone: Color) {
        if b.w < 1. || b.intersect(ui.clip).h <= 0. {
            return;
        }
        ui.fill(b, Color::hex(0xf6f7fb), 9.);
        ui.border(b, LINE.alpha(0.68), 9.);
        if b.y + 30. > ui.clip.y {
            ui.icon(r(b.x + 10., b.y + 8., 14., 14.), icon, tone);
            ui.text(r(b.x + 30., b.y, b.w - 64., 30.), title, 12., MUTED, true);
            ui.tool(
                r(b.right() - 32., b.y + 2., 26., 26.),
                "copy",
                A::Copy(self.text.clone()),
                &format!("复制{title}"),
            );
            ui.line(b.x + 1., b.y + 29., b.w - 2.);
        }
        let y = b.y + 34.;
        let first = ((ui.clip.y - y) / LINE_H).floor().max(0.) as usize;
        let last = ((ui.clip.bottom() - y) / LINE_H).ceil().max(0.) as usize;
        for i in first..last.min(self.lines.len()) {
            let row = r(b.x + 11., y + i as f32 * LINE_H, b.w - 22., LINE_H);
            let text = &self.bullets.as_ref().unwrap_or(&self.text)[self.lines[i].clone()];
            if self.code() && self.text.starts_with(['[', '{']) {
                let clip = row.intersect(ui.clip);
                let mut x = row.x;
                crate::snippets::colors(text, |span, tone| {
                    x = ui.f.text(
                        FontKind::Mono,
                        12.7,
                        x,
                        row.y + 14.,
                        &text[span],
                        crate::theme::paint(tone),
                        clip,
                    );
                });
            } else if self.code() {
                ui.mono(row, text, 12.7, INK, false);
            } else {
                ui.text(row, text, 12.7, INK, false);
            }
        }
    }
}

fn state(status: &str) -> (&str, Color) {
    match status {
        "completed" | "success" | "succeeded" | "done" => ("已完成", GREEN),
        "failed" | "error" => ("失败", RED),
        "in_progress" | "running" | "searching" => ("进行中", BLUE),
        "queued" | "pending" => ("等待中", MUTED),
        "requires_action" => ("等待操作", Color::hex(0x9a5e14)),
        "expired" => ("已过期", MUTED),
        "incomplete" => ("未完成", Color::hex(0x9a5e14)),
        "cancelled" | "canceled" => ("已取消", MUTED),
        _ => (status, MUTED),
    }
}

impl Panel {
    fn steps(&mut self, ui: &mut Ui<'_, '_>, view: Rect, steps: &[Step], offset: &mut f32) -> f32 {
        let selected = self.steps.open.and_then(|i| steps.get(i));
        let input = selected.map_or("", |s| s.input.as_str());
        let output = selected.map_or("", |s| s.output.as_str());
        let width = (view.w - 42.).max(1.);
        let split = width >= 510. && !input.is_empty() && !output.is_empty();
        let col = if split { (width - GAP) * 0.5 } else { width };
        let h1 = self.blocks[0].measure(ui, input, col, Style::Code);
        let h2 = self.blocks[1].measure(ui, output, col, Style::Code);
        let (h1, h2) = if split && h1.max(h2) <= 200. {
            (h1.max(h2), h1.max(h2))
        } else {
            (h1, h2)
        };
        let second = if !split && h1 > 0. && h2 > 0. {
            h1 + GAP
        } else {
            0.
        };
        let mut detail = h1.max(second + h2);
        if detail > 0. {
            detail += GAP;
        }
        let height = self.steps.scroll(view, steps.len(), detail, offset);
        let mut y = view.y - *offset;
        let timed = steps.iter().any(|s| s.elapsed_ms.is_some());
        ui.icon(r(view.x + 6., y + 10., 15., 15.), "layers", ACCENT);
        ui.text(
            r(view.x + 29., y, view.w - 180., HEAD),
            &format!("Agent 时间线    ·    {} 个步骤", steps.len()),
            12.7,
            INK,
            true,
        );
        let lock = r(view.x + 208., y, 72., HEAD);
        ui.icon(r(lock.x + 8., y + 10., 14., 14.), "lock", MUTED);
        ui.text(r(lock.x + 28., y, 44., HEAD), "只读", 12., MUTED, false);
        if ui.hover(lock) {
            ui.io.hint = "仅显示服务端返回的步骤，ApiKit 不会执行工具".into();
        }
        if timed && view.w >= 410. {
            ui.center(
                r(view.right() - 124., y, 92., HEAD),
                "首次到达",
                11.8,
                MUTED,
                false,
            );
        }
        ui.line(view.x, y + HEAD - 1., view.w);
        y += HEAD;
        for (i, s) in steps.iter().enumerate() {
            if y >= ui.clip.bottom() {
                break;
            }
            let open = self.steps.open == Some(i) && detail > 0.;
            let row = r(view.x, y, view.w, STEP);
            let end = row.bottom() + if open { detail } else { 0. };
            if end > ui.clip.y {
                if i + 1 < steps.len() {
                    ui.fill(r(row.x + 16., row.y + 36., 1., end - row.y - 26.), LINE, 0.);
                }
                if row.bottom() > ui.clip.y {
                    step(ui, row, s, i, open, timed);
                }
                if open {
                    let x = row.x + 37.;
                    let y = row.bottom();
                    let p = ui.io.motion.show(crate::motion::Part::Response);
                    ui.layer(ui.clip, 0.45 + 0.55 * p, |ui| {
                        self.blocks[0].draw(ui, r(x, y, col, h1), "输入", "braces", BLUE);
                        let right = if split { x + col + GAP } else { x };
                        self.blocks[1].draw(
                            ui,
                            r(right, y + second, col, h2),
                            "输出",
                            "file",
                            ACCENT,
                        );
                    });
                }
                ui.line(row.x + 37., end - 1., row.w - 42.);
            }
            y = end;
        }
        height
    }
}

fn step(ui: &mut Ui<'_, '_>, b: Rect, s: &Step, i: usize, open: bool, timed: bool) {
    let expandable = !s.input.is_empty() || !s.output.is_empty();
    let hover = ui.hover(b);
    if expandable {
        let heat = ui.io.motion.heat(b, hover);
        if open || hover {
            ui.fill(
                b.inset(0., 2.),
                ACCENT.alpha(if open { 0.065 } else { 0.04 * heat }),
                9.,
            );
        }
        ui.icon(
            r(b.right() - 24., b.y + 16., 14., 14.),
            if open { "down" } else { "right" },
            if hover || open { ACCENT } else { MUTED },
        );
        ui.hit(b, A::Resp(super::Action::Insight(Action::Toggle(i))));
    }
    let badge = r(b.x + 4., b.y + 11., 25., 25.);
    ui.fill(badge, if open { PALE } else { Color::hex(0xf3f5fb) }, 12.5);
    ui.center(
        badge,
        &(i + 1).to_string(),
        12.,
        if open { ACCENT } else { MUTED },
        true,
    );
    let mut right = b.right() - 32.;
    if timed {
        let clock = r(right - 92., b.y, 92., STEP);
        if let Some(seq) = s.event_seq {
            let hot = ui.hover(clock);
            let button = clock.inset(4., 2.);
            if hot {
                ui.fill(button, PALE, 8.);
                ui.io.hint = format!("点击查看首次收到这一步的 SSE 事件 #{seq}");
            }
            ui.center(
                r(clock.x, clock.y + 3., clock.w, 20.),
                &super::timing::ms(s.elapsed_ms),
                12.2,
                INK,
                false,
            );
            ui.center(
                r(clock.x, clock.y + 22., clock.w, 20.),
                &format!("SSE  #{seq}"),
                11.6,
                ACCENT,
                hot,
            );
            ui.hit(clock, A::Resp(super::Action::Locate(seq)));
        } else if s.elapsed_ms.is_some() {
            ui.center(clock, &super::timing::ms(s.elapsed_ms), 12.2, MUTED, false);
            if ui.hover(clock) {
                ui.io.hint = "从发送请求到首次收到该步骤的时间".into();
            }
        }
        right = clock.x;
    }
    if !s.status.is_empty() {
        let (label, tone) = state(&s.status);
        let width = (ui.width(label, 11.8) + 20.).clamp(54., 128.);
        let chip = r(right - width, b.y + 12., width, 22.);
        ui.fill(chip, tone.alpha(0.10), 8.);
        let fit = folio_cpui::truncate_end(label, width - 13., |s| ui.width(s, 11.8));
        ui.center(chip, &fit, 11.8, tone, true);
        if ui.hover(chip) {
            ui.io.hint.clone_from(&s.status);
        }
        right = chip.x;
    }
    let x = b.x + 38.;
    let w = right - x - 10.;
    let title = if s.name.is_empty() { &s.kind } else { &s.name };
    let mut meta = if title == &s.kind {
        String::new()
    } else {
        s.kind.clone()
    };
    if !s.id.is_empty() {
        if !meta.is_empty() {
            meta.push_str("   ·   ");
        }
        meta.push_str(&s.id);
    }
    let heading = if meta.is_empty() { b.h } else { 26. };
    fitted(ui, r(x, b.y, w, heading), title, 13.3, INK, true);
    if !meta.is_empty() && w > 0. {
        let copy = !s.id.is_empty() && (hover || open) && w > 50.;
        let limit = w - if copy { 27. } else { 0. };
        let fit = folio_cpui::truncate_middle(&meta, limit, |s| ui.width(s, 11.8));
        ui.text(r(x, b.y + 22., limit, 20.), &fit, 11.8, MUTED, false);
        if copy {
            let at = x + ui.width(&fit, 11.8).min(limit) + 4.;
            ui.tool(
                r(at, b.y + 20., 24., 24.),
                "copy",
                A::Copy(s.id.clone()),
                "复制步骤 ID",
            );
        }
    }
}

// Only display a proportional bar on a known unit interval. Other scores,
// including logits and values already in percent units, stay numeric.
fn fraction(value: f64) -> Option<f32> {
    (0.0..=1.0).contains(&value).then_some(value as f32)
}

fn meter(ui: &mut Ui<'_, '_>, b: Rect, value: f32, tone: Color) {
    if b.w < 16. {
        return;
    }
    ui.fill(b, tone.alpha(0.14), b.h * 0.5);
    if value > 0. {
        ui.fill(r(b.x, b.y, b.w * value, b.h), tone, b.h * 0.5);
    }
}

impl Panel {
    fn decision(&mut self, ui: &mut Ui<'_, '_>, view: Rect, d: &Decision, offset: &mut f32) -> f32 {
        let with_table = !d.candidates.is_empty();
        let split = view.w >= 590. && with_table && (!d.reason.is_empty() || !d.action.is_empty());
        let width = if split {
            (view.w * 0.53).floor()
        } else {
            view.w
        };
        let reason = self.blocks[0].measure(ui, &d.reason, width, Style::Text);
        let action = self.blocks[1].measure(ui, &d.action, width, Style::Action);
        let below = if reason > 0. && action > 0. {
            reason + GAP
        } else {
            0.
        };
        let body = reason.max(below + action);
        let table = table_height(&d.candidates);
        let table_y = if split || body == 0. { 0. } else { body + GAP };
        let height =
            74. + if with_table {
                body.max(table_y + table)
            } else {
                body
            } + 6.;
        *offset = offset.clamp(0., (height - view.h).max(0.));
        let top = view.y - *offset;
        summary(ui, r(view.x, top + 7., view.w, 58.), d);
        let y = top + 74.;
        self.blocks[0].draw(ui, r(view.x, y, width, reason), "决策依据", "file", BLUE);
        self.blocks[1].draw(
            ui,
            r(view.x, y + below, width, action),
            "动作",
            "layers",
            ACCENT,
        );
        if with_table {
            let x = if split { view.x + width + GAP } else { view.x };
            candidates(
                ui,
                r(x, y + table_y, view.right() - x, table),
                &d.candidates,
                &d.label,
                "得分",
            );
        }
        height
    }
}

fn summary(ui: &mut Ui<'_, '_>, b: Rect, d: &Decision) {
    if b.intersect(ui.clip).h <= 0. {
        return;
    }
    ui.gradient(b, 11., Color::hex(0xf1edff), Color::hex(0xf3f6ff), 115.);
    ui.border(b, ACCENT.alpha(0.1), 11.);
    let icon = r(b.x + 12., b.y + 12., 34., 34.);
    ui.fill(icon, ACCENT.alpha(0.10), 11.);
    ui.icon(icon.inset(7., 7.), "sliders", ACCENT);
    let mut right = b.right() - 9.;
    if let Some(value) = d.confidence {
        let score = value.to_string();
        let w = (b.w * 0.27)
            .clamp(115., 220.)
            .max(ui.width(&score, 14.) + 74.)
            .min(b.w * 0.45);
        let x = right - w;
        ui.fill(r(x, b.y + 12., 1., 34.), ACCENT.alpha(0.15), 0.);
        let track = fraction(value);
        let y = b.y + if track.is_some() { 8. } else { 15. };
        ui.text(r(x + 14., y, 43., 28.), "置信度", 12., MUTED, false);
        let sw = ui.width(&score, 14.).ceil().min(w - 67.);
        fitted(
            ui,
            r(right - sw - 9., y, sw + 6., 28.),
            &score,
            14.,
            ACCENT,
            true,
        );
        if let Some(f) = track {
            meter(ui, r(x + 14., b.y + 38., w - 22., 5.), f, ACCENT);
        }
        right = x - 9.;
    }
    let x = icon.right() + 11.;
    let proto = if d.protocol.is_empty() {
        "决策结果".into()
    } else {
        format!("决策结果   ·   {}", d.protocol)
    };
    fitted(
        ui,
        r(x, b.y + 5., right - x, 20.),
        &proto,
        11.9,
        MUTED,
        false,
    );
    if d.label.is_empty() {
        ui.text(
            r(x, b.y + 25., right - x, 26.),
            "未提供标签",
            13.,
            MUTED,
            false,
        );
    } else {
        let w = (right - x - 31.).min(ui.width(&d.label, 16.) + 10.);
        fitted(ui, r(x, b.y + 24., w, 27.), &d.label, 16., INK, true);
        ui.tool(
            r(x + w, b.y + 24., 26., 26.),
            "copy",
            A::Copy(d.label.clone()),
            "复制决策结果",
        );
    }
}

fn table_height(items: &[Candidate]) -> f32 {
    if items.is_empty() {
        0.
    } else {
        SCORE_H * (1. + items.len() as f32) + 4.
    }
}

fn candidates(ui: &mut Ui<'_, '_>, b: Rect, items: &[Candidate], label: &str, metric: &str) {
    if b.intersect(ui.clip).h <= 0. {
        return;
    }
    ui.border(b, LINE, 9.);
    let x = b.x + 12.;
    let right = b.right() - 12.;
    let scores = items.iter().filter_map(|c| c.score);
    let bars = scores.clone().all(|s| fraction(s).is_some());
    let score_width = scores
        .map(|s| ui.width(&s.to_string(), 12.5))
        .reduce(f32::max);
    ui.icon(r(x, b.y + 8., 15., 15.), "list", ACCENT);
    ui.text(
        r(x + 22., b.y, b.w - 105., SCORE_H),
        &format!("候选项    {}", items.len()),
        12.2,
        MUTED,
        true,
    );
    if score_width.is_some() {
        ui.text(r(right - 26., b.y, 27., SCORE_H), metric, 12., MUTED, false);
    }
    ui.line(b.x + 1., b.y + SCORE_H, b.w - 2.);
    for (i, c) in items.iter().enumerate() {
        let y = b.y + (i + 1) as f32 * SCORE_H;
        let row = r(b.x + 4., y + 2., b.w - 8., SCORE_H - 3.);
        if row.intersect(ui.clip).h <= 0. {
            continue;
        }
        let chosen = !label.is_empty() && label == c.label;
        let tone = if chosen { ACCENT } else { BLUE };
        if chosen || ui.hover(row) {
            ui.fill(row, tone.alpha(if chosen { 0.075 } else { 0.045 }), 6.);
        }
        let mut end = right;
        if let Some(col) = score_width {
            let score = c.score.map_or("—".into(), |s| s.to_string());
            let sw = ui.width(&score, 12.5).ceil().min(b.w * 0.5);
            fitted(
                ui,
                r(right - sw - 2., row.y, sw + 5., row.h),
                &score,
                12.5,
                if chosen { tone } else { INK },
                chosen,
            );
            end = right - col.min(b.w * 0.5).max(44.) - 9.;
            if bars && b.w >= 238. && end - b.x > b.w * 0.43 + 30. {
                let start = b.x + b.w * 0.43;
                if let Some(value) = c.score.and_then(fraction) {
                    meter(ui, r(start, y + 13., end - start, 6.), value, tone);
                }
                end = start - 8.;
            }
        }
        if chosen {
            ui.icon(r(x, y + 8., 15., 15.), "check", tone);
        }
        let start = x + 21.;
        fitted(
            ui,
            r(start, row.y, end - start, row.h),
            &c.label,
            12.7,
            if chosen { tone } else { INK },
            chosen,
        );
        ui.hit(row, A::Copy(c.label.clone()));
        if ui.hover(row) && ui.io.hint.is_empty() {
            ui.io.hint = "复制候选项名称".into();
        }
    }
}

fn usage(d: &Decision) -> String {
    [("输入", d.input_tokens), ("输出", d.output_tokens)]
        .into_iter()
        .filter_map(|(key, n)| n.map(|n| format!("{key} {n}")))
        .collect::<Vec<_>>()
        .join("   ·   ")
}

fn answer_title(a: &Answer) -> &'static str {
    match a.kind.as_str() {
        "choice" => "选择",
        "score" => "期望分",
        "noul" => "为真概率",
        _ => "结果",
    }
}

impl Panel {
    fn answers(&mut self, ui: &mut Ui<'_, '_>, view: Rect, d: &Decision, offset: &mut f32) -> f32 {
        let table = self
            .answers
            .open
            .and_then(|i| d.answers.get(i))
            .map_or(0., |a| table_height(&a.candidates));
        let detail = if table > 0. { table + GAP } else { 0. };
        let height = self.answers.scroll(view, d.answers.len(), detail, offset);
        let mut y = view.y - *offset;
        let usage = usage(d);
        let mut right = view.right() - 8.;
        if !usage.is_empty() {
            let tokens = format!("Token    {usage}");
            let w = (ui.width(&tokens, 12.) + 6.).min(view.w * 0.44);
            right -= w;
            fitted(ui, r(right, y, w, HEAD), &tokens, 12., MUTED, false);
        }
        let name = format!("{}    ·    {} 个问题", d.protocol, d.answers.len());
        ui.icon(r(view.x + 6., y + 9., 16., 16.), "sliders", ACCENT);
        let x = view.x + 30.;
        let w = ui.width(&name, 13.).ceil() + 14.;
        fitted(ui, r(x, y, w.min(right - x), HEAD), &name, 13., INK, true);
        fitted(
            ui,
            r(x + w, y, right - x - w - 8., HEAD),
            &d.model,
            12.2,
            MUTED,
            false,
        );
        y += HEAD;
        ui.line(view.x, y - 1., view.w);
        for (i, a) in d.answers.iter().enumerate() {
            if y >= ui.clip.bottom() {
                break;
            }
            let open = self.answers.open == Some(i) && detail > 0.;
            let b = r(view.x, y, view.w, STEP);
            if b.bottom() > ui.clip.y {
                answer(ui, b, i, a, open);
            }
            y += STEP;
            if open {
                // A score is an expectation over bins. Only choice picks a row.
                let chosen = if a.kind == "choice" { &a.label } else { "" };
                let area = r(b.x + 29., y, b.w - 35., table);
                let p = ui.io.motion.show(crate::motion::Part::Response);
                ui.layer(ui.clip, 0.45 + 0.55 * p, |ui| {
                    candidates(ui, area, &a.candidates, chosen, "概率")
                });
                y += detail;
            }
            ui.line(view.x, y - 1., view.w);
        }
        height
    }
}

fn answer(ui: &mut Ui<'_, '_>, b: Rect, i: usize, a: &Answer, open: bool) {
    if !a.candidates.is_empty() {
        if open || ui.hover(b) {
            ui.fill(
                b.inset(0., 2.),
                ACCENT.alpha(if open { 0.065 } else { 0.04 }),
                8.,
            );
        }
        ui.icon(
            r(b.x + 7., b.y + 16., 14., 14.),
            if open { "down" } else { "right" },
            ACCENT,
        );
        ui.hit(b, A::Resp(super::Action::Insight(Action::Candidates(i))));
    }
    let x = b.x + 30.;
    let left = (b.w * 0.26).min(284.);
    let value = x + left;
    let mut end = b.right() - 7.;
    fitted(ui, r(x, b.y + 3., left - 10., 21.), &a.id, 13., INK, true);
    fitted(
        ui,
        r(x, b.y + 23., left - 10., 19.),
        &a.kind,
        11.8,
        MUTED,
        false,
    );
    if let Some(c) = a.confidence {
        let score = c.to_string();
        let w = (b.w * 0.34).min(220.);
        end -= w;
        let y = b.y + if fraction(c).is_some() { 6. } else { 11. };
        ui.text(r(end, y, 44., 24.), "置信度", 12., MUTED, false);
        fitted(ui, r(end + 48., y, w - 48., 24.), &score, 12.8, INK, false);
        if let Some(f) = fraction(c) {
            meter(ui, r(end, b.y + 31., w - 8., 4.), f, ACCENT);
        }
        end -= 12.;
    }
    let w = end - value - 30.;
    let title = answer_title(a);
    fitted(ui, r(value, b.y + 3., w, 18.), title, 11.5, MUTED, false);
    if let Some(f) = a.probability.and_then(fraction)
        && w > 125.
    {
        meter(
            ui,
            r(value + 58., b.y + 10., (w - 68.).min(130.), 4.),
            f,
            BLUE,
        );
    }
    fitted(
        ui,
        r(value, b.y + 20., w, 23.),
        &a.label,
        13.2,
        ACCENT,
        true,
    );
    if w > 20. && !a.label.is_empty() {
        let at = value + w.min(ui.width(&a.label, 13.2) + 12.);
        ui.tool(
            r(at, b.y + 17., 26., 26.),
            "copy",
            A::Copy(a.label.clone()),
            &format!("复制{title}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apikit_core::insight::Insight;

    fn sample() -> Response {
        let step = Step {
            name: "lookup_stock".into(),
            kind: "function_call".into(),
            id: "call_test".into(),
            status: "completed".into(),
            input: "{\"sku\": \"A17\"}".into(),
            output: "库存 12 件".into(),
            elapsed_ms: Some(49),
            event_seq: None,
        };
        let decision = Decision {
            protocol: "JSON".into(),
            label: "补货".into(),
            reason: "库存不足".into(),
            action: "[\"核对在途库存\", \"询价\"]".into(),
            confidence: Some(0.89),
            candidates: vec![Candidate {
                label: "补货".into(),
                score: Some(3.75),
            }],
            ..Default::default()
        };
        Response {
            body: "raw payload omitted from preview".into(),
            insight: Some(Insight {
                steps: vec![step; 2],
                decision: Some(decision),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn report_includes_folded_previews_and_never_scales_unbounded_scores() {
        let mut res = sample();
        res.truncated = true;
        let mut panel = Panel::default();
        panel.apply(Action::Toggle(0));
        let steps = panel.text(&res, false);
        assert_eq!(steps.matches("库存 12 件").count(), 2);
        assert!(steps.contains("首次到达  49 ms") && steps.contains(WARNING));
        assert!(!steps.contains("库存不足") && !steps.contains(&res.body));
        let decision = panel.text(&res, true);
        assert!(decision.contains("得分  3.75") && decision.contains("置信度  0.89"));
        assert!(!decision.contains("lookup_stock") && !decision.contains(&res.body));
        assert_eq!(fraction(3.75), None);
        assert_eq!(fraction(-0.2), None);
        assert_eq!(fraction(0.), Some(0.));
        assert_eq!(fraction(1.), Some(1.));
    }

    fn system_one() -> Response {
        let mut res = Response {
            body: serde_json::json!({
                "model": "test",
                "answers": {
                    "stock": {"type":"choice", "choice":"补货", "confidence":0.91,
                        "probabilities":{"补货":0.85,"调拨":0.15}},
                    "risk": {"type":"score", "score":1.608733141, "confidence":0.51,
                        "legend":{"0":"低","1":"中","2":"高"},
                        "probabilities":{"0":0.1,"1":0.191266859,"2":0.708733141}},
                    "urgent": {"type":"noul", "noul":0.628}
                },
                "usage": {"output_tokens":0}
            })
            .to_string(),
            ..Default::default()
        };
        res.insight = apikit_core::insight::inspect(&res);
        res
    }

    #[test]
    fn system_one_keeps_probability_confidence_and_expectation_distinct() {
        let res = system_one();
        let mut panel = Panel::default();
        panel.apply(Action::Candidates(0));
        assert_eq!(panel.answers.open, None);
        assert_eq!(panel.steps.open, Some(0));
        let text = panel.text(&res, true);
        for value in [
            "输出 0",
            "置信度  0.91",
            "概率  0.85",
            "期望分  1.608733141",
            "为真概率  0.628",
        ] {
            assert!(text.contains(value), "{text}");
        }
        assert_eq!(text.matches("置信度").count(), 2);
    }

    #[test]
    fn expanding_a_question_reveals_its_bins_and_long_tools_keep_whole_graphemes() {
        let mut panel = Panel::default();
        let mut render =
            folio_render::Renderer::offscreen(680., 600., 1., WHITE, None, None).unwrap();
        let mut io = Interact::default();
        assert!(render.draw(|f| {
            let clip = f.bounds();
            let mut ui = Ui {
                f,
                io: &mut io,
                clip,
                mouse: (-1., -1.),
            };
            let small = r(0., 0., 680., 145.);
            let res = system_one();
            let mut offset = 0.;
            panel.apply(Action::Candidates(1));
            panel.draw(&mut ui, small, &res, &mut offset, true);
            assert!(offset > 0.);
            assert!(ui.io.hits.rect_of(&A::Copy("0 · 低".into())).is_some());
            panel.draw(&mut ui, clip, &res, &mut offset, true);
            assert_eq!(offset, 0.);
            assert!(ui.io.hits.rect_of(&A::Copy("0.628".into())).is_some());

            let mut res = sample();
            let long = "值👩‍💻é".repeat(320);
            res.insight.as_mut().unwrap().steps[0].input = long.clone();
            offset = f32::MAX;
            panel.draw(&mut ui, small, &res, &mut offset, false);
            assert!(offset > small.h && offset < 10_000.);
            let starts: std::collections::HashSet<_> =
                long.grapheme_indices(true).map(|(idx, _)| idx).collect();
            assert!(
                panel.blocks[0]
                    .lines
                    .iter()
                    .all(|line| starts.contains(&line.start))
            );
        }));
    }

    #[test]
    fn controls_are_clipped_read_only_and_copy_source_not_bullets() {
        let res = sample();
        let d = res.insight.as_ref().unwrap().decision.as_ref().unwrap();
        let mut panel = Panel::default();
        for (dark, w, h) in [(0., 960., 245.), (1., 680., 145.), (1., 400., 98.)] {
            let _theme = crate::theme::enter(dark);
            let mut render =
                folio_render::Renderer::offscreen(w, 620., 1., WHITE, None, None).unwrap();
            let mut io = Interact::default();
            let mut offset = 0.;
            assert!(render.draw(|f| {
                let clip = f.bounds();
                let mut ui = Ui {
                    f,
                    io: &mut io,
                    clip,
                    mouse: (-1., -1.),
                };
                let small = r(0., 2., w, h);
                panel.draw(&mut ui, small, &res, &mut offset, false);
                let hits = std::mem::take(&mut ui.io.hits).into_entries();
                assert!(!hits.is_empty());
                for (bounds, a) in hits {
                    assert_eq!(bounds, bounds.intersect(small));
                    assert!(matches!(
                        a,
                        A::Copy(_) | A::Resp(super::super::Action::Insight(_))
                    ));
                }
                panel.apply(Action::Toggle(1));
                panel.draw(&mut ui, small, &res, &mut offset, false);
                assert!(
                    ui.io
                        .hits
                        .rect_of(&A::Resp(super::super::Action::Insight(Action::Toggle(1))))
                        .is_some()
                );
                assert!(offset.is_finite());
                offset = f32::MAX;
                panel.draw(&mut ui, small, &res, &mut offset, true);
                assert!(offset < 500.);
                panel.draw(&mut ui, clip, &res, &mut offset, true);
                assert_eq!(offset, 0.);
                assert_eq!(ui.clip, clip);
                assert!(
                    panel.blocks[1]
                        .bullets
                        .as_ref()
                        .unwrap()
                        .contains("•  询价")
                );
                assert!(ui.io.hits.rect_of(&A::Copy(d.action.clone())).is_some());
                panel.apply(Action::Toggle(0));
            }));
        }
    }
}
