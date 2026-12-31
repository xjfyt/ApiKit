//! Only the event at the current cursor gets a JSON preview or text layout.
use crate::{snippets::Preview, ui::*};
use apikit_core::{Response, stream::Event};

#[derive(Default)]
pub(super) struct Frame {
    seq: Option<usize>,
    data: Option<String>,
    layout: Preview,
    area: Rect,
    offset: f32,
}

fn pretty(e: &Event) -> Option<String> {
    let raw = &e.data;
    if e.truncated || raw.len() > 16 * 1024 || !raw.trim_start().starts_with(['{', '[']) {
        return None;
    }
    let data: serde_json::Value = serde_json::from_str(raw).ok()?;
    serde_json::to_string_pretty(&data)
        .ok()
        .filter(|v| v.len() <= 32 * 1024)
}

impl Frame {
    pub fn wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        if !self.area.contains(x, y) {
            return false;
        }
        self.offset = (self.offset + dy).max(0.);
        true
    }

    pub fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect, res: &Response, count: usize) {
        self.area = area.intersect(ui.clip);
        let Some(event) = count.checked_sub(1).and_then(|i| res.stream.events.get(i)) else {
            super::placeholder(ui, area, "等待首条事件…", "clock");
            return;
        };
        if self.seq != Some(event.seq) {
            self.data = pretty(event);
            self.seq = Some(event.seq);
            self.layout = Preview::default();
            self.offset = 0.;
        }
        let y = area.y;
        let x = area.x + 7.;
        let caption = format!("#{}   {}", event.seq, event.name);
        let label = if area.w > 355. {
            format!("{} ms    +{} ms", event.elapsed_ms, event.delta_ms)
        } else {
            format!("{} ms", event.elapsed_ms)
        };
        let w = (ui.width(&label, 11.6) + 8.).min(area.w * 0.42);
        let title = r(x, y, area.w - w - 18., 26.);
        let short = folio_cpui::truncate_middle(&caption, title.w - 2., |s| ui.width(s, 12.1));
        ui.text(title, &short, 12.1, ACCENT, true);
        ui.text(r(area.right() - w, y, w, 26.), &label, 11.6, MUTED, false);
        if ui.hover(r(area.x, y, area.w, 26.)) {
            let mut hint = format!(
                "{caption}  ·  {} ms  ·  间隔 {} ms",
                event.elapsed_ms, event.delta_ms
            );
            if !event.id.is_empty() {
                hint.push_str(&format!("  ·  ID {}", event.id));
            }
            ui.io.hint = hint;
        }
        ui.line(x, y + 26., area.w - 7.);
        let code = r(area.x, y + 31., area.w, (area.h - 31.).max(0.));
        if code.h <= 0. {
            return;
        }
        let value = self.data.as_deref().unwrap_or(&event.data);
        if value.is_empty() {
            super::placeholder(ui, code, "此事件没有数据", "braces");
        } else {
            // Very large frames can contain base64 media content. Avoid
            // shaping megabytes of strings on the UI thread during playback.
            let end = value.floor_char_boundary(value.len().min(16 * 1024));
            self.layout
                .paint(ui, code, &value[..end], true, &mut 0., &mut self.offset);
            if event.truncated || self.layout.clipped || end < value.len() {
                let b = r(code.right() - 82., code.bottom() - 21., 80., 21.);
                ui.fill(b, PALE, 7.);
                ui.center(
                    b,
                    if event.truncated {
                        "已截断"
                    } else {
                        "部分预览"
                    },
                    11.8,
                    ACCENT,
                    true,
                );
                if ui.hover(b) {
                    ui.io.hint = "切换到「SSE 事件」查看已保留的帧内容".into();
                }
            }
        }
    }
}
