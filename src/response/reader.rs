//! Read-only selection over the displayed response. Keep byte offsets in the
//! original document even when the viewport wraps lines or hides JSON nodes.
mod literal;

use super::{Document, Page, Viewer};
use crate::ui::*;
use folio_render::{Faux, FontKind, Frame};
use std::{
    collections::VecDeque,
    ops::Range,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

pub(super) const FONT: f32 = 13.5;
pub(super) const ROW: f32 = 22.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Fold(usize),
    FoldAll,
    UnfoldAll,
    SelectAll,
    CopySelection,
    CopyValue(usize),
    CopyLine(usize),
}

pub(super) fn action(a: Action) -> A {
    A::Resp(super::Action::Read(a))
}

#[derive(Default)]
pub(super) struct Reader {
    bounds: Rect,
    origin: (f32, f32),
    scale: f32,
    first: usize,
    rows: VecDeque<Row>,
    selection: Option<Selection>,
    press: Option<Press>,
    last: Option<(Instant, usize, u8)>,
}

struct Press {
    x: f32,
    y: f32,
    consumed: bool,
    moved: bool,
}

struct Selection {
    anchor: usize,
    head: usize,
}

// Use the renderer's real glyph advances. A grapheme such as 👩‍💻 has
// several code points but only one pair of caret stops.
pub(super) struct Row {
    pub index: usize,
    stops: Vec<(usize, f32)>,
}

impl Row {
    fn shape(frame: &mut Frame<'_>, doc: &Document, index: usize) -> Self {
        let span = doc.lines[index].span();
        let text = &doc.text[span.clone()];
        let advances =
            frame.advances_in(FontKind::Mono, Faux::default(), FONT, text, 0..text.len());
        let mut stops = Vec::with_capacity(advances.len() + 1);
        let mut widths = advances.into_iter();
        let mut x = 0.;
        for (start, part) in text.grapheme_indices(true) {
            stops.push((span.start + start, x));
            for _ in part.chars() {
                x += widths.next().unwrap_or(0.);
            }
        }
        stops.push((span.end, x));
        Self { index, stops }
    }

    fn nearest(&self, x: f32) -> usize {
        let i = self
            .stops
            .partition_point(|&(_, pos)| pos < x)
            .min(self.stops.len() - 1);
        if i > 0 && x < (self.stops[i - 1].1 + self.stops[i].1) * 0.5 {
            self.stops[i - 1].0
        } else {
            self.stops[i].0
        }
    }

    pub fn position(&self, byte: usize) -> f32 {
        let i = self
            .stops
            .partition_point(|&(p, _)| p < byte)
            .min(self.stops.len() - 1);
        self.stops[i].1
    }

    fn word(&self, doc: &Document, x: f32) -> Range<usize> {
        let line = doc.lines[self.index].span();
        let hit = self
            .stops
            .partition_point(|&(_, pos)| pos <= x)
            .saturating_sub(1);
        let cursor = self.stops[hit].0.min(line.end.saturating_sub(1));
        doc.text[line.clone()]
            .split_word_bound_indices()
            .find_map(|(i, part)| {
                let start = line.start + i;
                let range = start..start + part.len();
                range.contains(&cursor).then_some(range)
            })
            .unwrap_or(line)
    }
}

impl Reader {
    pub(super) fn hide(&mut self) {
        self.bounds = Rect::default();
    }

    pub(super) fn has_state(&self) -> bool {
        self.range().is_some() || self.press.is_some()
    }

    pub(super) fn range(&self) -> Option<Range<usize>> {
        let s = self.selection.as_ref()?;
        (s.anchor != s.head).then_some(s.anchor.min(s.head)..s.anchor.max(s.head))
    }

    pub(super) fn dragging(&self) -> bool {
        self.press.is_some()
    }

    pub(super) fn rows(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter()
    }

    /// Only shape rows newly entering the viewport. Scroll offsets and
    /// pointer movement never require measuring invisible portions of a body.
    pub(super) fn layout(
        &mut self,
        frame: &mut Frame<'_>,
        doc: &Document,
        bounds: Rect,
        origin: (f32, f32),
        visible: Range<usize>,
    ) {
        self.bounds = bounds;
        self.origin = origin;
        if self.scale != frame.scale()
            || visible.start >= self.first + self.rows.len()
            || visible.end <= self.first
        {
            self.scale = frame.scale();
            self.rows.clear();
            self.first = visible.start;
        }
        while self.first < visible.start {
            self.rows.pop_front();
            self.first += 1;
        }
        while self.first > visible.start {
            self.first -= 1;
            self.rows
                .push_front(Row::shape(frame, doc, doc.original_index(self.first)));
        }
        self.rows.truncate(visible.len());
        while self.rows.len() < visible.len() {
            let index = doc.original_index(self.first + self.rows.len());
            self.rows.push_back(Row::shape(frame, doc, index));
        }
    }

    fn row(&self, y: f32) -> Option<&Row> {
        if self.bounds.h <= 0. {
            return None;
        }
        let n = ((y - self.origin.1) / ROW).floor() as usize;
        self.rows.get(n.min(self.rows.len().saturating_sub(1)))
    }

    fn select(&mut self, range: Range<usize>) {
        self.selection = Some(Selection {
            anchor: range.start,
            head: range.end,
        });
    }
}

fn copy(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(|_| "无法写入剪贴板".into())
}

impl Viewer {
    pub fn read_selected(&self) -> Option<&str> {
        if self.reader.bounds.h <= 0. {
            return None;
        }
        self.document.as_ref()?.text.get(self.reader.range()?)
    }

    pub fn read_select_all(&mut self) -> bool {
        let Some(doc) = self.document.as_ref() else {
            return false;
        };
        if self.reader.bounds.h <= 0. || doc.text.is_empty() {
            return false;
        }
        self.reader.select(0..doc.text.len());
        self.reader.last = None;
        self.selected = None;
        self.manual_page = true;
        true
    }

    pub fn read_press(&mut self, x: f32, y: f32, shift: bool) -> bool {
        let r = &mut self.reader;
        if !r.bounds.contains(x, y) {
            return false;
        }
        let Some(doc) = self.document.as_ref() else {
            return false;
        };
        let Some(row) = r.row(y) else {
            return false;
        };
        let line = &doc.lines[row.index];
        let column = x - r.origin.0;
        let at = row.nearest(column);
        let mut consumed = false;
        let now = Instant::now();
        let count = match r.last {
            Some((t, byte, n))
                if !shift && at == byte && now.duration_since(t) < Duration::from_millis(375) =>
            {
                n + 1
            }
            _ => 1,
        };
        let word = (count == 2).then(|| row.word(doc, column));
        if shift && let Some(sel) = &mut r.selection {
            sel.head = at;
            consumed = true;
        } else if count >= 3 {
            let start = doc
                .lines
                .partition_point(|other| other.number() < line.number());
            let end = doc
                .lines
                .partition_point(|other| other.number() <= line.number());
            r.select(doc.lines[start].span().start..doc.lines[end - 1].span().end);
            consumed = true;
        } else if let Some(word) = word {
            r.select(word);
            consumed = true;
        } else {
            r.select(at..at);
        }
        r.last = (!shift && count < 3).then_some((now, at, count));
        r.press = Some(Press {
            x,
            y,
            consumed,
            moved: false,
        });
        self.manual_page = true;
        if self.page == Page::Model {
            self.detached = true;
        }
        if consumed {
            self.selected = None;
        }
        true
    }

    pub fn read_drag(&mut self, x: f32, y: f32) -> bool {
        let r = &mut self.reader;
        let Some(p) = &r.press else {
            return false;
        };
        if !p.moved && (p.x - x).abs() <= 2. && (p.y - y).abs() <= 2. {
            return true;
        }
        let Some(row) = r.row(y) else {
            return false;
        };
        let at = row.nearest(x - r.origin.0);
        if let Some(sel) = &mut r.selection {
            sel.head = at;
        }
        if let Some(press) = &mut r.press {
            press.consumed = true;
            press.moved = true;
        }
        self.selected = None;
        r.last = None;
        if y < r.bounds.y {
            self.offset -= ROW;
        }
        if y >= r.bounds.bottom() {
            self.offset += ROW;
        }
        if x < r.bounds.x {
            self.horizontal -= FONT * 2.;
        }
        if x > r.bounds.right() {
            self.horizontal += FONT * 2.;
        }
        true
    }

    pub fn read_release(&mut self, x: f32, y: f32) -> bool {
        self.read_drag(x, y);
        self.reader.press.take().is_some_and(|p| p.consumed)
    }

    /// Build lightweight commands only. JSON values and selections can be
    /// megabytes long; resolve them lazily after the user clicks a command.
    pub fn read_menu(&self, x: f32, y: f32) -> Option<A> {
        let doc = self.document.as_ref()?;
        let r = &self.reader;
        if !r.bounds.contains(x, y) {
            return None;
        }
        let row = r.row(y)?;
        let line = &doc.lines[row.index];
        let mut items = Vec::new();
        if let Some(range) = r.range()
            && (range.start..=range.end).contains(&row.nearest(x - r.origin.0))
        {
            items.push(("复制选中文本".into(), action(Action::CopySelection)));
        }
        if doc.value(line.number()).is_some() {
            items.push((
                "复制 JSON 值".into(),
                action(Action::CopyValue(line.number())),
            ));
        }
        if let Some(field) = doc.field(line.number()) {
            items.push(("复制 JSON 路径".into(), A::Copy(field.path.to_owned())));
            items.push(("设为断言".into(), A::AddRule(field.assertion())));
            items.push(("提取变量".into(), A::AddRule(field.capture())));
        }
        if let Some(folded) = doc.folded(row.index) {
            items.push((
                if folded {
                    "展开此节点"
                } else {
                    "折叠此节点"
                }
                .into(),
                action(Action::Fold(row.index)),
            ));
        }
        if doc.json && doc.folded(0).is_some() {
            items.push(("折叠全部".into(), action(Action::FoldAll)));
            if doc.has_folds() {
                items.push(("展开全部".into(), action(Action::UnfoldAll)));
            }
        }
        items.push(("复制所在行".into(), action(Action::CopyLine(line.number()))));
        items.push(("全选".into(), action(Action::SelectAll)));
        Some(A::Select(items))
    }

    pub(super) fn read_action(&mut self, a: Action, body: &str) -> Result<(), String> {
        self.manual_page = true;
        let doc = self.document.as_mut().ok_or("当前没有可查看的响应")?;
        match a {
            Action::SelectAll => {
                self.read_select_all();
            }
            Action::CopySelection => copy(self.read_selected().ok_or("请先选择文本")?)?,
            Action::CopyLine(n) => copy(doc.line_text(n).ok_or("未找到该行")?)?,
            Action::CopyValue(n) => {
                copy(literal::get(doc, n, body).ok_or("无法定位原始 JSON 值")?)?
            }
            Action::Fold(_) | Action::FoldAll | Action::UnfoldAll => {
                match a {
                    Action::Fold(index) if doc.folded(index).is_some() => doc.toggle(index),
                    Action::FoldAll => {
                        doc.fold_all();
                        self.offset = 0.;
                        self.horizontal = 0.;
                    }
                    Action::UnfoldAll => {
                        let first = (self.offset / ROW).floor() as usize;
                        if first < doc.visible_count() {
                            self.offset = doc.original_index(first) as f32 * ROW
                                + self.offset.rem_euclid(ROW);
                        }
                        doc.unfold_all();
                    }
                    _ => return Ok(()),
                }
                self.selected = None;
                self.reader = Reader::default();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
