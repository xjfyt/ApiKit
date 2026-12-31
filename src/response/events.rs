//! SSE timeline. Only visible rows have hits or decoded summaries. A selected
//! event stays pinned even when a rolling transport log has evicted its prefix.
use crate::{snippets::Preview, ui::*};
use apikit_core::{Response, stream::Event};
use serde_json::Value;
use std::{collections::HashMap, fmt::Write, sync::Arc};

const BAR: f32 = 36.;
const ROW: f32 = 32.;
const STACKED: f32 = 48.;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open(Arc<Event>),
    Close,
    Raw(bool),
    Copy,
    Pause,
    Latest,
    First,
}

fn action(a: Action) -> A {
    A::Resp(super::Action::Events(a))
}

#[derive(Default)]
pub(super) struct Events {
    list: Rect,
    inspector: Rect,
    // Measured in events, so changing row height preserves the top message.
    offset: f32,
    limit: f32,
    height: f32,
    first: usize,
    paused: bool,
    following: bool,
    reveal: bool,
    previews: HashMap<usize, String>,
    detail: Option<Detail>,
}

struct Detail {
    event: Arc<Event>,
    pretty: Option<String>,
    raw: bool,
    preview: Preview,
    y: f32,
}

impl Detail {
    fn new(event: Arc<Event>) -> Self {
        let data = &event.data;
        let pretty = if !event.truncated
            && data.len() <= 128 * 1024
            && data.trim_start().starts_with(['{', '['])
            && data
                .bytes()
                .filter(|b| matches!(b, b',' | b'[' | b'{'))
                .nth(8192)
                .is_none()
            && let Ok(value) = serde_json::from_str::<Value>(data)
            && let Ok(text) = serde_json::to_string_pretty(&value)
            && text.len() <= 128 * 1024
        {
            Some(text)
        } else {
            None
        };
        Self {
            event,
            raw: pretty.is_none(),
            pretty,
            preview: Preview::default(),
            y: 0.,
        }
    }

    fn data(&self) -> &str {
        if !self.raw
            && let Some(pretty) = &self.pretty
        {
            return pretty;
        }
        &self.event.data
    }
}

impl Events {
    pub(super) fn apply(&mut self, a: Action) {
        match a {
            Action::Pause => self.paused = true,
            Action::Latest => {
                self.following = true;
                self.paused = false;
            }
            Action::First => {
                self.paused = true;
                self.offset = 0.;
            }
            Action::Open(event) => {
                self.paused = true;
                self.reveal = true;
                self.detail = Some(Detail::new(event));
            }
            Action::Close => self.detail = None,
            Action::Raw(raw) => {
                if let Some(d) = self.detail.as_mut()
                    && raw != d.raw
                    && d.pretty.is_some()
                {
                    d.raw = raw;
                    d.y = 0.;
                    d.preview = Preview::default();
                }
            }
            Action::Copy => {} // Clipboard access is owned by response::apply.
        }
    }

    pub(super) fn text(&self, res: &Response) -> String {
        if let Some(detail) = &self.detail {
            return detail.data().to_owned();
        }
        let mut text = String::new();
        if res.stream.dropped > 0 {
            let _ = writeln!(
                text,
                "共 {} 条事件，保留最近 {} 条\n",
                res.stream.total,
                res.stream.events.len()
            );
        }
        for e in &res.stream.events {
            let _ = write!(
                text,
                "#{}  {} ms  +{} ms  {}",
                e.seq, e.elapsed_ms, e.delta_ms, e.name
            );
            if !e.id.is_empty() {
                let _ = write!(text, "  id={}", e.id);
            }
            if e.truncated {
                text.push_str("  [已截断]");
            }
            let _ = writeln!(text, "\n{}\n", e.data);
        }
        text
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, _dx: f32, dy: f32) -> bool {
        if self.inspector.contains(x, y)
            && let Some(detail) = self.detail.as_mut()
        {
            detail.y = (detail.y + dy).max(0.);
            return true;
        }
        if self.height <= 0. || !self.list.contains(x, y) {
            return false;
        }
        self.offset = (self.offset + dy / self.height).clamp(0., self.limit);
        if dy != 0. && self.limit > 0. {
            self.paused = self.offset < self.limit;
        }
        true
    }

    pub(super) fn hide(&mut self) {
        self.list = Rect::default();
        self.inspector = Rect::default();
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        res: &Response,
        running: bool,
        compact: bool,
    ) {
        self.hide();
        if area.w < 1. || area.h < 1. {
            return;
        }
        let old = ui.clip;
        ui.clip = old.intersect(area);
        let mut list = area;
        if let Some(detail) = self.detail.as_mut() {
            let split = !compact && area.w >= 680.;
            if split {
                list.w = (area.w * 0.42).clamp(318., 490.);
                ui.fill(r(list.right(), area.y + 4., 1., area.h - 8.), LINE, 0.);
            }
            let x = if split { list.right() + 1. } else { area.x };
            let side = r(x, area.y, area.right() - x, area.h);
            self.inspector = side.intersect(ui.clip);
            ui.clip = self.inspector;
            detail.draw(ui, side, split);
            ui.clip = old;
            if !split {
                return;
            }
        }
        self.list = list.intersect(ui.clip);
        ui.clip = self.list;
        self.timeline(ui, list, res, running, compact || list.w < 610.);
        ui.clip = old;
    }

    fn timeline(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        res: &Response,
        running: bool,
        stacked: bool,
    ) {
        let log = &res.stream;
        let events = &log.events;
        let head = if stacked { BAR } else { BAR + 25. };
        let body = r(area.x, area.y + head, area.w, (area.h - head).max(0.));
        // Distribute a few spare pixels across the rows. In a live narrow
        // pane that keeps half of an old message out from under the header.
        let base = if stacked { STACKED } else { ROW };
        let slots = (body.h / base).round().max(1.);
        self.height = (body.h / slots).clamp(base * 0.87, base * 1.26);
        let first = events.first().map_or(0, |e| e.seq);
        if self.first != 0 {
            self.offset -= first.saturating_sub(self.first) as f32;
        }
        self.first = first;
        let visible = if body.h / slots == self.height {
            slots
        } else {
            body.h / self.height
        };
        self.limit = (events.len() as f32 - visible).max(0.);
        self.following |= running;
        if self.following && !self.paused {
            self.offset = self.limit;
        } else if self.reveal
            && let Some(detail) = &self.detail
        {
            let n = detail.event.seq.saturating_sub(first) as f32;
            self.offset = self.offset.min(n).max(n + 1. - visible);
        }
        self.reveal = false;
        self.offset = self.offset.clamp(0., self.limit);
        self.header(ui, area, res, running);
        if !stacked {
            let labels = r(area.x, area.y + BAR, area.w, 25.);
            ui.fill(labels, Color::hex(0xf5f6fb).alpha(0.78), 0.);
            for (cell, caption) in
                columns(labels)
                    .into_iter()
                    .zip(["#", "到达", "间隔", "事件", "数据预览"])
            {
                ui.text(cell, caption, 11.8, MUTED, true);
            }
        }
        ui.line(body.x, body.y - 1., body.w);
        if body.h <= 0. {
            return;
        }
        ui.clip = ui.clip.intersect(body);
        if events.is_empty() {
            super::placeholder(
                ui,
                body,
                if running {
                    "等待首个事件…"
                } else {
                    "未收到事件"
                },
                "list",
            );
            return;
        }
        let start = self.offset.floor() as usize;
        let end = ((self.offset + visible).ceil() as usize).min(events.len());
        self.previews
            .retain(|seq, _| (start..end).contains(&seq.saturating_sub(first)) && *seq >= first);
        for (i, event) in events.iter().enumerate().take(end).skip(start) {
            let y = body.y + (i as f32 - self.offset) * self.height;
            let row = r(body.x, y, body.w, self.height);
            let selected = self
                .detail
                .as_ref()
                .is_some_and(|d| d.event.seq == event.seq);
            let summary = self
                .previews
                .entry(event.seq)
                .or_insert_with(|| summary(&event.data));
            draw_event(ui, row, event, summary, selected, stacked);
        }
        ui.scrollbar(
            body,
            events.len() as f32 * self.height,
            self.offset * self.height,
        );
    }

    fn header(&self, ui: &mut Ui<'_, '_>, area: Rect, res: &Response, running: bool) {
        let log = &res.stream;
        let y = area.y + 4.;
        let right = area.right() - 8.;
        let left = area.x + 12.;
        let timed = running || self.limit > 0.;
        let enabled = running && !self.paused;
        let color = if !res.error.is_empty() {
            RED
        } else if running {
            GREEN
        } else {
            ACCENT
        };
        ui.fill(r(left, y + 11., 6., 6.), color, 3.);
        let controls = timed && area.w >= 240.;
        let end = if controls { right - 109. } else { right };
        let head = r(left + 13., y, end - left - 13., 28.);
        let label = format!("SSE    {} 条", log.total);
        ui.text(head, &label, 12.7, INK, true);
        let x = head.x + ui.width(&label, 12.7).ceil() + 12.;
        let tip = if log.dropped > 0 {
            format!("保留最近 {} 条", log.events.len())
        } else if res.truncated {
            "响应已截断".into()
        } else {
            String::new()
        };
        if !tip.is_empty() {
            let badge = r(x, y, end - x - 3., 28.);
            ui.icon(r(x, y + 7., 14., 14.), "alert", Color::hex(0x9a5e14));
            if ui.width(&tip, 11.8) + 20. < badge.w {
                ui.text(r(x + 19., y, badge.w - 19., 28.), &tip, 11.8, MUTED, false);
            }
            if ui.hover(head) {
                ui.io.hint = tip;
            }
        } else if end - x > 230. {
            ui.text(
                r(x, y, end - x, 28.),
                "从发送开始计时   ·   点击事件查看详情",
                11.8,
                MUTED,
                false,
            );
        }
        if controls {
            ui.tool(
                r(right - 106., y, 26., 28.),
                "up",
                action(Action::First),
                "定位首条事件",
            );
            let (caption, event) = match (running, enabled) {
                (_, true) => ("暂停跟随", Action::Pause),
                (true, _) => ("继续跟随", Action::Latest),
                _ => ("定位末条", Action::Latest),
            };
            let button = r(right - 76., y + 1., 76., 26.);
            let hot = ui.hover(button);
            if hot || enabled {
                ui.fill(button, PALE.alpha(if hot { 1. } else { 0.7 }), 8.);
            }
            let c = if hot || enabled { ACCENT } else { MUTED };
            if enabled {
                for offset in [10., 15.] {
                    ui.fill(r(button.x + offset, y + 9., 2., 10.), c, 1.);
                }
            } else {
                ui.icon(r(button.x + 6., y + 7., 14., 14.), "down", c);
            }
            ui.text(r(button.x + 24., y, 52., 28.), caption, 12., c, false);
            ui.hit(button, action(event));
        }
    }
}

fn columns(row: Rect) -> [Rect; 5] {
    let mut x = row.x + 14.;
    let event = (row.w * 0.26).clamp(150., 274.);
    let data = row.w - 14. - 47. - 86. - 79. - event - 30.;
    [47., 86., 79., event, data].map(|w| {
        let cell = r(x, row.y, w, row.h);
        x += w;
        cell
    })
}

fn event_color(event: &Event) -> Color {
    let name = &event.name;
    if event.truncated || name.contains("error") || name.contains("failed") {
        RED
    } else if name == "done" || name.ends_with(".completed") || name.ends_with("_stop") {
        GREEN
    } else if name.contains("delta") || name == "message" {
        BLUE
    } else if name == "heartbeat" || name == "ping" {
        MUTED
    } else {
        ACCENT
    }
}

// Lifecycle messages often repeat a complete response envelope. Surface the
// model, tool or status so the last few rows remain useful after completion.
fn lifecycle(v: &Value) -> Option<String> {
    let node = match v.get("type").and_then(Value::as_str) {
        Some("response.output_item.added" | "response.output_item.done") => v.get("item")?,
        Some("message_start") => v.get("message")?,
        Some(s) if s.starts_with("response.") => v.get("response")?,
        _ if v["choices"].as_array().is_some_and(Vec::is_empty) => v,
        _ => return None,
    };
    if let Some(error) = node.pointer("/error/message").and_then(Value::as_str) {
        return Some(error.to_owned());
    }
    let mut label = ["model", "name", "role", "status"]
        .into_iter()
        .filter_map(|key| node.get(key)?.as_str())
        .collect::<Vec<_>>()
        .join("  ·  ");
    if let Some(tokens) = node.pointer("/usage/total_tokens").and_then(Value::as_u64) {
        if !label.is_empty() {
            label.push_str("  ·  ");
        }
        let _ = write!(label, "{tokens} tokens");
    }
    (!label.is_empty()).then_some(label)
}

// Avoid decoding a large inline image, full response envelope or tool result
// to produce a one-line summary. The inspector always uses the original data.
fn summary(data: &str) -> String {
    let parsed = (data.len() <= 8192 && data.trim_start().starts_with('{'))
        .then(|| serde_json::from_str::<Value>(data).ok())
        .flatten();
    let label = parsed.as_ref().and_then(lifecycle);
    let s = parsed
        .as_ref()
        .and_then(|v| {
            [
                "/delta",
                "/delta/text",
                "/delta/thinking",
                "/delta/partial_json",
                "/delta/stop_reason",
                "/choices/0/delta/content",
                "/choices/0/delta/reasoning_content",
                "/choices/0/delta/tool_calls/0/function/arguments",
                "/choices/0/delta/tool_calls/0/function/name",
                "/choices/0/delta/role",
                "/choices/0/finish_reason",
                "/candidates/0/content/parts/0/text",
                "/content_block/name",
                "/content_block/type",
                "/part/text",
                "/part/type",
                "/error/message",
                "/message",
                "/text",
            ]
            .iter()
            .find_map(|path| {
                v.pointer(path)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            })
        })
        .or(label.as_deref())
        .unwrap_or(data);
    if s.is_empty() {
        return "（空）".to_owned();
    }
    let mut brief = s[..s.floor_char_boundary(320)]
        .replace(['\r', '\n'], "↵")
        .replace('\t', "⇥");
    if brief.trim().is_empty() {
        brief = brief.replace(' ', "␣");
    }
    if s.len() > 320 {
        brief.push('…');
    }
    brief
}

fn event_name(ui: &mut Ui<'_, '_>, b: Rect, e: &Event) {
    let color = event_color(e);
    let name = &e.name[..e.name.floor_char_boundary(256)];
    let text = folio_cpui::truncate_middle(name, (b.w - 16.).max(1.), |s| ui.width(s, 11.9));
    let width = (ui.width(&text, 11.9).ceil() + 14.).min(b.w);
    let chip = r(b.x, b.y + (b.h - 20.) * 0.5, width, 20.);
    ui.fill(chip, color.alpha(0.095), 6.);
    ui.center(chip, &text, 11.9, color, false);
    if ui.hover(chip) && text != name {
        ui.io.hint = name.to_owned();
    }
}

fn draw_event(
    ui: &mut Ui<'_, '_>,
    row: Rect,
    event: &Arc<Event>,
    preview: &str,
    selected: bool,
    stacked: bool,
) {
    let hot = ui.hover(row);
    if hot || selected {
        ui.fill(
            row.inset(5., 1.),
            PALE.alpha(if selected { 0.92 } else { 0.58 }),
            8.,
        );
    } else {
        ui.line(row.x + 12., row.bottom() - 1., row.w - 24.);
    }
    ui.hit(row, action(Action::Open(event.clone())));
    let elapsed = format!("{} ms", event.elapsed_ms);
    let delta = if event.seq == 1 {
        "—".into()
    } else {
        format!("+{} ms", event.delta_ms)
    };
    let (seq, name, data) = if stacked {
        let right = row.right() - 12.;
        let stamp = if row.w >= 300. {
            format!("{elapsed}   {delta}")
        } else {
            elapsed
        };
        let width = ui.width(&stamp, 11.5).ceil() + 1.;
        let at = right - width;
        let seq = r(row.x + 12., row.y + row.h * 0.5 - 22., 42., 23.);
        let name = r(seq.right(), seq.y, (at - seq.right() - 7.).max(0.), seq.h);
        ui.text(r(at, seq.y, width, seq.h), &stamp, 11.5, MUTED, false);
        (seq, name, r(seq.x, seq.y + 21., row.w - 46., 22.))
    } else {
        let [seq, at, dt, name, data] = columns(row);
        ui.mono(at, &elapsed, 12.1, INK, false);
        ui.mono(dt, &delta, 12.1, MUTED, false);
        (seq, r(name.x, name.y, name.w - 8., name.h), data)
    };
    ui.text(
        seq,
        &format!("#{}", event.seq),
        11.8,
        if selected { ACCENT } else { MUTED },
        false,
    );
    event_name(ui, name, event);
    let text = folio_cpui::truncate_end(preview, data.w - 5., |s| ui.width(s, 12.6));
    ui.text(data, &text, 12.6, INK, false);
    if hot && !event.truncated && !event.data.is_empty() && event.data.len() <= 8192 {
        let button = r(row.right() - 34., data.y + (data.h - 24.) * 0.5, 26., 24.);
        ui.tool(
            button,
            "copy",
            A::Copy(event.data.clone()),
            "复制事件原始数据",
        );
    } else if event.truncated {
        ui.icon(
            r(row.right() - 26., data.y + (data.h - 14.) * 0.5, 14., 14.),
            "alert",
            RED,
        );
    }
}

impl Detail {
    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect, split: bool) {
        let e = &self.event;
        let top = area.y + 4.;
        let right = area.right() - 9.;
        let back = r(area.x + 6., top, 26., 28.);
        ui.tool(
            back,
            if split { "close" } else { "left" },
            action(Action::Close),
            "返回事件列表",
        );
        let mut end = right - 29.;
        if !e.data.is_empty() {
            ui.tool(
                r(end, top, 28., 28.),
                "copy",
                action(Action::Copy),
                if self.raw {
                    "复制原始数据"
                } else {
                    "复制格式化数据"
                },
            );
        }
        if self.pretty.is_some() {
            end -= 108.;
            let tray = r(end, top + 1., 104., 26.);
            ui.fill(tray, Color::hex(0xf5f6fb), 9.);
            let cells = [
                (r(tray.x + 2., top + 3., 56., 22.), "格式化"),
                (r(tray.x + 58., top + 3., 44., 22.), "原文"),
            ];
            let selected = ui.slide("event-format", cells[usize::from(self.raw)].0);
            ui.fill(selected, PALE, 7.);
            for (n, (cell, label)) in cells.into_iter().enumerate() {
                let raw = n == 1;
                let on = self.raw == raw;
                ui.center(
                    cell,
                    label,
                    12.,
                    if on || ui.hover(cell) { ACCENT } else { MUTED },
                    on,
                );
                ui.hit(cell, action(Action::Raw(raw)));
            }
        }
        let sequence = format!("#{}", e.seq);
        let w = ui.width(&sequence, 12.4).ceil() + 7.;
        let seq = r(back.right() + 3., top, w, 28.);
        ui.text(seq, &sequence, 12.4, INK, true);
        let name = r(seq.right(), top, end - seq.right() - 6., 28.);
        if name.w > 36. {
            event_name(ui, name, e);
        }
        let mut meta = r(area.x + 14., area.y + BAR, area.w - 26., 24.);
        ui.line(area.x, meta.bottom(), area.w);
        let code = r(
            area.x,
            meta.bottom() + 5.,
            area.w,
            area.bottom() - meta.bottom() - 5.,
        );
        let data = if self.raw {
            &e.data
        } else {
            self.pretty.as_ref().unwrap_or(&e.data)
        };
        if code.h > 0. {
            if data.is_empty() {
                super::placeholder(ui, code, "此事件没有数据", "braces");
            } else {
                self.preview
                    .paint(ui, code, data, true, &mut 0., &mut self.y);
            }
        }
        if e.truncated || self.preview.clipped {
            let (caption, hint) = if e.truncated {
                ("已截断", "事件已截断，复制仅包含已保留的数据")
            } else {
                ("部分预览", "仅展示部分内容，复制可获取全部数据")
            };
            let alert = r(meta.right() - 54., meta.y, 54., meta.h);
            ui.center(alert, caption, 11.8, Color::hex(0x9a5e14), true);
            if ui.hover(alert) {
                ui.io.hint = hint.into();
            }
            meta.w -= 58.;
        }
        let mut info = format!("{} ms", e.elapsed_ms);
        if e.seq > 1 {
            let _ = write!(info, "    +{} ms", e.delta_ms);
        }
        let _ = write!(info, "    ·    {}", super::bytes(e.data.len()));
        if !e.id.is_empty() {
            let _ = write!(
                info,
                "    ·    ID  {}",
                &e.id[..e.id.floor_char_boundary(256)]
            );
        }
        let shown = folio_cpui::truncate_end(&info, meta.w, |s| ui.width(s, 11.9));
        ui.text(meta, &shown, 11.9, MUTED, false);
        if ui.hover(meta) {
            ui.io.hint = info;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_render::Renderer;

    fn stream(count: usize) -> Response {
        let mut res = Response::default();
        let log = &mut res.stream;
        log.total = count;
        log.events = (1..=count).map(|seq| Arc::new(Event {
            seq,
            elapsed_ms: 264 + seq as u64 * 73,
            delta_ms: if seq == 1 { 0 } else { 73 },
            name: "response.output_text.delta".to_owned(),
            id: format!("evt_{seq}"),
            data: format!(r#"{{"type":"response.output_text.delta","delta":"你好，ApiKit 👋","sequence_number":{seq}}}"#),
            truncated: false,
        })).collect();
        res
    }

    #[test]
    fn summaries_are_bounded_and_preserve_visible_escapes() {
        for (data, expected) in [
            (
                r#"{"type":"response.completed","response":{"model":"demo","status":"completed","usage":{"total_tokens":160}}}"#,
                "demo  ·  completed  ·  160 tokens",
            ),
            (
                r#"{"type":"response.output_item.done","item":{"name":"get_products","status":"completed"}}"#,
                "get_products  ·  completed",
            ),
            (
                r#"{"type":"response.failed","response":{"status":"failed","error":{"message":"服务不可用"}}}"#,
                "服务不可用",
            ),
            (
                r#"{"choices":[{"delta":{"content":"Hello\n!"}}]}"#,
                "Hello↵!",
            ),
            (r#"{"delta":{"text":"片段"}}"#, "片段"),
            (r#"{"delta":"你好 👋"}"#, "你好 👋"),
            (
                r#"{"candidates":[{"content":{"parts":[{"text":"Gemini"}]}}]}"#,
                "Gemini",
            ),
            ("bad\ndata", "bad↵data"),
            ("[DONE]", "[DONE]"),
        ] {
            assert_eq!(summary(data), expected);
        }
        let s = summary(&"好".repeat(1 << 16));
        assert!(s.ends_with('…') && s.len() < 324);
    }

    #[test]
    fn inspector_pins_one_event_and_copies_either_representation() {
        let mut res = stream(3);
        let mut panel = Events::default();
        let event = res.stream.events[1].clone();
        let log = panel.text(&res);
        assert!(log.contains("#2  410 ms  +73 ms  response.output_text.delta  id=evt_2"));
        panel.apply(Action::Open(event.clone()));
        res.stream.events.drain(..2);
        res.stream.dropped = 2;
        assert!(
            panel
                .text(&res)
                .contains("\n  \"delta\": \"你好，ApiKit 👋\"")
        );
        panel.apply(Action::Raw(true));
        assert_eq!(panel.text(&res), event.data);
        panel.apply(Action::Close);
        assert!(!panel.text(&res).contains("evt_2"));
        let original = "测".repeat(50_000);
        panel.apply(Action::Open(Arc::new(Event {
            data: original.clone(),
            ..Event::default()
        })));
        assert_eq!(panel.text(&res), original);
    }

    fn render(
        panel: &mut Events,
        res: &Response,
        area: Rect,
        running: bool,
        compact: bool,
    ) -> Interact {
        let mut io = Interact::default();
        let mut renderer = Renderer::offscreen(920., 340., 1., WHITE, None, None).unwrap();
        assert!(renderer.draw(|f| {
            let clip = f.bounds();
            let mut ui = Ui {
                f,
                mouse: (-1., -1.),
                clip,
                io: &mut io,
            };
            panel.draw(&mut ui, area, res, running, compact);
            assert_eq!(ui.clip, clip);
        }));
        io
    }

    #[test]
    fn follows_without_materializing_the_log_and_preserves_anchor_when_it_rolls() {
        let mut res = stream(4096);
        let mut panel = Events::default();
        let area = r(40., 20., 680., 221.);
        let io = render(&mut panel, &res, area, true, false);
        assert_eq!(panel.previews.len(), 5);
        assert_eq!(panel.offset, 4091.);
        assert!(io.hits.rect_of(&action(Action::Pause)).is_some());
        assert!(
            io.hits
                .rect_of(&action(Action::Open(res.stream.events[0].clone())))
                .is_none()
        );
        assert!(!panel.wheel(0., 100., 0., 20.));
        assert!(panel.wheel(60., 100., 0., -2. * ROW));
        let anchor = panel.first + panel.offset as usize;
        res.stream.events.remove(0);
        res.stream.dropped = 1;
        let io = render(&mut panel, &res, area, true, false);
        assert_eq!(panel.first + panel.offset as usize, anchor);
        assert!(io.hits.rect_of(&action(Action::Latest)).is_some());
        panel.apply(Action::Latest);
        render(&mut panel, &res, area, false, false);
        assert_eq!(panel.offset, panel.limit);
    }

    #[test]
    fn compact_and_split_inspectors_route_wheel_and_copy_independently() {
        let res = stream(14);
        let mut panel = Events::default();
        let event = res.stream.events[0].clone();
        let compact = r(24., 10., 340., 200.);
        let io = render(&mut panel, &res, compact, false, true);
        let hit = action(Action::Open(event.clone()));
        assert!(io.hits.rect_of(&hit).is_some());
        panel.apply(Action::Open(event));
        let io = render(&mut panel, &res, compact, false, true);
        for a in [Action::Raw(true), Action::Close, Action::Copy] {
            assert!(io.hits.rect_of(&action(a)).is_some());
        }
        assert!(io.hits.rect_of(&hit).is_none());
        assert!(panel.wheel(100., 100., 0., 12.));
        assert_eq!(panel.detail.as_ref().unwrap().y, 12.);
        assert_eq!(panel.offset, 0.);
        let _theme = crate::theme::enter(1.);
        let io = render(&mut panel, &res, r(24., 10., 680., 200.), true, false);
        assert!(io.hits.rect_of(&hit).is_some());
        assert!(panel.wheel(100., 100., 0., panel.height));
        assert_eq!(panel.offset, 1.);
        assert!(panel.wheel(480., 100., 0., 18.));
        assert_eq!(panel.offset, 1.);
        panel.hide();
        assert!(!panel.wheel(480., 100., 0., 18.));
    }
}
