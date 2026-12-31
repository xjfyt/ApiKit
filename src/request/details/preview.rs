//! Documentation for the unsaved request. The cached preview never retains
//! request values, file bindings, auth material or a raw response.
use crate::ui::*;
use apikit_core::{Project, Request, Row, store};
use serde_json::Value;

mod fields;
use fields::Table;
#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(crate) struct Preview {
    method: String,
    name: String,
    route: String,
    description: Vec<String>,
    request: Table,
    response: Table,
    params: Table,
    validate: bool,
    sample: Vec<String>,
    side_by_side: bool,
}

fn short(text: &str, n: usize) -> &str {
    &text[..text.floor_char_boundary(n.min(text.len()))]
}

fn note(text: &str) -> String {
    if text.len() > 4096 {
        return "说明超过 4 KiB，暂不预览".into();
    }
    let value = text.trim();
    if value.contains(store::PRIVATE) {
        return "•••".into();
    }
    if value.contains([':', '=', '<']) {
        store::redact(&Request {
            description: value.into(),
            ..Default::default()
        })
        .description
        .replace(store::PRIVATE, "•••")
    } else {
        value.into()
    }
}

fn lines(text: &str, width: f32, max: usize) -> Vec<String> {
    let mut rows = vec![];
    let cap = (width / 8.25).floor().max(12.) as usize;
    for line in text.lines() {
        let mut start = 0;
        let mut n = 0;
        for (i, ch) in line.char_indices() {
            let cost = if ch.is_ascii() { 1 } else { 2 };
            if n + cost > cap {
                rows.push(line[start..i].to_owned());
                start = i;
                n = 0;
            }
            if rows.len() >= max {
                break;
            }
            n += cost;
        }
        if rows.len() >= max {
            rows.push("…".into());
            break;
        }
        rows.push(line[start..].to_owned());
    }
    rows
}

// Use the same key redaction as exports. In addition hide values marked as
// private by a linked model, regardless of their depth or array position.
fn sample(req: &Request, response: &Table, project: &Project, w: f32) -> Vec<String> {
    let text = &req.example;
    if text.len() > 16384 {
        return vec!["示例超过 16 KiB，可在设计页查看原文".into()];
    }
    if text.trim().is_empty() {
        return vec![];
    }
    if !response.notice.is_empty() {
        return vec!["响应结构未能完整解析，已隐藏示例".into()];
    }
    let safe = store::redact_with_models(
        &Request {
            example: text.clone(),
            schema: req.schema.clone(),
            ..Default::default()
        },
        &project.models,
    );
    let Ok(mut value @ (Value::Object(_) | Value::Array(_))) =
        serde_json::from_str::<Value>(&safe.example)
    else {
        return vec!["仅预览 JSON 对象或数组，请在设计页查看原文".into()];
    };
    fn mask(value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (k, v) in map {
                    if k.eq_ignore_ascii_case("key") {
                        *v = "•••".into();
                    } else {
                        mask(v);
                    }
                }
            }
            Value::Array(values) => {
                for item in values {
                    mask(item);
                }
            }
            Value::String(s)
                if s.split_once(' ').is_some_and(|(scheme, _)| {
                    scheme.eq_ignore_ascii_case("bearer") || scheme.eq_ignore_ascii_case("basic")
                }) =>
            {
                *s = "•••".into()
            }
            Value::String(s) if s.contains([':', '=', '<']) || s.contains(store::PRIVATE) => {
                *s = note(s)
            }
            _ => (),
        }
    }
    mask(&mut value);
    lines(
        &serde_json::to_string_pretty(&value).unwrap_or_default(),
        w - 24.,
        128,
    )
}

const ROW: f32 = 28.;
const HEAD: f32 = 35.;
const GAP: f32 = 12.;

impl Table {
    fn height(&self) -> f32 {
        let n = self.rows.len() + usize::from(!self.notice.is_empty());
        if n == 0 {
            0.
        } else {
            HEAD + n as f32 * ROW + 5. + GAP
        }
    }
}

impl Preview {
    pub(crate) fn new(req: &Request, query: &[Row], project: &Project, width: f32) -> Self {
        let request = Table::schema(&req.request_schema, project);
        let response = Table::schema(&req.schema, project);
        let safe = store::redact(&Request {
            name: if req.name.len() > 512 {
                "接口名称较长，暂不预览".into()
            } else {
                req.name.clone()
            },
            url: if req.url.len() > 65536 {
                "地址超过 64 KiB，暂不预览".into()
            } else {
                req.url.clone()
            },
            ..Default::default()
        });
        let route = safe.url.split(['?', '#']).next().unwrap_or_default().trim();
        let side_by_side = width >= 770. && request.height() > 0. && response.height() > 0.;
        Self {
            method: short(&req.method, 12).into(),
            name: if safe.name.trim().is_empty() {
                "未命名接口".into()
            } else {
                note(&safe.name)
            },
            route: if route.is_empty() {
                "尚未设置路径".into()
            } else {
                short(route, 2048).replace(store::PRIVATE, "•••")
            },
            description: lines(&note(&req.description), width, 36),
            sample: sample(req, &response, project, width),
            request,
            response,
            params: Table::params(req, query),
            validate: req.validate_response,
            side_by_side,
        }
    }

    fn intro(&self) -> f32 {
        78. + self.description.len() as f32 * 20.
    }

    fn schemas(&self) -> f32 {
        if self.side_by_side {
            self.request.height().max(self.response.height())
        } else {
            self.request.height() + self.response.height()
        }
    }

    pub(crate) fn height(&self) -> f32 {
        self.intro()
            + self.schemas()
            + self.params.height()
            + if self.sample.is_empty() {
                if self.schemas() + self.params.height() == 0. {
                    48.
                } else {
                    0.
                }
            } else {
                60. + self.sample.len() as f32 * 20.
            }
    }

    pub(crate) fn draw(&self, ui: &mut Ui<'_, '_>, area: Rect, live: bool) {
        let (x, w, mut y) = (area.x, area.w, area.y);
        let (label, icon, action) = if live {
            ("完整预览", "book", A::Page(9))
        } else {
            ("返回设计", "edit", A::Page(8))
        };
        ui.button(
            r(area.right() - 98., y + 5., 98., 28.),
            label,
            icon,
            false,
            action,
        );
        ui.text(r(x, y, w - 106., 37.), &self.name, 16., INK, true);
        let color = method_color(&self.method);
        let width = (ui.width(&self.method, 12.) + 20.).clamp(47., 92.);
        let chip = r(x, y + 40., width, 22.);
        ui.fill(chip, color.alpha(0.1), 6.);
        ui.center(chip, &self.method, 12., color, true);
        let route = r(x + width + 10., y + 38., w - width - 10., 26.);
        ui.mono(route, &self.route, 13., INK, false);
        if ui.hover(route) {
            ui.io.hint = self.route.clone();
        }
        for (i, s) in self.description.iter().enumerate() {
            ui.text(r(x, y + 68. + i as f32 * 20., w, 20.), s, 13., MUTED, false);
        }
        y += self.intro();
        let col = if self.side_by_side { (w - GAP) / 2. } else { w };
        let (rx, ry) = if self.side_by_side {
            (x + col + GAP, y)
        } else {
            (x, y + self.request.height())
        };
        self.request.draw(
            ui,
            r(x, y, col, self.request.height()),
            "请求体",
            "upload",
            false,
        );
        self.response.draw(
            ui,
            r(rx, ry, col, self.response.height()),
            "响应体",
            "download",
            self.validate,
        );
        y += self.schemas();
        self.params.draw(
            ui,
            r(x, y, w, self.params.height()),
            "请求参数",
            "list",
            false,
        );
        y += self.params.height();
        if !self.sample.is_empty() {
            ui.icon(r(x + 2., y + 9., 16., 16.), "braces", ACCENT);
            ui.text(r(x + 25., y, w - 26., 34.), "响应示例", 13., INK, true);
            ui.fill(
                r(x, y + 35., w, self.sample.len() as f32 * 20. + 14.),
                ACCENT.alpha(0.044),
                9.,
            );
            for (i, line) in self.sample.iter().enumerate() {
                ui.mono(
                    r(x + 12., y + 42. + i as f32 * 20., w - 24., 20.),
                    line,
                    12.5,
                    INK,
                    false,
                );
            }
        } else if self.params.height() + self.schemas() == 0. {
            ui.icon(r(x, y + 9., 16., 16.), "info", SOFT);
            ui.text(
                r(x + 24., y, w - 24., 34.),
                "在设计页添加请求结构、响应结构或示例。",
                13.,
                MUTED,
                false,
            );
        }
    }
}

impl Table {
    fn draw(&self, ui: &mut Ui<'_, '_>, area: Rect, title: &str, icon: &str, validate: bool) {
        if area.h == 0. || area.y > ui.clip.bottom() || area.bottom() < ui.clip.y {
            return;
        }
        let (x, w, y) = (area.x, area.w, area.y);
        let frame = r(x, y, w, area.h - GAP);
        ui.fill(frame, WHITE.alpha(0.48), 10.);
        ui.border(frame, LINE, 10.);
        let color = if icon == "download" {
            GREEN
        } else if icon == "upload" {
            BLUE
        } else {
            ACCENT
        };
        ui.icon(r(x + 11., y + 9., 16., 16.), icon, color);
        ui.text(r(x + 34., y, 67., HEAD), title, 13., INK, true);
        let required = self.rows.iter().any(|f| f.required);
        let end = area.right() - 10.;
        let mut right = end;
        if validate {
            right -= 16.;
            ui.icon(r(right, y + 10., 15., 15.), "check_circle", GREEN);
            if ui.hover(r(right, y, 16., HEAD)) {
                ui.io.hint = "发送后自动校验响应结构".into();
            }
            right -= 8.;
        }
        if required {
            right -= 40.;
            ui.text(r(right, y, 40., HEAD), "* 必填", 11.5, RED, false);
        }
        if !self.model.is_empty() && right > x + 114. {
            let width = (ui.width(&self.model, 12.5) + 34.).min(right - x - 90.);
            let b = r(x + 85., y + 5., width, 25.);
            let mut label = b;
            if self.linked {
                ui.fill(b, color.alpha(if ui.hover(b) { 0.16 } else { 0.07 }), 7.);
                ui.icon(r(b.x + 5., b.y + 6., 13., 13.), "link", color);
                label.x += 21.;
                label.w -= 25.;
                ui.hit(
                    b,
                    A::Resource(crate::resources::Action::EditModel(self.model.clone())),
                );
            }
            ui.text(label, &self.model, 12.5, color, true);
            if ui.hover(b) {
                ui.io.hint = if self.linked {
                    format!("编辑数据模型 · {}", self.model)
                } else {
                    self.model.clone()
                };
            }
        }
        ui.line(x + 10., y + HEAD - 1., w - 20.);
        for (i, field) in self.rows.iter().enumerate() {
            let top = y + HEAD + i as f32 * ROW;
            if top > ui.clip.bottom() {
                break;
            }
            if top + ROW < ui.clip.y {
                continue;
            }
            let row = r(x + 5., top, w - 10., ROW);
            if ui.hover(row) {
                ui.fill(row, ACCENT.alpha(0.06), 6.);
                ui.io.hint = format!("{}  ·  {}    {}", field.name, field.kind, field.description);
            }
            let name_x = x + 11. + (field.depth as f32 * 14.).min(w * 0.17);
            let kind_x = x + w * 0.42;
            let desc_x = x + w * 0.66;
            if field.depth > 0 {
                ui.fill(r(name_x - 10., top + 5., 1., 9.), LINE, 0.);
                ui.fill(r(name_x - 10., top + 14., 6., 1.), LINE, 0.);
            }
            if field.required {
                ui.center(r(kind_x - 16., top + 2., 12., ROW), "*", 13., RED, true);
            }
            ui.mono(
                r(name_x, top, kind_x - name_x - 16., ROW),
                &field.name,
                12.5,
                INK,
                false,
            );
            let kind_end = if field.description.is_empty() {
                end
            } else {
                desc_x - 5.
            };
            ui.text(
                r(kind_x, top, kind_end - kind_x, ROW),
                &field.kind,
                12.,
                color,
                false,
            );
            ui.text(
                r(desc_x, top, end - desc_x, ROW),
                &field.description,
                12.,
                MUTED,
                false,
            );
        }
        if !self.notice.is_empty() {
            let top = y + HEAD + self.rows.len() as f32 * ROW;
            ui.icon(r(x + 11., top + 7., 14., 14.), "info", SOFT);
            ui.text(
                r(x + 31., top, w - 42., ROW),
                self.notice,
                12.,
                MUTED,
                false,
            );
        }
    }
}
