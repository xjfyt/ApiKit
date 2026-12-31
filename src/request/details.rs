pub(super) mod design;
pub(super) mod preview;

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
