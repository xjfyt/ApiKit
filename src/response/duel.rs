//! Compare two model answers already received in this workspace. Always
//! borrow the visible tab's peers by identity, never by their display order.
use super::{markdown::Markdown, placeholder, timing};
use crate::ui::*;
use apikit_core::{Response, llm::Output};
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(crate) struct Peer<'a> {
    pub uid: &'a str,
    pub name: &'a str,
    pub res: &'a Response,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    ToggleLink,
    Select(String),
}

fn action(a: Action) -> A {
    A::Resp(super::Action::Duel(a))
}

#[derive(Default)]
pub(super) struct Panel {
    selected: Option<String>,
    docs: [Markdown; 2],
    lanes: [Rect; 2],
    offsets: [f32; 2],
    linked: bool,
}

// A name may have been generated from a URL during import. Do not put a
// signed address or service-provided multi-line data into a menu or report.
fn label<'a>(s: &'a str, fallback: &'static str) -> &'a str {
    let line = s[..s.floor_char_boundary(s.len().min(256))]
        .lines()
        .next()
        .unwrap_or("")
        .trim();
    if line.is_empty()
        || line.contains("://")
        || line.contains('?')
        || line.starts_with('/')
        || line.chars().any(char::is_control)
    {
        fallback
    } else {
        line
    }
}

#[derive(Clone, Copy)]
struct Answer<'a> {
    res: &'a Response,
    model: &'a Output,
}

impl<'a> Answer<'a> {
    fn new(res: &'a Response) -> Option<Self> {
        Some(Self {
            res,
            model: res.llm.as_ref()?,
        })
    }

    fn name(self) -> &'a str {
        label(&self.model.model, "未返回模型名")
    }

    fn protocol(self) -> &'a str {
        label(&self.model.protocol, "模型输出")
    }

    fn incomplete(self) -> bool {
        !self.model.complete || !self.model.error.is_empty() || !self.res.error.is_empty()
    }

    fn mode(self) -> &'static str {
        if self.incomplete() {
            "未完成"
        } else if self.model.streaming {
            "流式"
        } else {
            "非流式"
        }
    }

    fn value(self, metric: Metric) -> Option<u64> {
        match metric {
            Metric::First if self.model.streaming => self.model.first_token_ms,
            Metric::First => None,
            Metric::Elapsed => Some(self.res.elapsed_ms),
            Metric::Input => self.model.input_tokens,
            Metric::Generated => self.model.output_tokens,
            Metric::Total => self.model.total_tokens,
        }
    }

    fn only_total(self) -> bool {
        self.model.total_tokens.is_some()
            && self.model.input_tokens.is_none()
            && self.model.output_tokens.is_none()
    }
}

#[derive(Clone, Copy)]
enum Metric {
    First,
    Elapsed,
    Input,
    Generated,
    Total,
}
use Metric::{Elapsed, First, Generated, Input, Total};

impl Metric {
    fn title(self, compact: bool) -> &'static str {
        match self {
            First => "首 Token",
            Elapsed => "总耗时",
            Input if compact => "输入",
            Generated if compact => "输出",
            Input => "输入 Token",
            Generated => "输出 Token",
            Total => "总 Token",
        }
    }

    fn time(self) -> bool {
        matches!(self, First | Elapsed)
    }

    fn format(self, v: Option<u64>) -> String {
        if self.time() {
            timing::ms(v)
        } else {
            v.map_or_else(|| "—".into(), |n| n.to_string())
        }
    }

    // Timings reported as <1 ms cannot support a precise signed delta.
    fn difference(self, a: Answer<'_>, b: Answer<'_>) -> Option<i128> {
        if a.incomplete() || b.incomplete() {
            return None;
        }
        let (a, b) = (a.value(self)?, b.value(self)?);
        if self.time() && (a == 0 || b == 0) {
            return None;
        }
        Some(i128::from(b) - i128::from(a))
    }
}

impl Panel {
    fn target<'a>(&self, peers: &[Peer<'a>]) -> Option<(Peer<'a>, Answer<'a>)> {
        let mut choices = peers.iter().filter_map(|p| Some((*p, Answer::new(p.res)?)));
        let first = choices.next()?;
        if self.selected.as_deref().is_none_or(|id| id == first.0.uid) {
            return Some(first);
        }
        Some(
            choices
                .find(|(p, _)| Some(p.uid) == self.selected.as_deref())
                .unwrap_or(first),
        )
    }

    pub(super) fn release_layout(&mut self) {
        self.docs = Default::default();
        self.lanes = Default::default();
    }

    pub(super) fn apply(&mut self, a: Action) {
        match a {
            Action::ToggleLink => {
                self.linked = !self.linked;
                if self.linked {
                    self.offsets[1] = self.offsets[0];
                }
            }
            Action::Select(uid) => {
                if self.selected.as_deref() != Some(&uid) {
                    self.selected = Some(uid);
                    self.offsets[1] = if self.linked { self.offsets[0] } else { 0. };
                    self.docs[1] = Markdown::default();
                }
            }
        }
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, _dx: f32, dy: f32) -> bool {
        let Some(side) = self.lanes.iter().position(|b| b.contains(x, y)) else {
            return false;
        };
        if self.linked {
            // The shorter answer may already have reached its last line.
            // Continue from the longer one's position when changing direction.
            let current = self.offsets[0].max(self.offsets[1]);
            self.offsets = [(current + dy).max(0.); 2];
        } else {
            self.offsets[side] = (self.offsets[side] + dy).max(0.);
        }
        true
    }

    // Materialize the two bodies only on an explicit copy/search. Never copy
    // the raw response, request, tool arguments, or hidden reasoning.
    pub(super) fn text(&self, res: &Response, peers: &[Peer<'_>]) -> String {
        let (Some(a), Some((peer, b))) = (Answer::new(res), self.target(peers)) else {
            return String::new();
        };
        let mut report = String::new();
        for (side, name, source) in [("A", "当前响应", a), ("B", label(peer.name, "对照响应"), b)]
        {
            let _ = writeln!(
                report,
                "{side} · {name}    {}    {} · {}",
                source.name(),
                source.protocol(),
                source.mode()
            );
        }
        report.push_str("\n指标\tA\tB\tB − A\n");
        for metric in [First, Elapsed, Input, Generated, Total] {
            let delta = metric.difference(a, b).map_or_else(
                || "—".to_owned(),
                |n| format!("{n:+}{}", if metric.time() { " ms" } else { "" }),
            );
            let _ = writeln!(
                report,
                "{}\t{}\t{}\t{}",
                metric.title(false),
                metric.format(a.value(metric)),
                metric.format(b.value(metric)),
                delta
            );
        }
        let _ = write!(
            report,
            "\nA · 正文\n{}\n\nB · 正文\n{}",
            a.model.text, b.model.text
        );
        report
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        res: &Response,
        peers: &[Peer<'_>],
    ) {
        self.lanes = Default::default();
        let (Some(a), Some((peer, b))) = (Answer::new(res), self.target(peers)) else {
            self.release_layout();
            self.selected = None;
            placeholder(
                ui,
                area,
                "在另一个标签发送模型请求后，即可并排查看",
                "layers",
            );
            return;
        };
        if area.w < 200. || area.h <= 0. {
            return;
        }
        if self.selected.as_deref() != Some(peer.uid) {
            self.apply(Action::Select(peer.uid.to_owned()));
        }
        let old = ui.clip;
        ui.clip = old.intersect(area);
        let center = (area.x + area.w * 0.5).round();
        ui.fill(r(center, area.y + 6., 1., (area.h - 10.).max(0.)), LINE, 0.);
        let pad = if area.w >= 680. { 12. } else { 7. };
        let width = (area.w * 0.5).floor() - pad * 2.;
        let metrics: &[Metric] = if a.only_total() || b.only_total() {
            &[First, Elapsed, Total]
        } else {
            &[First, Elapsed, Input, Generated]
        };
        let cell = width / metrics.len() as f32;
        let stacked = metrics.iter().any(|&m| {
            let Some(diff) = m.difference(a, b).filter(|d| *d != 0) else {
                return false;
            };
            cell < 98.
                || ui.width(&m.format(b.value(m)), 13.1) + ui.width(&format!("{diff:+}"), 11.) + 22.
                    > cell
        });
        for (i, answer) in [a, b].into_iter().enumerate() {
            let x = if i == 0 { area.x + pad } else { center + pad };
            let bar = r(x, area.y + 4., width, 30.);
            let control = if i == 0 {
                link(ui, bar, self.linked)
            } else {
                selector(ui, bar, peer, peers)
            };
            title(ui, r(x, bar.y, control.x - x - 4., bar.h), i, answer);
            let height = if stacked { 63. } else { 48. };
            let tile = r(x, bar.bottom() + 4., width, height);
            let base = (i == 1).then_some(a);
            metrics_row(ui, tile, answer, base, metrics, stacked);
            let top = tile.bottom() + 5.;
            let body = r(x, top, width, (area.bottom() - top).max(0.));
            self.lanes[i] = body.intersect(ui.clip);
            if answer.model.text.is_empty() {
                self.offsets[i] = 0.;
                self.docs[i] = Markdown::default();
                placeholder(ui, body, "该响应没有正文", "file");
            } else {
                self.docs[i].draw(ui, body, &answer.model.text, &mut self.offsets[i], false);
            }
        }
        ui.clip = old;
    }
}

fn link(ui: &mut Ui<'_, '_>, bar: Rect, on: bool) -> Rect {
    let wide = bar.w > 265.;
    let w = if wide { 84. } else { 28. };
    let b = r(bar.right() - w, bar.y + 2., w, 26.);
    let hot = ui.hover(b);
    if hot || on {
        ui.fill(b, PALE, 8.);
    }
    let c = if hot || on { ACCENT } else { MUTED };
    ui.icon(r(b.x + 6., b.y + 6., 14., 14.), "link", c);
    if wide {
        ui.text(r(b.x + 26., b.y, 56., 26.), "联动滚动", 12., c, on);
    }
    ui.hit(b, action(Action::ToggleLink));
    if hot {
        ui.io.hint = if on {
            "关闭联动，分别滚动两栏"
        } else {
            "让两栏一起滚动"
        }
        .into();
    }
    b
}

fn selector(ui: &mut Ui<'_, '_>, bar: Rect, peer: Peer<'_>, peers: &[Peer<'_>]) -> Rect {
    let w = (bar.w * 0.42).clamp(66., 186.);
    let b = r(bar.right() - w, bar.y + 2., w, 26.);
    let name = label(peer.name, "对照响应");
    let hot = ui.hover(b);
    ui.fill(b, if hot { PALE } else { Color::hex(0xf5f6fb) }, 8.);
    ui.border(b, LINE.alpha(0.75), 8.);
    let shown = folio_cpui::truncate_middle(name, w - 33., |s| ui.width(s, 12.3));
    let tone = if hot { ACCENT } else { INK };
    ui.text(r(b.x + 9., b.y, b.w - 30., 26.), &shown, 12.3, tone, false);
    ui.icon(r(b.right() - 20., b.y + 6., 14., 14.), "down", tone);
    if hot {
        ui.io.hint = format!("选择另一个已接收的模型响应    ·    {name}");
    }
    let choices = peers
        .iter()
        .filter_map(|p| Some((p, Answer::new(p.res)?)))
        .enumerate()
        .map(|(i, (p, m))| {
            let marker = if p.uid == peer.uid { "✓" } else { " " };
            (
                format!(
                    "{marker}  {}   {}  ·  {}  ·  {}",
                    i + 1,
                    label(p.name, "对照响应"),
                    m.name(),
                    m.mode()
                ),
                action(Action::Select(p.uid.to_owned())),
            )
        })
        .collect();
    ui.hit(b, A::Select(choices));
    b
}

fn title(ui: &mut Ui<'_, '_>, area: Rect, side: usize, m: Answer<'_>) {
    let badge = r(area.x, area.y + 5., 20., 20.);
    let tone = if side == 0 { ACCENT } else { BLUE };
    ui.fill(badge, tone.alpha(0.11), 6.);
    ui.center(badge, if side == 0 { "A" } else { "B" }, 12.1, tone, true);
    let x = badge.right() + 7.;
    let left = (area.right() - x).max(0.);
    let tag = m.protocol();
    let title = m.name();
    let more = if m.incomplete() { m.mode() } else { tag };
    let more_w = ui.width(more, 11.7).ceil() + 2.;
    let show = m.incomplete() || left > ui.width(title, 13.) + more_w + 16.;
    let w = (left - if show { more_w + 10. } else { 0. }).max(0.);
    let name = folio_cpui::truncate_middle(title, w - 3., |s| ui.width(s, 13.));
    ui.text(r(x, area.y, w, area.h), &name, 13., INK, true);
    if show {
        let at = x + ui.width(&name, 13.).min(w) + 10.;
        ui.text(
            r(at, area.y, more_w, area.h),
            more,
            11.7,
            if m.incomplete() { RED } else { MUTED },
            false,
        );
    }
    if ui.hover(area) {
        ui.io.hint = format!(
            "{}    ·    {title}    ·    {tag}    ·    {}",
            if side == 0 {
                "当前响应"
            } else {
                "对照响应"
            },
            m.mode()
        );
    }
}

fn metrics_row(
    ui: &mut Ui<'_, '_>,
    b: Rect,
    answer: Answer<'_>,
    base: Option<Answer<'_>>,
    metrics: &[Metric],
    stacked: bool,
) {
    ui.gradient(b, 10., Color::hex(0xf3f6ff), Color::hex(0xf6f7fc), 110.);
    ui.border(b, LINE.alpha(0.65), 10.);
    let w = b.w / metrics.len() as f32;
    let legend = stacked && base.is_none();
    if legend {
        ui.center(
            r(b.x, b.y + 41., b.w, 18.),
            "右栏差值 = B − A",
            11.,
            MUTED,
            false,
        );
    }
    for (i, &metric) in metrics.iter().enumerate() {
        let cell = r(b.x + w * i as f32, b.y, w, b.h);
        if i > 0 {
            let h = if legend { 30. } else { cell.h - 18. };
            ui.fill(r(cell.x.round(), cell.y + 9., 1., h), LINE, 0.);
        }
        let title = metric.title(w < 89.);
        let title_size = if w < 55. { 10.8 } else { 11.5 };
        ui.center(
            r(cell.x, cell.y + 3., w, 18.),
            title,
            title_size,
            MUTED,
            false,
        );
        let value = metric.format(answer.value(metric));
        let delta = base.and_then(|a| metric.difference(a, answer));
        let body = r(cell.x + 2., cell.y + 20., w - 4., 23.);
        let extra = delta.filter(|d| *d != 0).map(|d| {
            let s = format!("{d:+}");
            let tint = if !metric.time() {
                BLUE
            } else if d < 0 {
                GREEN
            } else {
                Color::hex(0xb46113)
            };
            (s, tint)
        });
        let size = if w < 55. {
            11.5
        } else if w < 88. {
            12.1
        } else {
            13.1
        };
        if let Some((diff, c)) = extra.as_ref().filter(|_| !stacked) {
            let vw = ui.width(&value, size).ceil() + 3.;
            let dw = ui.width(diff, 11.).ceil() + 8.;
            let x = body.x + (body.w - vw - dw - 4.) * 0.5;
            ui.center(r(x, body.y, vw, body.h), &value, size, INK, true);
            let pill = r(x + vw + 4., body.y + 3., dw, 17.);
            ui.fill(pill, c.alpha(0.09), 5.);
            ui.center(pill, diff, 11., *c, true);
        } else {
            number(ui, body, &value, size, INK);
            if stacked && delta.is_some() {
                let (diff, c) = extra.unwrap_or_else(|| ("相同".into(), MUTED));
                let row = r(body.x, body.bottom() - 2., body.w, 18.);
                number(ui, row, &diff, 11., c);
            }
        }
        if ui.hover(cell) {
            let name = metric.title(false);
            let unit = if metric.time() { " ms" } else { " Token" };
            let missing = match metric {
                First if !answer.model.streaming => "非流式不测量首 Token",
                First => "没有可见正文增量",
                _ => "服务端未上报",
            };
            ui.io.hint = if answer.value(metric).is_none() {
                format!("{name}    ·    {missing}")
            } else if let Some(d) = delta {
                format!("{name}    {value}    ·    B − A    {d:+}{unit}")
            } else {
                format!("{name}    {value}")
            };
        }
    }
}

fn number(ui: &mut Ui<'_, '_>, area: Rect, text: &str, size: f32, c: Color) {
    if ui.width(text, size) + 1. <= area.w {
        ui.center(area, text, size, c, true);
        return;
    }
    let tight = text.replace(' ', "");
    let size = (size * (area.w - 1.) / ui.width(&tight, size).max(1.)).clamp(10., size);
    let shown = folio_cpui::truncate_end(&tight, area.w - 1., |s| ui.width(s, size));
    ui.center(area, &shown, size, c, true);
}

#[cfg(test)]
mod tests;
