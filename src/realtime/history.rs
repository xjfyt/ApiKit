//! A bounded, newest-first connection log. Only the selected entry owns a
//! layout, and only visible rows have hit targets. Entries are never persisted.
use super::{Action, Field};
use crate::{snippets::Preview, ui::*};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    sync::Arc,
};

const CAPACITY: usize = 500;
const BYTES: usize = 4 * 1024 * 1024;
const BAR: f32 = 47.;
const ROW: f32 = 36.;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Incoming,
    Outgoing,
    System,
    Error,
}

impl Kind {
    fn style(self) -> (&'static str, &'static str, Color) {
        match self {
            Self::Incoming => ("接收", "download", GREEN),
            Self::Outgoing => ("发送", "upload", BLUE),
            Self::System => ("系统", "info", MUTED),
            Self::Error => ("错误", "alert", RED),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Choice {
    Filter(Option<Kind>),
    Clear,
    Latest,
    Detail(u64),
    Collapse,
    Copy(u64),
}

fn act(choice: Choice) -> A {
    A::Realtime(Action::History(choice))
}

struct Entry {
    id: u64,
    stamp: String,
    kind: Kind,
    text: Arc<str>,
    visible: bool,
}

impl Entry {
    fn matches(&self, filter: Option<Kind>, needle: &str) -> bool {
        (filter.is_none()
            || filter == Some(self.kind)
            || (filter == Some(Kind::System) && self.kind == Kind::Error))
            && (needle.is_empty() || self.text.to_lowercase().contains(needle))
    }
}

struct Inspector {
    id: u64,
    stamp: String,
    kind: Kind,
    text: Arc<str>,
    preview: RefCell<Preview>,
    y: Cell<f32>,
}

#[derive(Default)]
pub(super) struct History {
    entries: VecDeque<Entry>,
    seq: u64,
    bytes: usize,
    dropped: usize,
    visible: usize,
    filter: Option<Kind>,
    search: String,
    needle: String,
    offset: Cell<f32>,
    detail: Option<Inspector>,
    copied: Option<u64>,
}

impl History {
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn push(&mut self, kind: Kind, text: String) {
        self.seq += 1;
        let (kind, text) = if text.len() > BYTES {
            (Kind::Error, "消息超出记录上限，未保留内容".to_owned())
        } else {
            (kind, text)
        };
        let mut entry = Entry {
            id: self.seq,
            stamp: chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
            kind,
            text: text.into(),
            visible: false,
        };
        entry.visible = entry.matches(self.filter, &self.needle);
        if entry.visible {
            self.visible += 1;
            // Once the user has scrolled or opened a message, preserve the
            // viewed row's position when matching messages arrive.
            if self.offset.get() > 0. || self.detail.is_some() {
                self.offset.set(self.offset.get() + ROW);
            }
        }
        self.bytes += entry.text.len();
        self.entries.push_front(entry);
        while self.entries.len() > CAPACITY || self.bytes > BYTES {
            let old = self.entries.pop_back().unwrap();
            self.bytes -= old.text.len();
            self.visible -= usize::from(old.visible);
            self.dropped += 1;
        }
    }

    fn refilter(&mut self) {
        self.visible = 0;
        for entry in &mut self.entries {
            entry.visible = entry.matches(self.filter, &self.needle);
            self.visible += usize::from(entry.visible);
        }
        self.detail = None;
        self.offset.set(0.);
        self.copied = None;
    }

    pub(super) fn search(&mut self, text: String) {
        self.needle = text.trim().to_lowercase();
        self.search = text;
        self.refilter();
    }

    fn content(&self, id: u64) -> Result<&str, String> {
        if let Some(detail) = &self.detail
            && detail.id == id
        {
            return Ok(&detail.text);
        }
        self.entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.text.as_ref())
            .ok_or_else(|| "这条消息已移出记录".to_owned())
    }

    pub(super) fn apply(&mut self, action: Choice) -> Result<(), String> {
        self.copied = None;
        match action {
            Choice::Filter(kind) => {
                self.filter = kind;
                self.refilter();
            }
            Choice::Latest => self.offset.set(0.),
            Choice::Clear => {
                // Do not reuse IDs while a mouse press can still target an old row.
                *self = Self {
                    seq: self.seq,
                    ..Self::default()
                };
            }
            Choice::Collapse => self.detail = None,
            Choice::Detail(id) => {
                let e = self
                    .entries
                    .iter()
                    .find(|e| e.id == id && e.visible)
                    .ok_or("这条消息已移出记录")?;
                self.detail = Some(Inspector {
                    id,
                    stamp: e.stamp.clone(),
                    kind: e.kind,
                    text: e.text.clone(),
                    preview: RefCell::default(),
                    y: Cell::new(0.),
                });
            }
            Choice::Copy(id) => {
                let text = self.content(id)?;
                arboard::Clipboard::new()
                    .and_then(|mut c| c.set_text(text))
                    .map_err(|_| "无法写入剪贴板")?;
                self.copied = Some(id);
            }
        }
        Ok(())
    }

    fn split(&self, area: Rect) -> (Rect, Rect) {
        let y = area.y + BAR;
        let height = (area.h - BAR).max(0.);
        let width = if self.detail.is_some() {
            (area.w * 0.46).floor()
        } else {
            area.w
        };
        (
            r(area.x, y, width, height),
            r(area.x + width, y, area.w - width, height),
        )
    }

    fn clamp_offset(&self, value: f32, list: Rect) -> f32 {
        value.clamp(0., (self.visible as f32 * ROW - list.h).max(0.))
    }

    pub(super) fn scroll(&mut self, area: Rect, x: f32, y: f32, dy: f32) {
        let (list, side) = self.split(area);
        if list.contains(x, y) {
            self.offset
                .set(self.clamp_offset(self.offset.get() + dy, list));
        } else if side.contains(x, y)
            && let Some(detail) = &self.detail
        {
            detail.y.set((detail.y.get() + dy).max(0.));
        }
    }

    pub(super) fn draw(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let (list, side) = self.split(area);
        self.offset.set(self.clamp_offset(self.offset.get(), list));
        self.toolbar(ui, area);
        if list.h <= 0. {
            return;
        }
        if let Some(detail) = &self.detail {
            ui.layer(side, 1., |u| detail.draw(u, side, self.copied));
        }
        ui.layer(list, 1., |u| {
            if self.visible == 0 {
                let (label, icon) = if self.entries.is_empty() {
                    ("连接与收发消息后，记录将显示在这里", "list")
                } else {
                    ("没有匹配的消息", "search")
                };
                let top = list.y + list.h * 0.5;
                u.fill(
                    r(list.x + list.w * 0.5 - 21., top - 38., 42., 42.),
                    PALE.alpha(0.7),
                    14.,
                );
                u.icon(
                    r(list.x + list.w * 0.5 - 11., top - 28., 22., 22.),
                    icon,
                    ACCENT,
                );
                u.center(r(list.x, top + 12., list.w, 24.), label, 13., MUTED, false);
                return;
            }
            let offset = self.offset.get();
            let start = (offset / ROW).floor() as usize;
            let end = ((offset + list.h) / ROW).ceil() as usize;
            for (i, entry) in self
                .entries
                .iter()
                .filter(|e| e.visible)
                .enumerate()
                .skip(start)
                .take(end - start)
            {
                let row = r(list.x, list.y + i as f32 * ROW - offset, list.w, ROW);
                self.row(u, row, entry);
            }
            u.scrollbar(list, self.visible as f32 * ROW, offset);
        });
    }

    fn toolbar(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let y = area.y + 8.;
        let x = area.x;
        ui.text(r(x, y, 60., 30.), "消息记录", 13.5, INK, true);
        let count = r(x + 62., y + 5., 36., 20.);
        ui.fill(count, PALE, 7.);
        ui.center(count, &self.visible.to_string(), 11.8, ACCENT, true);
        if ui.hover(count) {
            ui.io.hint = format!("已保留 {} 条，已移出 {} 条", self.len(), self.dropped);
        }
        let tray = r(x + 112., y, 204., 30.);
        ui.fill(tray, Color::hex(0xf0f1f8), 11.);
        let filters = [
            (None, "全部"),
            (Some(Kind::Incoming), "接收"),
            (Some(Kind::Outgoing), "发送"),
            (Some(Kind::System), "系统"),
        ];
        let cell = |i: usize| r(tray.x + 2. + i as f32 * 50., y + 2., 50., 26.);
        let at = filters
            .iter()
            .position(|(k, _)| *k == self.filter)
            .unwrap_or(3);
        let pill = ui.slide("realtime-history-filter", cell(at));
        ui.glass(pill, 9.);
        for (i, (kind, label)) in filters.into_iter().enumerate() {
            let active = i == at;
            let b = cell(i);
            ui.center(
                b,
                label,
                12.4,
                if active || ui.hover(b) { ACCENT } else { MUTED },
                active,
            );
            ui.hit(b, act(Choice::Filter(kind)));
        }
        let right = area.right();
        let width = (area.w - 406.).clamp(80., 234.);
        let field = r(right - 72. - width, y, width, 30.);
        ui.fill(field, Color::hex(0xf6f7fc), 10.);
        ui.border(field, LINE, 10.);
        ui.icon(r(field.x + 9., y + 8., 14., 14.), "search", MUTED);
        ui.input(
            r(field.x + 24., y, width - 24., 30.),
            F::Realtime(Field::Search),
            &self.search,
            "搜索消息内容",
            false,
            false,
        );
        ui.tool(
            r(right - 64., y, 30., 30.),
            "up",
            act(Choice::Latest),
            "定位最新消息",
        );
        ui.tool(
            r(right - 30., y, 30., 30.),
            "trash",
            act(Choice::Clear),
            "清空消息记录",
        );
        ui.line(x, area.y + BAR - 1., area.w);
    }

    fn row(&self, ui: &mut Ui<'_, '_>, row: Rect, e: &Entry) {
        let selected = self.detail.as_ref().is_some_and(|d| d.id == e.id);
        let hover = ui.hover(row);
        if selected || hover {
            ui.fill(
                row.inset(1., 1.),
                PALE.alpha(if selected { 0.95 } else { 0.54 }),
                9.,
            );
        } else {
            ui.line(row.x + 8., row.bottom() - 1., row.w - 16.);
        }
        ui.hit(
            row,
            act(if selected {
                Choice::Collapse
            } else {
                Choice::Detail(e.id)
            }),
        );
        let y = row.y + 7.;
        badge(ui, row.x + 6., y, e.kind);
        ui.mono(
            r(row.x + 70., row.y, 96., ROW),
            &e.stamp,
            11.6,
            MUTED,
            false,
        );
        let slot = r(row.x + 169., row.y, row.w - 207., ROW);
        let text = if e.text.is_empty() {
            "（空消息）".to_owned()
        } else {
            let mut s = e.text[..e.text.floor_char_boundary(360)]
                .replace(['\r', '\n'], "↵")
                .replace('\t', "⇥");
            if e.text.len() > 360 {
                s.push('…');
            }
            s
        };
        let brief = folio_cpui::truncate_end(&text, slot.w, |s| ui.width(s, 12.8));
        ui.text(
            slot,
            &brief,
            12.8,
            if e.kind == Kind::Error { RED } else { INK },
            false,
        );
        let tool = r(row.right() - 34., row.y + 4., 28., 28.);
        if self.copied == Some(e.id) {
            ui.icon(tool.inset(6., 6.), "check", GREEN);
            ui.hit(tool, act(Choice::Copy(e.id)));
        } else if hover || selected {
            ui.tool(tool, "copy", act(Choice::Copy(e.id)), "复制消息记录");
        } else {
            ui.icon(tool.inset(7., 7.), "right", SOFT);
        }
    }
}

fn badge(ui: &mut Ui<'_, '_>, x: f32, y: f32, kind: Kind) {
    let (title, icon, color) = kind.style();
    ui.fill(r(x, y, 54., 22.), color.alpha(0.1), 7.);
    ui.icon(r(x + 5., y + 4., 14., 14.), icon, color);
    ui.text(r(x + 23., y, 30., 22.), title, 11.8, color, true);
}

impl Inspector {
    fn draw(&self, ui: &mut Ui<'_, '_>, area: Rect, copied: Option<u64>) {
        let x = area.x;
        let y = area.y;
        ui.fill(r(x, y, 1., area.h), LINE, 0.);
        let header = r(x + 8., y + 5., area.w - 16., 28.);
        let code = r(x + 3., y + 44., area.w - 6., (area.h - 50.).max(0.));
        let mut preview = self.preview.borrow_mut();
        if !self.text.is_empty() && code.h > 0. {
            let mut offset = self.y.get();
            preview.paint(ui, code, &self.text, true, &mut 0., &mut offset);
            self.y.set(offset);
        } else {
            ui.center(code, "（空消息）", 12.5, MUTED, false);
        }
        badge(ui, header.x, y + 8., self.kind);
        let meta = if self.text.ends_with(" 字节，已截断）") {
            format!("{}   ·   已截断", self.stamp)
        } else if preview.clipped {
            format!("{}   ·   部分预览", self.stamp)
        } else {
            format!("{}   ·   {} B", self.stamp, self.text.len())
        };
        let info = r(header.x + 64., header.y, header.w - 124., 28.);
        ui.text(info, &meta, 12.2, MUTED, false);
        if preview.clipped && ui.hover(info) {
            ui.io.hint = "复制可获取全部保留内容".to_owned();
        }
        let copy = r(header.right() - 60., header.y, 28., 28.);
        if copied == Some(self.id) {
            ui.icon(copy.inset(6., 6.), "check", GREEN);
            ui.hit(copy, act(Choice::Copy(self.id)));
        } else {
            ui.tool(copy, "copy", act(Choice::Copy(self.id)), "复制消息记录");
        }
        ui.tool(
            r(header.right() - 28., header.y, 28., 28.),
            "close",
            act(Choice::Collapse),
            "关闭消息详情",
        );
        ui.line(x + 1., y + 38., area.w - 1.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_and_search_apply_to_new_events_and_survive_rolling_eviction() {
        let mut history = History::default();
        history.push(Kind::System, "已连接".into());
        history.push(Kind::Outgoing, "Chat 消息".into());
        history.push(Kind::Incoming, "CHat 回复".into());
        history.search("  CHAT ".into());
        assert_eq!(history.visible, 2);
        history.apply(Choice::Filter(Some(Kind::Incoming))).unwrap();
        assert_eq!(history.visible, 1);
        history.push(Kind::Incoming, "chat 新消息".into());
        assert_eq!(history.visible, 2);
        assert!(history.apply(Choice::Detail(2)).is_err());
        for i in 0..CAPACITY {
            history.push(Kind::Error, format!("消息 {i}"));
        }
        assert_eq!(history.len(), CAPACITY);
        assert_eq!(history.dropped, 4);
        assert_eq!(history.visible, 0);
        history.search("消息".into());
        history.apply(Choice::Filter(Some(Kind::System))).unwrap();
        assert_eq!(history.visible, CAPACITY);
    }

    #[test]
    fn pinned_detail_preserves_newlines_and_survives_payload_budget() {
        let mut history = History::default();
        let text = "echo\n库存 🛍️\t\n";
        history.push(Kind::Incoming, text.into());
        history.apply(Choice::Detail(1)).unwrap();
        for _ in 0..300 {
            history.push(Kind::Incoming, "x".repeat(16384));
        }
        assert!(history.len() < CAPACITY);
        assert_eq!(history.bytes, BYTES);
        assert_eq!(history.content(1).unwrap(), text);
        history.apply(Choice::Collapse).unwrap();
        assert!(history.content(1).is_err());
        let id = history.seq;
        history.apply(Choice::Detail(id)).unwrap();
        history.apply(Choice::Clear).unwrap();
        assert_eq!(history.bytes, 0);
        assert!(history.detail.is_none());
        assert!(history.content(id).is_err());
        history.push(Kind::System, "重新连接".into());
        assert!(history.apply(Choice::Detail(id)).is_err());
        assert_eq!(history.content(id + 1).unwrap(), "重新连接");
    }

    #[test]
    fn independent_scroll_preserves_the_reading_position() {
        let area = r(18., 200., 672., 254.);
        let mut history = History::default();
        for _ in 0..16 {
            history.push(Kind::Outgoing, "ok".into());
        }
        history.apply(Choice::Filter(Some(Kind::Outgoing))).unwrap();
        let (list, _) = history.split(area);
        history.scroll(area, list.x + 10., list.y + 5., 45.);
        history.push(Kind::Incoming, "hidden".into());
        assert_eq!(history.offset.get(), 45.);
        history.push(Kind::Outgoing, "shown".into());
        assert_eq!(history.offset.get(), 45. + ROW);
        history.apply(Choice::Detail(12)).unwrap();
        let (list, side) = history.split(area);
        assert!(list.right() <= side.x);
        history.scroll(area, side.x + 15., side.y + 80., 63.);
        assert_eq!(history.detail.as_ref().unwrap().y.get(), 63.);
        assert_eq!(history.offset.get(), 45. + ROW);
        history.apply(Choice::Latest).unwrap();
        assert_eq!(history.offset.get(), 0.);
    }
}
