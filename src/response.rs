//! Response tabs share a bounded, lazily materialized document. Scrolling and
//! hover never reparse the full response and only lay out visible lines.
mod bar;
pub(crate) mod budget;
mod duel;
mod reader;
mod replay;
pub use duel::Action as DuelAction;
pub(crate) use duel::Peer;
pub use reader::Action as ReadAction;
pub use replay::Action as ReplayAction;
mod compare;
mod document;
mod events;
mod insight;
pub(crate) mod markdown;
pub(crate) mod media;
mod model;
mod paint;
mod timing;

use crate::ui::*;
use apikit_core::{Request, Response};
use document::Document;
pub use events::Action as EventAction;
pub use insight::Action as InsightAction;
pub use media::Action as MediaAction;
use std::sync::Arc;

/// Prepared off the window and socket threads. Neither the decoded image nor
/// the trace belongs to the session, exported request, history or MCP payload.
#[derive(Default)]
pub(crate) struct Received {
    pub res: Response,
    media: Option<Arc<media::Media>>,
}

impl Received {
    pub fn prepare(mut res: Response, previous: Option<&mut PreviewCache>) -> Self {
        res.insight = apikit_core::insight::inspect(&res);
        let media = if let Some(cache) = previous {
            if media::changed(&res, cache.total) {
                cache.media = media::prepare(&res).map(Arc::new);
            }
            cache.total = res.stream.total;
            cache.media.clone()
        } else {
            media::prepare(&res).map(Arc::new)
        };
        budget::compact(&mut res);
        Self { res, media }
    }
}

#[derive(Default)]
pub(crate) struct PreviewCache {
    total: usize,
    media: Option<Arc<media::Media>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Pretty,
    Raw,
    Headers,
    Cookies,
    Actual,
    Checks,
    Model,
    Events,
    Agent,
    Decision,
    Media,
    Timing,
    Compare,
    Replay,
    Duel,
}

#[derive(Default)]
pub struct Viewer {
    reader: reader::Reader,
    replay: replay::Replay,
    duel: duel::Panel,
    touched: Option<std::time::Instant>,
    pub offset: f32,
    pub horizontal: f32,
    pub search: bool,
    pub details: bool,
    pub find: String,
    pub page: Page,
    document: Option<Document>,
    revealed: bool,
    selected: Option<usize>,
    current: usize,
    jump: bool,
    baseline: Option<compare::Baseline>,
    comparison: compare::Compare,
    markdown: markdown::Markdown,
    section: Section,
    detached: bool,
    manual_page: bool,
    events: events::Events,
    insights: insight::Panel,
    media_view: media::Panel,
    media: Option<Arc<media::Media>>,
    split_off: bool,
    split_ratio: Option<f32>,
    agent_scroll: Option<f32>,
    prefer_code: bool,
    started: Option<std::time::Instant>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Answer,
    Source,
    Reasoning,
    Tools,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Read(ReadAction),
    Replay(ReplayAction),
    Duel(DuelAction),
    Tab(Page),
    Section(Section),
    Split,
    Locate(usize),
    Events(EventAction),
    Insight(InsightAction),
    Media(MediaAction),
    OpenUrl(String),
    Follow,
    Top,
    Details,
    Search,
    Move(bool),
    Reveal,
    Hover(usize),
    Copy,
    Save,
}

impl Viewer {
    pub fn begin(&mut self, previous: Option<&Response>, draft: bool) {
        // Retain at most one bounded comparison, only in this tab and in RAM.
        let baseline = previous
            .and_then(compare::Baseline::capture)
            .or_else(|| self.baseline.take());
        *self = Self {
            baseline,
            split_off: self.split_off,
            split_ratio: self.split_ratio,
            prefer_code: draft || self.page == Page::Actual,
            started: Some(std::time::Instant::now()),
            ..Self::default()
        };
    }

    pub fn accept(&mut self, received: Received, finished: bool) -> Response {
        self.media = received.media;
        self.receive(&received.res, finished);
        received.res
    }

    pub fn receive(&mut self, res: &Response, finished: bool) {
        self.reader = Default::default();
        if finished {
            self.started = None;
        }
        let info = res.insight.as_ref();
        let agent = info.is_some_and(|i| !i.steps.is_empty());
        let decision = info.is_some_and(|i| i.decision.is_some());
        let auto = if self.media.is_some() {
            Page::Media
        } else if decision {
            Page::Decision
        } else if agent && res.llm.as_ref().is_none_or(|m| m.text.is_empty()) {
            Page::Agent
        } else if res.llm.is_some() {
            Page::Model
        } else if !res.stream.is_empty() {
            Page::Events
        } else if finished && self.prefer_code {
            Page::Actual
        } else {
            Page::Pretty
        };
        let unavailable = match self.page {
            Page::Model => res.llm.is_none(),
            Page::Agent => !agent,
            Page::Decision => !decision,
            Page::Media => self.media.is_none(),
            Page::Events => res.stream.is_empty(),
            Page::Pretty => !res.stream.is_empty(),
            _ => false,
        };
        if self.page != auto && (!self.manual_page || unavailable) {
            self.manual_page = false;
            self.page = auto;
            self.search = false;
            self.find.clear();
            self.invalidate();
        }
        // Preserve the scroll position and tab chosen during streaming.
        self.document = None;
        self.selected = None;
        if finished
            && self.page == Page::Model
            && self.section == Section::Answer
            && let Some(m) = &res.llm
            && m.text.is_empty()
        {
            if !m.tools.is_empty() {
                self.section = Section::Tools;
            } else if !m.reasoning.is_empty() {
                self.section = Section::Reasoning;
            }
        }
    }

    pub fn resize_events(&mut self, area: Rect, x: f32) {
        self.split_ratio = Some(((x - area.x) / area.w.max(1.)).clamp(0., 1.));
    }

    pub fn pause_replay(&mut self) {
        self.replay.pause();
        if self.page == Page::Duel {
            self.document = None;
        }
    }

    pub fn peers_changed(&mut self) {
        self.duel.release_layout();
        if self.page == Page::Duel {
            self.invalidate();
        }
    }

    pub fn seek_replay(&mut self, x: f32) {
        self.replay.seek(x);
    }

    pub fn duel_text(&self, res: &Response, peers: &[Peer<'_>]) -> String {
        self.duel.text(res, peers)
    }

    pub fn events_wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        if self.search {
            return false;
        }
        match self.page {
            Page::Duel => self.duel.wheel(x, y, dx, dy),
            Page::Replay => self.replay.wheel(x, y, dx, dy),
            Page::Events | Page::Model if self.page == Page::Events || !self.split_off => {
                self.events.wheel(x, y, dx, dy)
            }
            _ => false,
        }
    }

    pub fn scroll(&mut self, dx: f32, dy: f32) {
        if dy < 0. && self.page == Page::Model {
            self.detached = true;
        }
        self.offset += dy;
        self.horizontal += dx;
    }

    pub fn waiting_ms(&self) -> u64 {
        self.started.map_or(0, |at| at.elapsed().as_millis() as u64)
    }

    fn invalidate(&mut self) {
        self.reader = Default::default();
        self.document = None;
        self.current = 0;
        self.selected = None;
        self.offset = 0.;
        self.horizontal = 0.;
    }

    fn change_match(&mut self, forward: bool) {
        let n = self.document.as_ref().map_or(0, |d| d.matches.len());
        if n != 0 {
            self.current = if forward {
                (self.current + 1) % n
            } else {
                (self.current + n - 1) % n
            };
            self.jump = true;
        }
    }
}

fn save(resp: Option<&Response>, req: &Request) -> Result<(), String> {
    let data = match resp {
        Some(res) if !res.bytes.is_empty() => res.bytes.as_slice(),
        Some(res) => res.body.as_bytes(),
        None => req.example.as_bytes(),
    };
    if data.is_empty() {
        return Err("没有可保存的响应正文".into());
    }
    let ext = if resp.is_some_and(|r| r.truncated) {
        "part"
    } else if resp.is_some_and(|r| {
        r.headers
            .iter()
            .any(|h| h.key.eq_ignore_ascii_case("content-type") && h.value.contains("json"))
    }) || (resp.is_none() && req.example.trim_start().starts_with(['{', '[']))
    {
        "json"
    } else if std::str::from_utf8(data).is_ok() {
        "txt"
    } else {
        "bin"
    };
    let Some(path) = rfd::FileDialog::new()
        .set_title("另存响应正文")
        .set_file_name(format!("response.{ext}"))
        .save_file()
    else {
        return Ok(());
    };
    std::fs::write(path, data).map_err(|err| format!("保存响应失败，{err}"))
}

/// All side effects are initiated by explicit button clicks.
pub fn apply(
    action: Action,
    viewer: &mut Viewer,
    resp: Option<&Response>,
    req: &mut Request,
) -> Result<(), String> {
    match action {
        Action::Read(action) => viewer.read_action(
            action,
            resp.map_or(req.example.as_str(), |r| r.body.as_str()),
        )?,
        Action::Replay(a) => {
            viewer.replay.apply(a, resp.ok_or("未收到响应")?);
            viewer.document = None;
        }
        Action::Duel(a) => {
            viewer.duel.apply(a);
            viewer.document = None;
        }
        Action::Locate(seq) => {
            let event = resp
                .and_then(|r| r.stream.events.iter().find(|e| e.seq == seq))
                .ok_or("该事件已超出保留范围")?;
            viewer.manual_page = true;
            viewer.agent_scroll = Some(viewer.offset);
            viewer.page = Page::Events;
            viewer.search = false;
            viewer.find.clear();
            viewer.invalidate();
            viewer.events.apply(EventAction::Open(event.clone()));
        }
        Action::Tab(page) => {
            viewer.manual_page = true;
            if viewer.page != page {
                viewer.pause_replay();
                viewer.page = page;
                viewer.search = false;
                viewer.find.clear();
                viewer.revealed = false;
                viewer.invalidate();
                if let Some(offset) = viewer.agent_scroll.take()
                    && page == Page::Agent
                {
                    viewer.offset = offset;
                    viewer.events.apply(EventAction::Close);
                }
            }
        }
        Action::Section(section) => {
            viewer.manual_page = true;
            viewer.section = section;
            viewer.search = false;
            viewer.find.clear();
            viewer.detached = false;
            viewer.invalidate();
        }
        Action::Split => {
            viewer.manual_page = true;
            viewer.split_off = !viewer.split_off;
        }
        Action::Insight(a) => {
            viewer.manual_page = true;
            viewer.insights.apply(a);
        }
        Action::Media(a) => {
            viewer.manual_page = true;
            viewer.media_view.apply(
                a,
                resp.ok_or("未收到响应")?,
                viewer.media.as_deref().ok_or("暂无可预览的媒体")?,
            )?;
        }
        Action::OpenUrl(_) => return Err("请在工作区打开链接".into()),
        Action::Follow => {
            viewer.detached = !viewer.detached;
        }
        Action::Top => {
            viewer.offset = 0.;
            viewer.detached = true;
        }
        Action::Details => {
            if viewer.search {
                viewer.search = false;
                viewer.find.clear();
                viewer.details = false;
            } else {
                viewer.details = !viewer.details;
            }
        }
        Action::Reveal => {
            viewer.revealed = !viewer.revealed;
            viewer.invalidate();
        }
        Action::Search => {
            viewer.pause_replay();
            viewer.manual_page = true;
            viewer.search = !viewer.search;
            if matches!(
                viewer.page,
                Page::Model
                    | Page::Replay
                    | Page::Duel
                    | Page::Events
                    | Page::Agent
                    | Page::Decision
                    | Page::Media
            ) {
                viewer.invalidate();
            }
            if !viewer.search {
                viewer.find.clear();
                viewer.current = 0;
            }
        }
        Action::Move(next) => viewer.change_match(next),
        Action::Hover(n) => {
            viewer.selected = if viewer.selected == Some(n) {
                None
            } else {
                Some(n)
            }
        }
        Action::Copy | Action::Events(EventAction::Copy) => {
            let summary;
            let text = match (viewer.page, resp) {
                (_, Some(res)) if action == Action::Events(EventAction::Copy) => {
                    summary = viewer.events.text(res);
                    &summary
                }
                (
                    Page::Events | Page::Agent | Page::Decision | Page::Media | Page::Replay,
                    Some(res),
                ) => {
                    summary = viewer.summary(res);
                    &summary
                }
                (Page::Model, Some(res)) => model::source(res, viewer.section),
                (Page::Timing, Some(res)) => {
                    summary = timing::text(res);
                    &summary
                }
                (Page::Compare, _) => viewer.comparison.text(),
                _ => &viewer.document.as_ref().ok_or("暂无可复制的内容")?.text,
            };
            if text.is_empty() {
                return Err("当前视图为空".into());
            }
            arboard::Clipboard::new()
                .and_then(|mut cb| cb.set_text(text))
                .map_err(|_| "暂时无法写入剪贴板")?;
        }
        Action::Events(a) => {
            viewer.manual_page = true;
            if matches!(a, EventAction::Close)
                && let Some(offset) = viewer.agent_scroll.take()
                && resp
                    .and_then(|r| r.insight.as_ref())
                    .is_some_and(|v| !v.steps.is_empty())
            {
                viewer.page = Page::Agent;
                viewer.invalidate();
                viewer.offset = offset;
            }
            viewer.events.apply(a);
        }
        Action::Save => save(resp, req)?,
    }
    Ok(())
}

impl Viewer {
    fn summary(&self, res: &Response) -> String {
        match self.page {
            Page::Replay => self.replay.text(res),
            Page::Events => self.events.text(res),
            Page::Agent | Page::Decision => self.insights.text(res, self.page == Page::Decision),
            Page::Media => self
                .media
                .as_ref()
                .map_or_else(String::new, |m| self.media_view.text(m)),
            _ => String::new(),
        }
    }
}

fn bytes(size: usize) -> String {
    if size >= 1_048_576 {
        format!("{:.2} MiB", size as f64 / 1_048_576.)
    } else if size >= 1024 {
        format!("{:.1} KiB", size as f64 / 1024.)
    } else {
        format!("{size} B")
    }
}

fn status(n: u16) -> String {
    match hyper::StatusCode::from_u16(n)
        .ok()
        .and_then(|s| s.canonical_reason())
    {
        Some(reason) => format!("{n} {reason}"),
        None => n.to_string(),
    }
}

fn searchbar(ui: &mut Ui<'_, '_>, area: Rect, viewer: &Viewer) {
    let bar = area.inset(16., 4.);
    ui.fill(bar, Color::hex(0xf5f6fb), 10.);
    ui.icon(r(bar.x + 10., bar.y + 7., 16., 16.), "search", MUTED);
    ui.input(
        r(bar.x + 28., bar.y, bar.w - 207., bar.h),
        F::Find,
        &viewer.find,
        "查找当前视图",
        false,
        false,
    );
    let count = viewer.document.as_ref().map_or(0, |d| d.matches.len());
    if !viewer.find.is_empty() {
        let label = if count == 0 {
            "无结果".into()
        } else if count == document::MAX_MATCHES {
            format!("{}/{}+", viewer.current + 1, count)
        } else {
            format!("{} / {count}", viewer.current + 1)
        };
        ui.center(
            r(bar.right() - 175., bar.y, 84., bar.h),
            &label,
            12.,
            MUTED,
            false,
        );
    }
    for (n, (icon, act, tip)) in [
        ("up", Action::Move(false), "上一个"),
        ("down", Action::Move(true), "下一个"),
        ("close", Action::Search, "关闭查找"),
    ]
    .into_iter()
    .enumerate()
    {
        ui.tool(
            r(bar.right() - 91. + n as f32 * 30., bar.y + 1., 28., 28.),
            icon,
            A::Resp(act),
            tip,
        );
    }
}

fn placeholder(ui: &mut Ui<'_, '_>, area: Rect, label: &str, icon: &str) {
    if area.h < 10. {
        return;
    }
    let center = area.y + area.h * 0.46;
    let show_icon = area.h > 90.;
    if show_icon {
        let x = area.x + area.w / 2.;
        ui.fill(r(x - 22., center - 32., 44., 44.), PALE.alpha(0.68), 16.);
        ui.icon(r(x - 11., center - 21., 22., 22.), icon, ACCENT);
    }
    ui.center(
        r(
            area.x + 8.,
            if show_icon {
                center + 21.
            } else {
                center - 12.
            },
            area.w - 16.,
            24.,
        ),
        label,
        13.,
        MUTED,
        false,
    );
}

/// The caller supplies a fresh viewer when replacing the response.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    viewer: &mut Viewer,
    resp: Option<&Response>,
    req: &Request,
    running: bool,
    sent: Option<&mut crate::snippets::State>,
    peers: &[Peer<'_>],
) {
    let clip = ui.clip;
    viewer.reader.hide();
    viewer.events.hide();
    if viewer.page == Page::Duel && peers.is_empty() {
        viewer.duel.release_layout();
        viewer.page = if resp.is_some_and(|r| r.llm.is_some()) {
            Page::Model
        } else {
            Page::Raw
        };
        viewer.search = false;
        viewer.find.clear();
        viewer.invalidate();
    }
    ui.clip = clip.intersect(area);
    let mut y = bar::draw(ui, area, viewer, resp, req, running, !peers.is_empty());
    if resp.is_none() && (running || req.example.is_empty()) {
        let body = r(area.x, y, area.w, area.bottom() - y);
        if running {
            placeholder(ui, body, "正在等待响应…", "clock");
        } else {
            placeholder(ui, body, "点击「发送」查看返回结果", "send");
        }
        ui.clip = clip;
        return;
    }
    y += 6. * (1. - ui.io.motion.show(crate::motion::Part::Response));
    let below = |top: f32| {
        r(
            area.x + 5.,
            top,
            area.w - 10.,
            (area.bottom() - top - 4.).max(0.),
        )
    };
    let mut area = area;
    if let Some(res) = resp {
        match viewer.page {
            Page::Duel if !viewer.search => {
                viewer.duel.draw(ui, below(y), res, peers);
                ui.clip = clip;
                return;
            }
            Page::Replay if !viewer.search => {
                viewer.replay.draw(ui, below(y), res, &mut viewer.offset);
                ui.clip = clip;
                return;
            }
            Page::Events if !viewer.search => {
                viewer.events.draw(ui, below(y), res, running, false);
                ui.clip = clip;
                return;
            }
            Page::Decision | Page::Agent if !viewer.search => {
                viewer.insights.draw(
                    ui,
                    below(y),
                    res,
                    &mut viewer.offset,
                    viewer.page == Page::Decision,
                );
                ui.clip = clip;
                return;
            }
            Page::Media
                if !viewer.search
                    && let Some(media) = &viewer.media =>
            {
                viewer
                    .media_view
                    .draw(ui, below(y), res, media, &mut viewer.offset);
                ui.clip = clip;
                return;
            }
            Page::Model if res.llm.is_some() => {
                y = model::header(ui, below(y), viewer, res, running);
                let blend = ui
                    .slide(
                        "stream-reveal",
                        r(if viewer.split_off { 0. } else { 1. }, 0., 0., 0.),
                    )
                    .x;
                if !viewer.search && blend > 0. && !res.stream.is_empty() {
                    let pad = area.w.min(600.) * 0.46;
                    let min_right = (area.w * 0.5).min(312.);
                    let left = (area.w * viewer.split_ratio.unwrap_or(0.59))
                        .clamp(pad, area.w - min_right)
                        .round();
                    let x = area.right() - ((area.w - left) * blend).round();
                    let h = (area.bottom() - y - 4.).max(0.);
                    let side = r(x + 4., y, (area.w - left - 10.).max(0.), h);
                    if blend < 1. {
                        ui.layer(side.intersect(ui.clip), blend, |u| {
                            viewer.events.draw(u, side, res, running, true)
                        });
                    } else {
                        viewer.events.draw(ui, side, res, running, true);
                    }
                    let grip = r(x - 4., y, 8., h);
                    let hot = ui.hover(grip) || ui.io.pressed == Some(A::ResizeEvents);
                    ui.fill(
                        r(x, y, 1., h),
                        if hot { ACCENT.alpha(0.55) } else { LINE },
                        0.,
                    );
                    ui.fill(
                        r(x - 1., y + (h - 28.) * 0.5, 3., 28.),
                        if hot { ACCENT } else { SOFT.alpha(0.5) },
                        1.5,
                    );
                    ui.hit(grip, A::ResizeEvents);
                    if hot {
                        ui.io.hint = "拖动调整正文与 SSE 的宽度".into();
                    }
                    area.w = x - area.x;
                    ui.clip = ui.clip.intersect(area);
                }
                if !viewer.search && matches!(viewer.section, Section::Answer | Section::Reasoning)
                {
                    let body = r(
                        area.x + 18.,
                        y,
                        area.w - 32.,
                        (area.bottom() - y - 4.).max(0.),
                    );
                    model::draw(ui, body, viewer, res, running);
                    ui.clip = clip;
                    return;
                }
            }
            Page::Timing if !viewer.search => {
                timing::draw(ui, below(y), res, &mut viewer.offset, running);
                ui.clip = clip;
                return;
            }
            Page::Compare
                if !viewer.search
                    && let Some(base) = &viewer.baseline =>
            {
                viewer
                    .comparison
                    .draw(ui, below(y), base, res, &mut viewer.offset);
                ui.clip = clip;
                return;
            }
            _ => {}
        }
    }
    if viewer.document.is_none() {
        viewer.document = Some(match (viewer.page, resp) {
            (Page::Duel, Some(res)) => Document::plain(&viewer.duel_text(res, peers)),
            (
                Page::Events | Page::Decision | Page::Agent | Page::Media | Page::Replay,
                Some(res),
            ) => Document::plain(&viewer.summary(res)),
            (Page::Model, Some(res)) => Document::plain(model::source(res, viewer.section)),
            (Page::Timing, Some(res)) => Document::plain(&timing::text(res)),
            (Page::Compare, _) => Document::plain(viewer.comparison.text()),
            _ => Document::new(viewer.page, resp, req, viewer.revealed),
        });
    }
    if let Some(doc) = viewer.document.as_mut()
        && doc.search(if viewer.search { &viewer.find } else { "" })
    {
        viewer.current = 0;
        viewer.jump = true;
    }
    if viewer.search {
        searchbar(ui, r(area.x, y, area.w, 38.), viewer);
        y += 38.;
    }
    if viewer.page == Page::Actual
        && let Some(state) = sent
    {
        let bounds = r(
            area.x + 15.,
            y + 2.,
            area.w - 30.,
            (area.bottom() - y - 10.).max(0.),
        );
        actual(ui, bounds, viewer, state);
        ui.clip = clip;
        return;
    }
    let doc = viewer.document.as_ref().expect("initialized document");
    let error = resp.filter(|v| !v.error.is_empty() && viewer.page != Page::Model);
    let notice = error.map_or(doc.notice, |v| v.error.as_str());
    if !notice.is_empty() {
        let tone = if error.is_some() { RED } else { MUTED };
        let b = r(area.x + 16., y + 6., area.w - 32., 26.);
        ui.fill(b, tone.alpha(0.065), 8.);
        ui.icon(
            r(b.x + 8., b.y + 6., 14., 14.),
            if error.is_some() { "alert" } else { "info" },
            tone,
        );
        ui.text(r(b.x + 30., b.y, b.w - 36., b.h), notice, 12.5, tone, false);
        y += 35.;
    }
    let body = r(
        area.x + 6.,
        y + 7.,
        area.w - 12.,
        (area.bottom() - y - 13.).max(0.),
    );
    if doc.lines.is_empty() {
        let msg = match viewer.page {
            Page::Headers => "没有响应头",
            Page::Cookies => "没有收到 Set-Cookie",
            Page::Actual => "尚无实际请求记录",
            Page::Checks => "在「后置操作」中添加断言后重新发送",
            _ => "响应正文为空",
        };
        if error.is_none() {
            placeholder(ui, body, msg, "file");
        }
    } else {
        if running && viewer.page == Page::Model && !viewer.detached && !viewer.search {
            viewer.offset = f32::MAX;
        }
        paint::rows(ui, body, viewer);
    }
    ui.clip = clip;
}

#[cfg(test)]
mod tests;

// The summary and the code are both projections of the previous send. Keep
// them together without forcing the user to leave the editor or open a sheet.
fn actual(
    ui: &mut Ui<'_, '_>,
    bounds: Rect,
    viewer: &mut Viewer,
    state: &mut crate::snippets::State,
) {
    let opened = viewer.details || viewer.search;
    let old = ui.clip;
    ui.clip = old.intersect(bounds);
    let y = bounds.y;
    let title = r(bounds.x + 3., y, 78., 36.);
    ui.text(title, "请求代码", 14., INK, true);
    let disclosure = r(bounds.right() - 92., y + 3., 91., 29.);
    let hot = ui.hover(disclosure);
    if hot {
        ui.fill(disclosure, PALE, 8.);
    }
    let tint = if hot || opened { ACCENT } else { MUTED };
    ui.text(
        r(disclosure.x + 8., disclosure.y, 58., disclosure.h),
        "请求详情",
        12.5,
        tint,
        false,
    );
    ui.icon(
        r(disclosure.right() - 22., disclosure.y + 7., 15., 15.),
        if opened { "up" } else { "down" },
        tint,
    );
    ui.hit(disclosure, A::Resp(Action::Details));
    let doc = viewer.document.as_ref().expect("request summary");
    let message = doc.text.lines().next().unwrap_or("未收到请求记录");
    let text = message
        .split_at(message.floor_char_boundary(512.min(message.len())))
        .0;
    let box_rect = r(
        title.right(),
        y + 1.,
        disclosure.x - title.right() - 8.,
        34.,
    );
    let val = folio_cpui::truncate_middle(text, box_rect.w - 24., |s| ui.width(s, 12.));
    ui.icon(r(box_rect.x, box_rect.y + 10., 14., 14.), "lock", SOFT);
    ui.text(
        r(box_rect.x + 20., box_rect.y, box_rect.w - 20., box_rect.h),
        &val,
        12.,
        MUTED,
        false,
    );
    if ui.hover(box_rect) {
        ui.io.hint = "根据发送时的请求生成，识别出的私密值已隐藏".into();
    }
    let mut start = bounds.y + 37.;
    if opened {
        let room = (bounds.bottom() - start - 125.).max(0.);
        let h = (doc.lines.len() as f32 * 22. + 6.)
            .clamp(48., 168.)
            .min(room);
        let b = r(bounds.x, start, bounds.w, h);
        if h > 0. {
            if doc.lines.is_empty() {
                placeholder(ui, b, "请求尚未发出，没有传输记录", "file");
            } else {
                paint::rows(ui, b, viewer);
            }
            start = b.bottom() + 6.;
        }
    }
    crate::snippets::draw_inline(
        ui,
        r(bounds.x, start, bounds.w, bounds.bottom() - start),
        state,
    );
    ui.clip = old;
}
