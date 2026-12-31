//! In-memory comparison with the previous completed send on this tab.
//! Only materialize a diff when selected. Retain neither request data nor
//! headers, binary payloads, or partial previews as comparison inputs.

use super::document::{is_binary, path_segment};
use crate::ui::*;
use apikit_core::{Response, store};
use folio_render::FontKind;
use serde_json::Value;
use std::{borrow::Cow, fmt::Write, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

const MAX_BODY: usize = 1 << 20;
const MAX_CHANGES: usize = 1024;
const MAX_LINES: usize = 50_000;
const ROW: f32 = 34.;

fn content(resp: &Response) -> Result<&str, &'static str> {
    if resp.status == 0 || !resp.error.is_empty() || resp.truncated {
        Err("响应不完整，仅对比请求指标")
    } else if resp.body.len().max(resp.size) > MAX_BODY {
        Err("正文超过 1 MiB，仅对比请求指标")
    } else if is_binary(resp) {
        Err("二进制响应，仅对比请求指标")
    } else {
        Ok(&resp.body)
    }
}

fn metrics(resp: &Response) -> String {
    let status = if resp.status == 0 {
        "未完成".to_owned()
    } else {
        resp.status.to_string()
    };
    format!(
        "{status} · {} · {}",
        super::timing::total(resp),
        super::bytes(resp.size)
    )
}

pub(super) struct Baseline {
    metrics: String,
    body: Result<String, &'static str>,
}

impl Baseline {
    pub(super) fn capture(resp: &Response) -> Option<Self> {
        (resp.status != 0 && resp.error.is_empty()).then(|| Self {
            metrics: metrics(resp),
            body: content(resp).map(str::to_owned),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Added,
    Edited,
    Removed,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Added, Self::Edited, Self::Removed];
    fn label(self) -> (&'static str, Color) {
        match self {
            Self::Added => ("新增", GREEN),
            Self::Edited => ("修改", BLUE),
            Self::Removed => ("移除", RED),
        }
    }
}

// Index the copyable report directly. Long parent paths shared by many leaves
// are subject to a total report budget as well as the per-cell preview limit.
struct Change {
    kind: Kind,
    cells: [Range<usize>; 3],
}

#[derive(Default)]
pub(super) struct Compare {
    text: String,
    rows: Vec<Change>,
    counts: [usize; 3],
    json: bool,
    partial: bool,
    stop: bool,
    notice: Option<&'static str>,
}

fn json(body: &str) -> Option<Value> {
    // Bound serde_json's temporary allocation on densely packed arrays.
    if body
        .bytes()
        .filter(|b| matches!(b, b',' | b'{' | b'['))
        .nth(32_768)
        .is_some()
    {
        return None;
    }
    serde_json::from_str(body).ok()
}

fn mask_children(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (key, val) in map.iter_mut() {
                if store::sensitive(key) {
                    *val = Value::String("••••••".into());
                } else {
                    mask_children(val);
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(mask_children),
        _ => {}
    }
}

fn displayed(v: &Value) -> String {
    if v.is_array() || v.is_object() {
        let mut safe = v.clone();
        mask_children(&mut safe);
        safe.to_string()
    } else {
        v.to_string()
    }
}

// A middle ellipsis can hide the *only* change between two long strings.
// In that case keep context immediately around the first differing grapheme.
fn preview(
    value: &str,
    focus: usize,
    width: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> Cow<'_, str> {
    if focus == 0 {
        return folio_cpui::truncate_middle(value, width, measure);
    }
    if measure(value) <= width {
        return Cow::Borrowed(value);
    }
    let pivot = value.floor_char_boundary(focus);
    let start = value[..pivot]
        .grapheme_indices(true)
        .rev()
        .nth(3)
        .map_or(0, |(at, _)| at)
        .max(value.floor_char_boundary(pivot.saturating_sub(96)));
    let prefix = if start == 0 { "" } else { "…" };
    let end = value.floor_char_boundary(start + 256);
    let suffix = if end == value.len() { "" } else { "…" };
    let excerpt = format!("{prefix}{}{suffix}", &value[start..end]);
    Cow::Owned(folio_cpui::truncate_end(&excerpt, width, measure).into_owned())
}

impl Compare {
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    fn build(&mut self, before: &Baseline, after: &Response) {
        let _ = writeln!(
            self.text,
            "上次\t{}\n本次\t{}",
            before.metrics,
            metrics(after)
        );
        match (before.body.as_deref(), content(after)) {
            (Err(&reason), _) | (_, Err(reason)) => self.notice = Some(reason),
            (Ok(a), Ok(b)) => {
                if let (Some(old), Some(new)) = (json(a), json(b)) {
                    self.json = true;
                    self.text.push_str("变更\tJSON 路径\t上次\t本次\n");
                    self.walk(&mut "$".into(), Some(&old), Some(&new), false);
                } else {
                    self.text
                        .push_str("变更\t行号（上次 → 本次）\t上次\t本次\n");
                    self.lines(a, b);
                }
            }
        }
        if let Some(message) = self.notice {
            self.text.push_str(message);
        } else if self.rows.is_empty() {
            self.text.push_str("响应正文一致");
        } else if self.partial {
            self.text.push_str("仅展示部分差异或节选内容，请查看原文");
        }
    }

    fn cell(&mut self, value: &str, focus: usize) -> Range<usize> {
        let start = self.text.len();
        if value.len() > 1024 {
            self.partial = true;
            let from = value.floor_char_boundary(focus.saturating_sub(96).min(value.len() - 512));
            let to = value.floor_char_boundary((from + 1024).min(value.len()));
            if from > 0 {
                self.text.push('…');
            }
            self.text.push_str(&value[from..to]);
            if to < value.len() {
                self.text.push('…');
            }
        } else {
            self.text.push_str(value);
        }
        start..self.text.len()
    }

    fn add(&mut self, path: &str, old: Option<String>, new: Option<String>) {
        if self.rows.len() >= MAX_CHANGES || self.text.len() >= MAX_BODY {
            self.partial = true;
            self.stop = true;
            return;
        }
        let kind = if old.is_none() {
            Kind::Added
        } else if new.is_none() {
            Kind::Removed
        } else {
            Kind::Edited
        };
        self.counts[kind as usize] += 1;
        self.text.push_str(kind.label().0);
        self.text.push('\t');
        let path = self.cell(path, path.len());
        let a = old.as_deref().unwrap_or("—");
        let b = new.as_deref().unwrap_or("—");
        let focus = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count();
        self.text.push('\t');
        let left = self.cell(a, focus);
        self.text.push('\t');
        let right = self.cell(b, focus);
        self.text.push('\n');
        self.rows.push(Change {
            kind,
            cells: [path, left, right],
        });
    }

    fn walk(&mut self, path: &mut String, a: Option<&Value>, b: Option<&Value>, secret: bool) {
        let start = path.len();
        match (a, b) {
            (Some(Value::Object(left)), Some(Value::Object(right))) => {
                for key in left
                    .keys()
                    .chain(right.keys().filter(|k| !left.contains_key(*k)))
                {
                    if self.stop {
                        break;
                    }
                    path.push_str(&path_segment(key));
                    self.walk(
                        path,
                        left.get(key),
                        right.get(key),
                        secret || store::sensitive(key),
                    );
                    path.truncate(start);
                }
            }
            (Some(Value::Array(left)), Some(Value::Array(right))) => {
                for index in 0..left.len().max(right.len()) {
                    if self.stop {
                        break;
                    }
                    let _ = write!(path, "[{index}]");
                    self.walk(path, left.get(index), right.get(index), secret);
                    path.truncate(start);
                }
            }
            _ if a != b => {
                let show = |v: &Value| {
                    if secret {
                        "••••••".to_owned()
                    } else {
                        displayed(v)
                    }
                };
                self.add(path, a.map(show), b.map(show));
            }
            _ => {}
        }
    }

    fn lines(&mut self, a: &str, b: &str) {
        if a == b {
            return;
        }
        fn collect(s: &str) -> Vec<&str> {
            s.split_inclusive('\n').take(MAX_LINES + 1).collect()
        }
        let (left, right) = (collect(a), collect(b));
        if left.len().max(right.len()) > MAX_LINES {
            self.notice = Some("正文超过 50,000 行，仅对比请求指标");
            return;
        }
        let (mut i, mut j) = (0, 0);
        let (mut end_a, mut end_b) = (left.len(), right.len());
        while end_a > 0 && end_b > 0 && left[end_a - 1] == right[end_b - 1] {
            end_a -= 1;
            end_b -= 1;
        }
        // Bounded resynchronization handles inserted/deleted lines without
        // allocating an n × m matrix. Preserve CR/LF and blank lines explicitly.
        while !self.stop && (i < end_a || j < end_b) {
            let mut old = left[i..end_a].first().copied();
            let mut new = right[j..end_b].first().copied();
            if let (Some(x), Some(y)) = (old, new) {
                if x == y {
                    i += 1;
                    j += 1;
                    continue;
                }
                let del = left[i..end_a].iter().take(65).position(|s| *s == y);
                let ins = right[j..end_b].iter().take(65).position(|s| *s == x);
                if del.is_some_and(|n| n < ins.unwrap_or(usize::MAX)) {
                    new = None;
                } else if ins.is_some() {
                    old = None;
                }
            }
            let position = |n: usize, present: bool| {
                if present {
                    (n + 1).to_string()
                } else {
                    "—".into()
                }
            };
            let path = format!(
                "{} → {}",
                position(i, old.is_some()),
                position(j, new.is_some())
            );
            let quote = |s: &str| serde_json::to_string(s).unwrap_or_default();
            self.add(&path, old.map(quote), new.map(quote));
            i += usize::from(old.is_some());
            j += usize::from(new.is_some());
        }
    }
}

impl Compare {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        before: &Baseline,
        after: &Response,
        offset: &mut f32,
    ) {
        if self.text.is_empty() {
            self.build(before, after);
        }
        if area.h <= 0. || area.w <= 0. {
            return;
        }
        let saved = ui.clip;
        ui.clip = saved.intersect(area);
        let pad = if area.w > 560. { 15. } else { 7. };
        let top = 40.;
        let head = 32.;
        let height = if self.rows.is_empty() {
            54.
        } else {
            self.rows.len() as f32 * ROW
        };
        let content = height + 6.;
        // Keep headers anchored in a normal pane, but scroll them with the
        // body if the user drags the splitter almost all the way down.
        let pinned = if area.h >= 120. { top + head } else { 0. };
        let total = top + head + content - pinned;
        let view = r(area.x, area.y + pinned, area.w, area.h - pinned);
        *offset = offset.clamp(0., (total - view.h).max(0.));
        let origin = area.y - if pinned == 0. { *offset } else { 0. };
        let bar = r(area.x + pad, origin, area.w - pad * 2., top);
        self.title(ui, bar);
        let band = r(bar.x, bar.bottom(), bar.w, head);
        ui.fill(band, Color::hex(0xf5f6fb), 8.);
        let path = if self.json {
            band.w * 0.34
        } else {
            (band.w * 0.29).min(185.)
        };
        let column = (band.w - path) * 0.5;
        let columns = [
            (band.x + 9., path - 17.),
            (band.x + path + 6., column - 14.),
            (band.x + path + column + 6., column - 14.),
        ];
        let key = if self.notice.is_some() {
            "请求指标"
        } else if self.json {
            "变更与路径"
        } else {
            "变更与行号"
        };
        ui.text(
            r(columns[0].0, band.y, columns[0].1, head),
            key,
            12.2,
            MUTED,
            true,
        );
        for ((x, w), label, values) in [
            (columns[1], "上次", &before.metrics),
            (columns[2], "本次", &metrics(after)),
        ] {
            let cell = r(x, band.y, w, band.h);
            ui.text(cell, label, 12.2, INK, true);
            let label = if w < 192. {
                values
                    .split(" · ")
                    .take(if w < 120. { 1 } else { 2 })
                    .collect::<Vec<_>>()
                    .join(" · ")
            } else {
                values.clone()
            };
            ui.text(
                r(x + 32., band.y, w - 32., band.h),
                &label,
                12.,
                MUTED,
                false,
            );
            if ui.hover(cell) {
                ui.io.hint.clone_from(values);
            }
        }
        ui.clip = ui.clip.intersect(view);
        let base = area.y + top + head - *offset;
        if self.rows.is_empty() {
            let message = self.notice.unwrap_or("响应正文一致");
            let icon = if self.notice.is_some() {
                "info"
            } else {
                "check_circle"
            };
            let color = if self.notice.is_some() { MUTED } else { GREEN };
            let x = bar.x + ((bar.w - ui.width(message, 13.) - 23.) * 0.5).max(0.);
            ui.icon(r(x, base + 19., 16., 16.), icon, color);
            ui.text(
                r(x + 23., base, bar.right() - x - 23., height),
                message,
                13.,
                color,
                false,
            );
        }
        let first = ((view.y - base) / ROW).floor().max(0.) as usize;
        let last = ((view.bottom() - base) / ROW).ceil().max(0.) as usize;
        for idx in first..last.min(self.rows.len()) {
            let change = &self.rows[idx];
            let row = r(bar.x, base + idx as f32 * ROW, bar.w, ROW);
            if ui.hover(row) {
                ui.fill(row, PALE.alpha(0.45), 7.);
            }
            ui.line(row.x, row.bottom() - 1., row.w);
            let (label, tone) = change.kind.label();
            let chip = r(columns[0].0, row.y + 7., 38., 20.);
            ui.fill(chip, tone.alpha(0.095), 6.);
            ui.center(chip, label, 11.7, tone, true);
            let focus = if change.kind == Kind::Edited {
                self.text[change.cells[1].clone()]
                    .bytes()
                    .zip(self.text[change.cells[2].clone()].bytes())
                    .take_while(|(a, b)| a == b)
                    .count()
            } else {
                0
            };
            for (index, (x, w)) in columns.into_iter().enumerate() {
                let indent = if index == 0 { 45. } else { 0. };
                let cell = r(x + indent, row.y, w - indent, row.h);
                let content = &self.text[change.cells[index].clone()];
                let tone = match (index, change.kind) {
                    (0, _) => INK,
                    (1, Kind::Added) | (2, Kind::Removed) => SOFT,
                    (1, _) => RED,
                    _ => GREEN,
                };
                let fit = preview(content, if index == 0 { 0 } else { focus }, cell.w, |s| {
                    ui.f.measure(FontKind::Mono, 12.5, s)
                });
                ui.mono(cell, &fit, 12.5, tone, false);
                if ui.hover(cell) && content != "—" {
                    ui.io.hint =
                        format!("点击复制  {}", &content[..content.floor_char_boundary(120)]);
                    ui.hit(cell, A::Copy(content.to_owned()));
                }
            }
        }
        ui.scrollbar(view, total, *offset);
        ui.clip = saved;
    }

    fn title(&self, ui: &mut Ui<'_, '_>, bar: Rect) {
        let (icon, name) = if self.notice.is_some() {
            ("clock", "响应对比")
        } else if self.json {
            ("braces", "JSON 对比")
        } else {
            ("file", "文本对比")
        };
        ui.icon(r(bar.x + 4., bar.y + 12., 16., 16.), icon, ACCENT);
        ui.text(r(bar.x + 26., bar.y, 78., bar.h), name, 13.3, INK, true);
        let mut end = bar.right();
        for kind in Kind::ALL.into_iter().rev() {
            let (label, color) = kind.label();
            let count = self.counts[kind as usize];
            let text = format!("{label}  {count}");
            let width = ui.width(&text, 12.).ceil() + 20.;
            end -= width;
            if end < bar.x + 102. {
                break;
            }
            let chip = r(end, bar.y + 9., width, 22.);
            let tint = if count == 0 { MUTED } else { color };
            ui.fill(chip, tint.alpha(0.08), 11.);
            ui.center(chip, &text, 12., tint, true);
            end -= 6.;
        }
        if self.partial {
            let label = if end - bar.x > 262. {
                "仅展示部分差异或节选内容"
            } else {
                "已节选"
            };
            ui.text(
                r(bar.x + 104., bar.y, end - bar.x - 106., bar.h),
                label,
                12.,
                MUTED,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(text: &str) -> Response {
        Response {
            status: 200,
            body: text.to_owned(),
            size: text.len(),
            ..Default::default()
        }
    }

    fn report(a: &str, b: &str) -> Compare {
        let mut report = Compare::default();
        report.build(&Baseline::capture(&sample(a)).unwrap(), &sample(b));
        report
    }

    #[test]
    fn object_order_does_not_matter_but_types_and_array_indices_do() {
        let compared = report(
            r#"{"items":[{"price.usd":2,"stock":false}],"id":4,"old":null}"#,
            r#"{"id":4,"items":[{"stock":false,"price.usd":"2"},null]}"#,
        );
        assert_eq!(compared.counts, [1, 1, 1]);
        assert!(
            compared
                .text()
                .contains("$.items[0][\"price.usd\"]\t2\t\"2\"")
        );
        assert!(compared.text().contains("$.items[1]\t—\tnull"));
        assert!(compared.text().contains("$.old\tnull\t—"));
        let same = report(
            r#"{"b":{"x":1,"y":0},"a":[]}"#,
            r#"{ "a":[],"b":{"y":0,"x":1} }"#,
        );
        assert!(same.json && same.rows.is_empty() && same.text().contains("正文一致"));
    }

    #[test]
    fn masks_private_fields_in_report_and_added_subtrees() {
        let change = report(
            r#"{"token":"private1","auth":{"key":42}}"#,
            r#"{"token":"private2","auth":{"key":43},"new":[{"api_key":"private3"}]}"#,
        );
        assert_eq!(change.counts, [1, 2, 0]);
        assert!(!change.text().contains("private"));
        assert!(!change.text().contains("42"));
        assert!(change.text().contains("••••••"));
    }

    #[test]
    fn inserted_text_lines_preserve_alignment_and_line_endings() {
        let change = report("商品\n价格\r\n备注\n", "商品\n型号\n价格\r\n备注");
        assert_eq!(change.counts, [1, 1, 0]);
        assert!(change.text().contains("— → 2\t—\t\"型号\\n\""));
        assert!(change.text().contains("3 → 4\t\"备注\\n\"\t\"备注\""));
        assert!(!change.text().contains("价格"));
        assert_eq!(report("a\nb\n\nc\n", "a\nb\nc\n").counts, [0, 0, 1]);
    }

    #[test]
    fn skips_incomplete_binary_and_large_bodies_without_claiming_equality() {
        assert!(Baseline::capture(&Response::default()).is_none());
        let mut cancelled = sample("canceled");
        cancelled.error = "取消".to_owned();
        assert!(Baseline::capture(&cancelled).is_none());
        let mut cut = sample("partial");
        cut.truncated = true;
        for unavailable in [sample("a\0b"), cut, sample(&"a".repeat(MAX_BODY + 1))] {
            let baseline = Baseline::capture(&unavailable).unwrap();
            assert!(baseline.body.is_err());
            let mut compared = Compare::default();
            compared.build(&baseline, &sample("another"));
            assert!(compared.notice.is_some());
            assert!(!compared.text().contains("正文一致"));
        }
    }

    #[test]
    fn a_cancelled_send_does_not_replace_the_last_completed_body() {
        let mut viewer = super::super::Viewer::default();
        let first = sample(r#"{"id":1}"#);
        let mut cancelled = sample("partial");
        cancelled.error = "已取消".into();
        let current = sample(r#"{"id":2}"#);
        viewer.begin(Some(&first), false);
        viewer.receive(&cancelled, true);
        viewer.begin(Some(&cancelled), false);
        viewer.receive(&current, true);
        viewer
            .comparison
            .build(viewer.baseline.as_ref().unwrap(), &current);
        assert!(viewer.comparison.text().contains("$.id\t1\t2"));
        viewer.begin(Some(&current), false);
        assert!(viewer.comparison.text().is_empty());
        assert_eq!(viewer.baseline.unwrap().body.unwrap(), current.body);
    }

    #[test]
    fn large_diffs_are_bounded_and_keep_changed_utf8_excerpt() {
        let old = "好".repeat(65_536);
        let diff = report(&format!("{old}甲"), &format!("{old}乙"));
        assert!(diff.partial && diff.text().contains('甲') && diff.text().contains('乙'));
        let diff = report("", "更多\n".repeat(5000).as_str());
        assert_eq!(diff.rows.len(), MAX_CHANGES);
        assert!(diff.partial);
        let skipped = report("", &"\n".repeat(MAX_LINES + 1));
        assert!(skipped.notice.is_some());
    }

    #[test]
    fn long_identical_prefix_and_suffix_do_not_hide_the_changed_character() {
        let side = "前后文".repeat(50);
        let value = format!("{side}新{side}");
        let short = preview(&value, side.len() + 1, 12., |s| s.chars().count() as f32);
        assert!(short.contains('新'));
        assert!(short.starts_with('…') && short.ends_with('…'));
    }

    #[test]
    fn scroll_is_clamped_and_clip_restored_in_small_and_large_views() {
        let area = r(0., 0., 800., 300.);
        let mut renderer =
            folio_render::Renderer::offscreen(area.w, area.h, 1., WHITE, None, None).unwrap();
        let before = Baseline::capture(&sample("{}")).unwrap();
        let after = sample(
            &serde_json::to_string(
                &(0..100)
                    .map(|i| (format!("名称{i}"), i))
                    .collect::<std::collections::BTreeMap<_, _>>(),
            )
            .unwrap(),
        );
        let mut comparison = Compare::default();
        let mut state = Interact::default();
        for region in [r(0., 0., 384., 76.), area] {
            let mut offset = 1e6;
            renderer.invalidate();
            renderer.draw(|f| {
                let mut ui = Ui {
                    f,
                    mouse: (-1., -1.),
                    clip: area,
                    io: &mut state,
                };
                comparison.draw(&mut ui, region, &before, &after, &mut offset);
                assert_eq!(ui.clip, area);
            });
            assert!(offset > 0. && offset < 1e6);
            assert_eq!(comparison.rows.len(), 100);
        }
    }
}
