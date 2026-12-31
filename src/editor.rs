//! Focused native text field. All document positions are UTF-8 byte offsets.
//! Only grapheme boundaries are exposed as insertion points. IME composition
//! and password bullets are painted separately and never enter undo history.
use std::{collections::VecDeque, ops::Range};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use winit::keyboard::NamedKey;

mod json;
mod syntax;
mod view;
use view::View;

#[derive(Clone, Copy, Default)]
struct Selection {
    anchor: usize,
    head: usize,
}

impl Selection {
    fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

struct Edit {
    at: usize,
    deleted: String,
    inserted: String,
    before: Selection,
    after: Selection,
}

impl Edit {
    fn cost(&self) -> usize {
        self.deleted.len() + self.inserted.len()
    }
}

pub struct Editor {
    value: String,
    starts: Vec<usize>,
    selection: Selection,
    undo: VecDeque<Edit>,
    redo: Vec<Edit>,
    undo_bytes: usize,
    coalesce: bool,
    goal_column: Option<usize>,
    pub preedit: String,
    reveal: bool,
    view: View,
    json: Option<Box<json::Json>>,
}

// Newline offsets are indexed once. A one-byte halo around edits handles
// inserting/deleting text between CR and LF without reindexing long lines.
fn breaks(text: &[u8], window: Range<usize>) -> impl Iterator<Item = usize> + '_ {
    window.filter_map(move |i| match text[i] {
        b'\n' => Some(i + 1),
        b'\r' if text.get(i + 1) != Some(&b'\n') => Some(i + 1),
        _ => None,
    })
}

fn prev(s: &str, pos: usize) -> usize {
    GraphemeCursor::new(pos, s.len(), true)
        .prev_boundary(s, 0)
        .ok()
        .flatten()
        .unwrap_or(0)
}
fn next(s: &str, pos: usize) -> usize {
    GraphemeCursor::new(pos, s.len(), true)
        .next_boundary(s, 0)
        .ok()
        .flatten()
        .unwrap_or(s.len())
}
fn snap_right(s: &str, pos: usize) -> usize {
    let pos = s.ceil_char_boundary(pos);
    if GraphemeCursor::new(pos, s.len(), true)
        .is_boundary(s, 0)
        .unwrap_or(false)
    {
        pos
    } else {
        next(s, pos)
    }
}

impl Editor {
    pub fn new(value: String) -> Self {
        let end = value.len();
        let mut starts = vec![0];
        // Fast path for LF and minified JSON without any terminators.
        if value.contains('\r') {
            starts.extend(breaks(value.as_bytes(), 0..end));
        } else {
            starts.extend(value.match_indices('\n').map(|(pos, _)| pos + 1));
        }
        Self {
            value,
            starts,
            selection: Selection {
                anchor: end,
                head: end,
            },
            undo: VecDeque::new(),
            redo: Vec::new(),
            undo_bytes: 0,
            coalesce: false,
            goal_column: None,
            preedit: String::new(),
            reveal: false,
            view: View::default(),
            json: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.value
    }

    pub fn selected(&self) -> &str {
        &self.value[self.selection.range()]
    }

    pub fn select_all(&mut self) {
        self.selection.anchor = 0;
        self.set_head(self.value.len(), true);
    }

    fn row(&self, pos: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= pos)
            .saturating_sub(1)
    }

    fn line(&self, row: usize) -> Range<usize> {
        let start = self.starts[row];
        let end = self
            .starts
            .get(row + 1)
            .copied()
            .unwrap_or(self.value.len());
        start..start + self.value[start..end].trim_end_matches(['\r', '\n']).len()
    }

    fn set_head(&mut self, pos: usize, extend: bool) {
        self.expand_at(pos);
        self.selection.head = pos;
        if !extend {
            self.selection.anchor = pos;
        }
        self.coalesce = false;
        self.goal_column = None;
        self.reveal = true;
    }

    fn splice(&mut self, range: Range<usize>, replacement: &str) {
        let begin = range.start.saturating_sub(1);
        let first = self.row(begin) + 1;
        let after = self.row(range.end + 1) + 1;
        let old_len = self.starts.len();
        let affected = self
            .json
            .as_ref()
            .map(|_| self.row(range.start)..=self.row(range.end));
        let end = range.start + replacement.len();
        self.value.replace_range(range.clone(), replacement);
        if range.len() != replacement.len() {
            for start in &mut self.starts[after..] {
                *start = *start - range.len() + replacement.len();
            }
        }
        let halo = begin..(end + 1).min(self.value.len());
        self.starts
            .splice(first..after, breaks(self.value.as_bytes(), halo));
        if let Some(affected) = affected {
            self.invalidate_json(affected, old_len);
        }
        self.view.invalidate();
        self.reveal = true;
        self.goal_column = None;
        self.preedit.clear();
    }

    pub fn insert(&mut self, s: &str) {
        self.replace(self.selection.range(), s);
    }

    fn replace(&mut self, range: Range<usize>, s: &str) {
        let before = self.selection;
        let typing =
            range.is_empty() && s.chars().take(2).count() == 1 && !s.starts_with(['\r', '\n']);
        self.preedit.clear();
        if range.is_empty() && s.is_empty() {
            return;
        }
        let at = range.start;
        let deleted = self.value[range.clone()].to_owned();
        self.splice(range, s);
        let head = snap_right(&self.value, at + s.len());
        self.selection = Selection { anchor: head, head };
        self.redo.clear();
        self.undo_bytes += s.len() + deleted.len();
        if self.coalesce
            && typing
            && let Some(last) = self.undo.back_mut()
            && last.at + last.inserted.len() == at
        {
            last.inserted.push_str(s);
            last.after = self.selection;
        } else {
            self.undo.push_back(Edit {
                at,
                deleted,
                inserted: s.to_owned(),
                before,
                after: self.selection,
            });
        }
        self.coalesce = typing;
        // Store changed spans only. Preserve the latest paste as one undo unit.
        while self.undo.len() > 1 && (self.undo.len() > 128 || self.undo_bytes > 4 << 20) {
            if let Some(old) = self.undo.pop_front() {
                self.undo_bytes -= old.cost();
            }
        }
    }

    pub fn undo(&mut self) {
        if let Some(edit) = self.undo.pop_back() {
            self.splice(edit.at..edit.at + edit.inserted.len(), &edit.deleted);
            self.selection = edit.before;
            self.undo_bytes -= edit.cost();
            self.redo.push(edit);
            self.coalesce = false;
        }
    }

    pub fn redo(&mut self) {
        if let Some(edit) = self.redo.pop() {
            self.splice(edit.at..edit.at + edit.deleted.len(), &edit.inserted);
            self.selection = edit.after;
            self.undo_bytes += edit.cost();
            self.undo.push_back(edit);
            self.coalesce = false;
        }
    }

    fn horizontal(&self, right: bool, command: bool) -> usize {
        let p = self.selection.head;
        if command {
            if cfg!(target_os = "macos") {
                let line = self.line(self.row(p));
                return if right { line.end } else { line.start };
            }
            if right {
                return self.value[p..]
                    .split_word_bound_indices()
                    .find(|(_, s)| !s.trim().is_empty())
                    .map_or(self.value.len(), |(i, s)| p + i + s.len());
            }
            return self.value[..p]
                .split_word_bound_indices()
                .rfind(|(_, s)| !s.trim().is_empty())
                .map_or(0, |(i, _)| i);
        }
        if right {
            next(&self.value, p)
        } else {
            prev(&self.value, p)
        }
    }

    fn vertical(&mut self, delta: isize, extend: bool) {
        let head = self.selection.head;
        let from = self.row(head);
        let to = self.logical_row(
            self.visual_row(from)
                .saturating_add_signed(delta)
                .min(self.visible_lines() - 1),
        );
        if from == to {
            self.set_head(if delta < 0 { 0 } else { self.value.len() }, extend);
            return;
        }
        let col = self.goal_column.unwrap_or_else(|| {
            let prefix = &self.value[self.starts[from]..head];
            if prefix.is_ascii() {
                prefix.len()
            } else {
                prefix.graphemes(true).count()
            }
        });
        let target = self.line(to);
        let line = &self.value[target.clone()];
        let dest = if line.is_ascii() {
            target.start + col.min(line.len())
        } else {
            line.grapheme_indices(true)
                .nth(col)
                .map_or(target.end, |(i, _)| target.start + i)
        };
        self.set_head(dest, extend);
        self.goal_column = Some(col);
    }

    pub fn key(&mut self, key: &NamedKey, shift: bool, cmd: bool, multi: bool) {
        use NamedKey::*;
        if !self.preedit.is_empty() {
            return;
        }
        if multi && self.is_json() && !cmd && self.json_key(key, shift) {
            return;
        }
        let selected = self.selection.range();
        let head = self.selection.head;
        match key {
            ArrowLeft | ArrowRight => {
                let right = *key == ArrowRight;
                let to = if !shift && !cmd && !selected.is_empty() {
                    if right { selected.end } else { selected.start }
                } else {
                    self.horizontal(right, cmd)
                };
                self.set_head(to, shift);
            }
            Home | End => {
                let line = if cmd || !multi {
                    0..self.value.len()
                } else {
                    self.line(self.row(head))
                };
                self.set_head(if *key == Home { line.start } else { line.end }, shift);
            }
            ArrowUp | ArrowDown | PageUp | PageDown => {
                let down = matches!(key, ArrowDown | PageDown);
                if !multi || cmd {
                    self.set_head(if down { self.value.len() } else { 0 }, shift)
                } else {
                    let step = if matches!(key, PageUp | PageDown) {
                        self.view.page_lines()
                    } else {
                        1
                    };
                    self.vertical(if down { step } else { -step }, shift);
                }
            }
            Backspace | Delete => {
                let range = if !selected.is_empty() {
                    selected
                } else if *key == Backspace {
                    self.horizontal(false, cmd)..head
                } else {
                    head..self.horizontal(true, cmd)
                };
                self.replace(range, "");
            }
            Enter if multi && !cmd => self.insert("\n"),
            Tab if multi && !cmd && !shift => self.insert("  "),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
