use super::*;
use apikit_core::store;

const AUTH: [(&str, &str, f32); 4] = [
    ("none", "No Auth", 79.),
    ("bearer", "Bearer Token", 112.),
    ("basic", "Basic Auth", 98.),
    ("api-key", "API Key", 77.),
];
pub(super) fn set_auth(req: &mut Request, kind: &str) {
    if req.auth_kind != kind {
        // Never silently transmit a credential via a different header or scheme.
        req.auth_kind = kind.into();
        req.auth_key = if kind == "api-key" {
            "X-API-Key".into()
        } else {
            String::new()
        };
        req.auth_value.clear();
    }
}

pub(super) fn auth_height(req: &Request) -> f32 {
    if matches!(req.auth_kind.as_str(), "api-key" | "basic") {
        180.
    } else {
        132.
    }
}

pub(super) fn auth(ui: &mut Ui<'_, '_>, area: Rect, req: &Request) {
    let mut x = area.x;
    for (kind, name, w) in AUTH {
        pill(
            ui,
            r(x, area.y + 11., w, 28.),
            name,
            req.auth_kind == kind || (req.auth_kind.is_empty() && kind == "none"),
            Action::AuthKind(kind),
        );
        x += w + 4.;
    }
    let mut y = area.y + 54.;
    let x = area.x;
    let w = (area.w - 100.).min(540.);
    let kind = req.auth_kind.as_str();
    if matches!(kind, "none" | "") {
        ui.icon(r(x + 3., y + 7., 17., 17.), "info", SOFT);
        ui.text(
            r(x + 28., y, area.w - 28., 32.),
            "未配置鉴权。手动添加的请求头和 Cookie 仍会发送。",
            13.,
            MUTED,
            false,
        );
        return;
    }
    if matches!(kind, "basic" | "api-key") {
        let (label, hint) = if kind == "basic" {
            ("用户名", "Username")
        } else {
            ("请求头名称", "X-API-Key")
        };
        ui.text(r(x, y, 96., 34.), label, 13., INK, true);
        edit_box(
            ui,
            r(x + 100., y, w, 34.),
            Field::Username,
            &req.auth_key,
            hint,
            false,
            false,
        );
        y += 44.;
    }
    let (label, placeholder) = match kind {
        "basic" => ("密码", "请输入密码或 {{password}}"),
        "api-key" => ("密钥", "请输入密钥或 {{apiKey}}"),
        _ => ("Token", "请输入令牌或 {{token}}"),
    };
    let (value, hint) = if req.auth_value == store::PRIVATE {
        ("", "请重新输入私密值")
    } else {
        (req.auth_value.as_str(), placeholder)
    };
    ui.text(r(x, y, 96., 34.), label, 13., INK, true);
    edit_box(
        ui,
        r(x + 100., y, w, 34.),
        Field::Credential,
        value,
        hint,
        false,
        true,
    );
    ui.icon(r(x + 100., y + 46., 14., 14.), "lock", SOFT);
    ui.text(
        r(x + 121., y + 39., area.w - 121., 28.),
        "私密值仅在当前会话生效。切换鉴权方式将清空凭据。",
        12.,
        MUTED,
        false,
    );
}

pub(super) fn settings(ui: &mut Ui<'_, '_>, area: Rect, req: &Request) {
    let x = area.x;
    let y = area.y + 8.;
    for (idx, label) in ["请求超时", "自动跟随重定向", "证书验证"]
        .into_iter()
        .enumerate()
    {
        let yy = y + idx as f32 * 48.;
        ui.text(r(x, yy, 128., 48.), label, 13.5, INK, true);
        if idx < 2 {
            ui.line(x, yy + 47., area.w);
        }
    }
    edit_box(
        ui,
        r(x + 140., y + 8., 105., 32.),
        Field::Timeout,
        &req.timeout_ms.to_string(),
        "30000",
        false,
        false,
    );
    let (hint, color) = ms_hint(
        ui,
        Field::Timeout,
        req.timeout_ms,
        if area.w < 500. {
            "ms    0 使用默认值 30 秒"
        } else {
            "ms    0 使用默认值 30 秒，最长 24 小时"
        },
    );
    ui.text(r(x + 256., y, area.w - 256., 48.), hint, 12.5, color, false);
    let sw = r(x + 140., y + 61., 39., 22.);
    let track = if req.follow {
        ACCENT
    } else {
        Color::hex(0xcbd1da)
    };
    ui.fill(sw, track, 11.);
    let knob = ui.slide("follow", r(if req.follow { 19. } else { 2. }, 2., 18., 18.));
    ui.fill(
        r(sw.x + knob.x, sw.y + knob.y, knob.w, knob.h),
        Color::hex(0xfefeff),
        9.,
    );

    if ui.hover(sw) {
        ui.border(sw.inset(-2., -2.), ACCENT.alpha(0.25), 13.);
    }
    ui.hit(sw.inset(-4., -6.), A::Req(Action::Follow));
    ui.text(
        r(x + 193., y + 48., area.w - 193., 48.),
        "仅允许安全的同源跳转",
        12.5,
        MUTED,
        false,
    );
    ui.icon(r(x + 140., y + 112., 16., 16.), "check_circle", GREEN);
    ui.text(
        r(x + 164., y + 96., area.w - 164., 48.),
        "已开启 HTTPS 证书校验",
        12.5,
        MUTED,
        false,
    );
}

pub(super) fn design(ui: &mut Ui<'_, '_>, area: Rect, req: &Request) {
    let x = area.x;
    let y = area.y + 12.;
    let schema = r(area.right() - 108., y, 108., 34.);
    ui.button(
        schema,
        "字段设计",
        "layers",
        false,
        A::Schema(crate::schema::Action::Open),
    );
    if ui.hover(schema) {
        ui.io.hint = "编辑响应结构，或根据响应示例生成字段".into();
    }
    let w = (schema.x - area.x - 28.) * 0.5;
    for (idx, label, field, value, hint) in [
        (
            0,
            "接口名称",
            Field::Name,
            req.name.as_str(),
            "如：查询商品列表",
        ),
        (1, "所属目录", Field::Folder, req.folder.as_str(), "未分组"),
    ] {
        let base = x + (w + 16.) * idx as f32;
        ui.text(r(base, y, 72., 34.), label, 13., INK, true);
        edit_box(
            ui,
            r(base + 73., y, w - 73., 34.),
            field,
            value,
            hint,
            false,
            false,
        );
    }
    ui.text(r(x, y + 47., 72., 34.), "接口说明", 13., INK, true);
    edit_box(
        ui,
        r(x + 73., y + 47., area.w - 73., 68.),
        Field::Description,
        &req.description,
        "接口用途、参数约束或使用说明",
        true,
        false,
    );
    ui.text(r(x, y + 128., 72., 34.), "响应示例", 13., INK, true);
    edit_box(
        ui,
        r(x + 73., y + 128., area.w - 73., 136.),
        Field::Example,
        &req.example,
        "添加脱敏后的示例内容",
        true,
        false,
    );
    let top = y + 277.;
    ui.text(r(x, top, 72., 33.), "响应结构", 13., INK, true);
    edit_box(
        ui,
        r(x + 73., top, area.w - 73., 127.),
        Field::Schema,
        &req.schema,
        "输入 JSON Schema，或从左侧引用数据模型",
        true,
        false,
    );
    let picker = r(x, top + 37., 66., 28.);
    let hover = ui.hover(picker);
    ui.fill(picker, if hover { PALE } else { ACCENT.alpha(0.07) }, 9.);
    ui.center(
        picker,
        if req.schema.trim().is_empty() {
            "引用模型"
        } else {
            "替换结构"
        },
        12.5,
        ACCENT,
        true,
    );
    ui.hit(picker, A::Resource(crate::resources::Action::SchemaMenu));
    if hover {
        ui.io.hint = "选择项目内的数据模型，替换当前响应结构".into();
    }
}

// Bound the preview independently of the stored example. Use Unicode scalar
// widths conservatively so long, single-line JSON can be read in narrow tabs.
fn doc_rows(req: &Request, w: f32, mut visit: impl FnMut(&str, u8)) {
    let mut budget = 16384usize;
    let cap = (w / 8.35).floor().max(16.) as usize;
    let (url, _) = req.url.split_once('?').unwrap_or((&req.url, ""));
    for (kind, label, value) in [
        (0, "", url),
        (1, "接口说明", req.description.as_str()),
        (2, "响应示例", req.example.as_str()),
        (2, "响应结构", req.schema.as_str()),
    ] {
        if kind == 2 && value.is_empty() {
            continue;
        }
        if !label.is_empty() {
            visit(label, 3);
        }
        if value.is_empty() {
            visit(
                if kind == 0 {
                    "尚未设置路径"
                } else {
                    "暂无说明，可在设计页添加"
                },
                1,
            );
            continue;
        }
        let truncated = value.len() > budget;
        let safe = &value[..value.floor_char_boundary(budget.min(value.len()))];
        budget -= safe.len();
        for line in safe.lines() {
            let mut from = 0;
            let mut width = 0;
            let max = if kind == 0 {
                cap.saturating_sub(12).max(8)
            } else {
                cap
            };
            for (i, ch) in line.char_indices() {
                let cost = if ch.is_ascii() { 1 } else { 2 };
                if width + cost > max {
                    visit(&line[from..i], kind);
                    from = i;
                    width = 0;
                }
                width += cost;
            }
            visit(&line[from..], kind);
        }
        if truncated || budget == 0 {
            visit("内容较长，仅预览前 16 KiB。", 1);
            break;
        }
    }
}

pub(super) fn doc_height(req: &Request, w: f32) -> f32 {
    let mut h = 62.;
    doc_rows(req, w, |_, kind| h += if kind == 3 { 34. } else { 22. });
    h
}

pub(super) fn doc(ui: &mut Ui<'_, '_>, area: Rect, req: &Request) {
    let x = area.x;
    let mut y = area.y + 5.;
    ui.text(
        r(x, y, area.w, 36.),
        if req.name.is_empty() {
            "未命名接口"
        } else {
            &req.name
        },
        16.,
        INK,
        true,
    );
    y += 37.;
    ui.text(
        r(x, y, 73., 22.),
        &req.method,
        13.,
        method_color(&req.method),
        true,
    );
    doc_rows(req, area.w, |text, kind| {
        let h = if kind == 3 { 34. } else { 22. };
        if y + h >= ui.clip.y && y < ui.clip.bottom() {
            let line = r(x, y, area.w, h);
            match kind {
                0 => ui.mono(r(x + 75., y, area.w - 75., h), text, 13., ACCENT, false),
                3 => ui.text(line, text, 13.5, INK, true),
                2 => ui.mono(line, text, 12.8, BLUE, false),
                _ => ui.text(line, text, 13., MUTED, false),
            }
        }
        y += h;
    });
}
