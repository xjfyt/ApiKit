//! JSON-only behavior. All positions refer to the original document, including
//! hidden lines. Pasting and IME commits always bypass keyboard completion.
use super::{
    Editor, Selection, snap_right,
    syntax::{MAX_BYTES, Syntax},
};
use std::{cell::OnceCell, ops::Range};
use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::NamedKey;

#[derive(Default)]
pub(super) struct Json {
    syntax: OnceCell<Syntax>,
    error_column: OnceCell<usize>,
    completing: Option<Range<usize>>,
    // Sorted opener..closer row pairs. Only their interiors are hidden.
    folds: Vec<Range<usize>>,
    visible: Vec<usize>,
    pub partial: bool,
    pub preview: bool,
}

impl Json {
    fn index(&mut self, n: usize) {
        self.visible.clear();
        if self.folds.is_empty() {
            return;
        }
        let mut start = 0;
        for fold in &self.folds {
            self.visible.extend(start..=fold.start);
            start = fold.end;
        }
        self.visible.extend(start..n);
    }
}

fn closer(open: u8) -> Option<u8> {
    match open {
        b'{' => Some(b'}'),
        b'[' => Some(b']'),
        b'"' => Some(b'"'),
        _ => None,
    }
}

impl Editor {
    /// The response panel may repaint at streaming cadence. Reuse the
    /// first-page syntax and glyph indexes while the request is unchanged.
    pub(crate) fn json_preview<'a>(
        cache: &'a mut Option<Box<Self>>,
        preview: &str,
        partial: bool,
    ) -> &'a mut Self {
        if let Some(editor) = cache
            && (editor.text() != preview
                || editor.json.as_ref().is_none_or(|j| j.partial != partial))
        {
            *cache = None;
        }
        cache.get_or_insert_with(|| Box::new(Self::json(preview.to_owned(), true, partial)))
    }

    pub(crate) fn json(value: String, preview: bool, partial: bool) -> Self {
        let mut editor = Self::new(value);
        editor.json = Some(Box::new(Json {
            preview,
            partial,
            ..Default::default()
        }));
        if preview {
            editor.selection = Selection::default();
        }
        editor
    }

    pub fn is_json(&self) -> bool {
        self.json.is_some()
    }

    pub(crate) fn caret_byte(&self) -> usize {
        self.selection.head
    }

    /// Don't flash an error for the incomplete token under the suggestions.
    /// Dismissing the menu restores the diagnostic without reparsing the text.
    pub(crate) fn completion_site(&mut self, site: Option<Range<usize>>) {
        if let Some(json) = &mut self.json {
            json.completing = site;
        }
    }

    /// Replace a completion site and position the first editable slot. Keep
    /// the whole replacement (and the caret move) in one undo/redo record.
    pub(crate) fn complete(&mut self, range: Range<usize>, text: &str, slot: Range<usize>) {
        let start = range.start;
        self.coalesce = false;
        self.replace(range, text);
        self.finish_completion(start + slot.start, start + slot.end);
    }

    pub(super) fn syntax(&self) -> &Syntax {
        self.json
            .as_ref()
            .unwrap()
            .syntax
            .get_or_init(|| Syntax::new(self.text()))
    }

    pub(super) fn diagnostic(&self) -> Option<(usize, &'static str)> {
        if self.value.is_empty() || self.json.as_ref()?.partial {
            return None;
        }
        let site = &self.json.as_ref()?.completing;
        self.syntax().error().filter(|(pos, _)| {
            site.as_ref()
                .is_none_or(|range| *pos < range.start || *pos > range.end)
        })
    }

    pub(super) fn error_column(&self, pos: usize) -> usize {
        *self.json.as_ref().unwrap().error_column.get_or_init(|| {
            self.value[self.starts[self.row(pos)]..self.value.floor_char_boundary(pos)]
                .graphemes(true)
                .count()
                + 1
        })
    }

    // Changing a line can alter the quote state of any later bracket.
    // Preserve unaffected folds only if the same pair is still present.
    pub(super) fn invalidate_json(
        &mut self,
        edited: std::ops::RangeInclusive<usize>,
        old_len: usize,
    ) {
        let Some(json) = self.json.as_mut() else {
            return;
        };
        json.syntax.take();
        json.error_column.take();
        json.completing = None;
        if json.folds.is_empty() {
            return;
        }
        let delta = self.starts.len() as isize - old_len as isize;
        let mut folds = std::mem::take(&mut json.folds);
        folds.retain_mut(|fold| {
            if fold.start > *edited.end() {
                fold.start = fold.start.saturating_add_signed(delta);
                fold.end = fold.end.saturating_add_signed(delta);
            } else if fold.end >= *edited.start() {
                return false;
            }
            fold.end < self.starts.len() && self.fold_end(fold.start) == Some(fold.end)
        });
        let json = self.json.as_mut().unwrap();
        json.folds = folds;
        json.index(self.starts.len());
    }

    pub(super) fn visible_lines(&self) -> usize {
        self.json
            .as_ref()
            .filter(|j| !j.visible.is_empty())
            .map_or(self.starts.len(), |j| j.visible.len())
    }

    pub(super) fn logical_row(&self, index: usize) -> usize {
        self.json
            .as_ref()
            .and_then(|j| j.visible.get(index))
            .copied()
            .unwrap_or(index)
    }

    pub(super) fn visual_row(&self, row: usize) -> usize {
        self.json
            .as_ref()
            .filter(|j| !j.visible.is_empty())
            .map_or(row, |j| j.visible.partition_point(|&n| n < row))
    }

    pub(super) fn folded(&self, row: usize) -> bool {
        self.json
            .as_ref()
            .is_some_and(|j| j.folds.binary_search_by_key(&row, |f| f.start).is_ok())
    }

    pub(super) fn fold_end(&self, row: usize) -> Option<usize> {
        if self.value.len() > MAX_BYTES {
            return None;
        }
        let range = self.line(row);
        let bytes = &self.value.as_bytes()[range.clone()];
        // Avoid scanning a long minified line just to paint a gutter icon.
        bytes
            .iter()
            .take(4096)
            .enumerate()
            .filter(|(_, c)| matches!(**c, b'{' | b'['))
            .filter_map(|(i, _)| self.syntax().matching(range.start + i))
            .map(|p| self.row(p))
            .find(|&end| end > row + 1)
    }

    pub(super) fn toggle_fold(&mut self, row: usize) -> bool {
        let Some(end) = self.fold_end(row) else {
            return false;
        };
        let json = self.json.as_mut().unwrap();
        match json.folds.binary_search_by_key(&row, |r| r.start) {
            Ok(i) => {
                json.folds.remove(i);
            }
            Err(i) => {
                json.folds.retain(|f| f.start < row || f.start >= end);
                json.folds.insert(i, row..end);
            }
        }
        json.index(self.starts.len());
        self.view.invalidate();
        self.set_head(self.line(row).end, false);
        true
    }

    pub(super) fn expand_at(&mut self, pos: usize) {
        if self.json.as_ref().is_none_or(|j| j.folds.is_empty()) {
            return;
        }
        let row = self.row(pos);
        let json = self.json.as_mut().unwrap();
        if let Some(i) = json.folds.iter().position(|r| row > r.start && row < r.end) {
            json.folds.remove(i);
            json.index(self.starts.len());
            self.view.invalidate();
        }
    }

    // A composite completion is one undo record, including its final caret.
    fn finish_completion(&mut self, anchor: usize, head: usize) {
        self.selection = Selection {
            anchor: snap_right(&self.value, anchor),
            head: snap_right(&self.value, head),
        };
        if let Some(last) = self.undo.back_mut() {
            last.after = self.selection;
        }
        self.coalesce = false;
    }

    /// Keyboard input only. Never change the literal content of a paste.
    pub fn type_text(&mut self, text: &str) {
        if !self.is_json()
            || self.value.len() > MAX_BYTES
            || text.len() != 1
            || !matches!(text, "{" | "[" | "\"" | "}" | "]")
        {
            self.insert(text);
            return;
        }
        let selection = self.selection.range();
        let at = selection.start;
        let c = text.as_bytes()[0];
        let inside = self.syntax().inside_string(at);
        let escaped = self.value[..at]
            .bytes()
            .rev()
            .take_while(|&b| b == b'\\')
            .count()
            % 2
            == 1;
        let next = self.value.as_bytes().get(at).copied();
        let template_end = c == b'}'
            && self.value[..at]
                .rsplit_once("{{")
                .is_some_and(|(_, s)| !s.trim_end_matches('}').contains(['\n', '\r', '{', '}']));
        if selection.is_empty()
            && next == Some(c)
            && ((c == b'"' && inside && !escaped)
                || (matches!(c, b'}' | b']') && self.syntax().matching(at).is_some())
                || template_end)
        {
            self.set_head(super::next(&self.value, at), false);
            return;
        }
        if c == b'{'
            && inside
            && self.value[..at].ends_with('{')
            && selection.is_empty()
            && next != Some(b'}')
        {
            self.insert("{}}");
            self.finish_completion(at + 1, at + 1);
            return;
        }
        let can_open = next
            .is_none_or(|ch| ch.is_ascii_whitespace() || matches!(ch, b',' | b':' | b'}' | b']'));
        if let Some(close) = closer(c)
            && !inside
            && !escaped
            && (!selection.is_empty() || can_open)
        {
            let wrap = selection.len() != self.value.len();
            let content = if wrap { self.selected() } else { "" };
            let pair = format!("{text}{content}{}", char::from(close));
            self.insert(&pair);
            self.finish_completion(at + 1, at + pair.len() - 1);
        } else {
            self.insert(text);
        }
    }

    fn newline(&mut self) {
        let selection = self.selection.range();
        let at = selection.start;
        let prefix = &self.value[self.starts[self.row(at)]..at];
        let indent = &prefix[..prefix.len() - prefix.trim_start_matches([' ', '\t']).len()];
        let eol = if self
            .starts
            .get(1)
            .is_some_and(|&end| self.value[..end].ends_with("\r\n"))
        {
            "\r\n"
        } else {
            "\n"
        };
        let open = prefix
            .trim_end()
            .as_bytes()
            .last()
            .copied()
            .filter(|c| matches!(c, b'{' | b'['));
        let extra = if open.is_some() { "  " } else { "" };
        let mut insertion = format!("{eol}{indent}{extra}");
        let caret = at + insertion.len();
        if let Some(c) = open.and_then(closer)
            && self.value.as_bytes().get(selection.end) == Some(&c)
        {
            insertion.push_str(eol);
            insertion.push_str(indent);
        }
        self.insert(&insertion);
        self.finish_completion(caret, caret);
    }

    fn indent(&mut self, unindent: bool) {
        let selected = self.selection.range();
        if selected.is_empty() && !unindent {
            self.insert("  ");
            return;
        }
        let first = self.row(selected.start);
        let last = self.row(selected.end.saturating_sub(1).max(selected.start));
        let start = self.starts[first];
        let end = self.line(last).end;
        let mut out = String::new();
        let mut adjusted = self.selection;
        for i in first..=last {
            let p = self.starts[i];
            let stop = self.starts.get(i + 1).copied().unwrap_or(end).min(end);
            let line = &self.value[p..stop];
            let remove = if unindent {
                if line.starts_with('\t') {
                    1
                } else {
                    line.bytes().take(2).take_while(|&c| c == b' ').count()
                }
            } else {
                0
            };
            for (old, new) in [
                (self.selection.anchor, &mut adjusted.anchor),
                (self.selection.head, &mut adjusted.head),
            ] {
                if old >= p {
                    if unindent {
                        *new -= (old - p).min(remove);
                    } else {
                        *new += 2;
                    }
                }
            }
            if !unindent {
                out.push_str("  ");
            }
            out.push_str(&line[remove..]);
        }
        if out != self.value[start..end] {
            self.replace(start..end, &out);
            self.finish_completion(adjusted.anchor, adjusted.head);
        }
    }

    pub(super) fn json_key(&mut self, key: &NamedKey, shift: bool) -> bool {
        match key {
            NamedKey::Tab => self.indent(shift),
            NamedKey::Enter if !shift && self.value.len() <= MAX_BYTES => {
                if self.syntax().inside_string(self.selection.range().start) {
                    self.insert("\\n");
                } else {
                    self.newline();
                }
            }
            NamedKey::Backspace
                if self.selection.range().is_empty() && self.value.len() <= MAX_BYTES =>
            {
                let p = self.selection.head;
                if p == 0 || p == self.value.len() {
                    return false;
                }
                let left = self.value.as_bytes()[p - 1];
                if closer(left) != Some(self.value.as_bytes()[p])
                    || self.syntax().inside_string(p - 1)
                    || snap_right(&self.value, p + 1) != p + 1
                {
                    return false;
                }
                self.replace(p - 1..p + 1, "");
            }
            _ => return false,
        }
        true
    }
}
