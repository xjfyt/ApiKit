//! Local network preferences. Edits are separate from active settings:
//! neither an incomplete address nor a just-picked file affects live requests.
use crate::{ui::*, workbench::Work};
use apikit_core::network::{Config, Mode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Endpoint,
    Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pem {
    Ca,
    Identity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Mode(Mode),
    Pick(Pem),
    Clear(Pem),
    Revert,
    Apply,
}

#[derive(Default)]
pub struct State {
    saved: Config,
    draft: Config,
    preview: bool,
}

impl State {
    pub fn new(saved: Config, preview: bool) -> Self {
        // A malformed custom endpoint must not fall back to a direct request.
        let saved = saved.normalized().unwrap_or_else(|_| Config {
            mode: Mode::Custom,
            ..Default::default()
        });
        if !preview {
            saved.install();
        }
        Self {
            draft: saved.clone(),
            saved,
            preview,
        }
    }

    pub fn saved(&self) -> &Config {
        &self.saved
    }

    pub fn label(&self) -> &'static str {
        match self.saved.mode {
            Mode::Direct => "直连",
            Mode::System => "系统代理",
            Mode::Custom if self.saved.endpoint.is_empty() => "配置有误",
            Mode::Custom => "指定代理",
        }
    }

    pub fn change(&mut self, field: Field, value: String) {
        match field {
            Field::Endpoint => self.draft.endpoint = value,
            Field::Origin => self.draft.origin = value,
        }
    }
}

pub fn apply(w: &mut Work, action: Action) -> Result<(), String> {
    match action {
        Action::Open => {
            w.command(A::Nav(3), Rect::default())?;
            w.command(A::SettingsPage(5), Rect::default())?;
        }
        Action::Mode(mode) => {
            w.network.draft.mode = mode;
            if mode != Mode::Custom {
                w.network.draft.endpoint.clear();
            }
        }
        Action::Revert => w.network.draft = w.network.saved.clone(),
        Action::Clear(kind) => {
            let conf = &mut w.network.draft;
            match kind {
                Pem::Ca => conf.ca = None,
                Pem::Identity => conf.identity = None,
            }
            if conf.ca.is_none() && conf.identity.is_none() {
                conf.origin.clear();
            }
        }
        Action::Pick(kind) => {
            let title = match kind {
                Pem::Ca => "选择受信任的 CA 证书",
                Pem::Identity => "选择包含证书链与私钥的 PEM",
            };
            if let Some(path) = rfd::FileDialog::new()
                .set_title(title)
                .add_filter("PEM", &["pem", "crt", "cer"])
                .pick_file()
            {
                match kind {
                    Pem::Ca => w.network.draft.ca = Some(path),
                    Pem::Identity => w.network.draft.identity = Some(path),
                }
            }
        }
        Action::Apply => {
            if w.running.is_some() || w.tabs.iter().any(|t| t.running.is_some()) {
                return Err("请在当前请求和自动化测试结束后应用网络设置".into());
            }
            let conf = w.network.draft.clone().normalized()?;
            conf.validate()?;
            let previous = std::mem::replace(&mut w.network.saved, conf.clone());
            if !w.network.preview {
                if let Err(err) = w.persist() {
                    w.network.saved = previous;
                    return Err(err);
                }
                conf.install();
            }
            w.network.draft = conf;
            w.notice("网络设置已应用，新请求将使用新的连接池");
        }
    }
    Ok(())
}

fn panel(ui: &mut Ui<'_, '_>, area: Rect, title: &str, heading: f32, height: f32) -> Rect {
    ui.text(
        r(area.x + 3., area.y + 3., area.w - 6., heading - 3.),
        title,
        13.,
        MUTED,
        true,
    );
    let bounds = r(area.x, area.y + heading, area.w, height);
    ui.fill(bounds, MUTED.alpha(0.045), 14.);
    ui.border(bounds, LINE.alpha(0.74), 14.);
    bounds
}

fn input(ui: &mut Ui<'_, '_>, b: Rect, title: &str, field: Field, value: &str, hint: &str) {
    ui.text(r(b.x + 17., b.y, 107., b.h), title, 13.6, INK, true);
    let edit = r(b.x + 125., b.y + (b.h - 33.) / 2., b.w - 141., 33.);
    ui.fill(edit, WHITE.alpha(0.82), 9.);
    ui.border(edit, LINE, 9.);
    ui.input(edit, F::Network(field), value, hint, false, false);
}

fn modes(ui: &mut Ui<'_, '_>, b: Rect, mode: Mode) {
    let segment = r(b.right() - 252., b.y + 13., 236., 34.);
    ui.fill(segment, MUTED.alpha(0.1), 11.);
    let options = [
        (Mode::Direct, "直连"),
        (Mode::System, "跟随系统"),
        (Mode::Custom, "自定义"),
    ];
    let cell = |i: usize| r(2. + i as f32 * 77.33, 2., 77.33, 30.);
    let place = |rect: Rect| r(segment.x + rect.x, segment.y + rect.y, rect.w, rect.h);
    let selected = options
        .iter()
        .position(|(m, _)| *m == mode)
        .unwrap_or_default();
    let thumb = ui.slide("network-mode", cell(selected));
    ui.glass(place(thumb), 9.);
    for (i, (item, title)) in options.into_iter().enumerate() {
        let rect = place(cell(i));
        let hot = ui.hover(rect);
        if hot && item != mode {
            ui.fill(rect, ACCENT.alpha(0.07), 9.);
        }
        ui.center(
            rect,
            title,
            12.8,
            if item == mode || hot { ACCENT } else { MUTED },
            item == mode,
        );
        ui.hit(rect, A::Network(Action::Mode(item)));
    }
    let mark = r(b.x + 14., b.y + 14., 31., 31.);
    ui.fill(mark, BLUE.alpha(0.11), 9.);
    ui.icon(mark.inset(6., 6.), "globe", BLUE);
    ui.text(
        r(b.x + 56., b.y + 7., b.w - 314., 24.),
        "连接方式",
        14.,
        INK,
        true,
    );
    let hint = match mode {
        Mode::Direct => "不使用请求代理",
        Mode::System => "读取环境变量与系统代理",
        Mode::Custom => "仅支持无鉴权的 HTTP(S) 代理",
    };
    ui.text(
        r(b.x + 56., b.y + 30., b.w - 314., 21.),
        hint,
        12.3,
        MUTED,
        false,
    );
}

fn file_row(ui: &mut Ui<'_, '_>, b: Rect, kind: Pem, conf: &Config) {
    ui.line(b.x + 17., b.y, b.w - 34.);
    let (title, file, hint, icon, color) = match kind {
        Pem::Ca => (
            "附加 CA",
            &conf.ca,
            "保留系统信任的根证书，可添加 PEM 证书链",
            "file",
            BLUE,
        ),
        Pem::Identity => (
            "客户端证书 · mTLS",
            &conf.identity,
            "使用包含证书链与未加密私钥的单个 PEM 文件",
            "lock",
            ACCENT,
        ),
    };
    let mark = r(b.x + 14., b.y + 16.5, 31., 31.);
    ui.fill(mark, color.alpha(0.11), 9.);
    ui.icon(mark.inset(6., 6.), icon, color);
    let choice = r(b.right() - 112., b.y + 16.5, 96., 31.);
    ui.button(
        choice,
        if file.is_some() {
            "更换文件"
        } else {
            "选择文件"
        },
        "",
        false,
        A::Network(Action::Pick(kind)),
    );
    if file.is_some() {
        ui.tool(
            r(choice.x - 39., choice.y, 31., 31.),
            "close",
            A::Network(Action::Clear(kind)),
            "移除此关联，保留本机文件",
        );
    }
    let width = b.w - if file.is_some() { 224. } else { 185. };
    let value = file.as_ref().and_then(|p| p.to_str()).unwrap_or(hint);
    let label = folio_cpui::truncate_middle(value, width, |s| ui.width(s, 12.3));
    ui.text(r(b.x + 56., b.y + 10., width, 22.), title, 14., INK, true);
    let desc = r(b.x + 56., b.y + 32., width, 20.);
    ui.text(desc, &label, 12.3, MUTED, false);
    if ui.hover(desc) && value != label {
        ui.io.hint = value.to_owned();
    }
}

pub fn draw(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    let conf = &w.network.draft;
    let custom = conf.mode == Mode::Custom;
    let compact = area.h < 543.;
    let heading = if compact { 32. } else { 40. };
    let entry_h = if compact { 49. } else { 56. };
    let proxy_h = if custom { 91. + entry_h } else { 91. };
    let total = heading * 2. + proxy_h + 244. + if compact { 59. } else { 72. };
    w.settings_y = w.settings_y.clamp(0., (total - area.h).max(0.));
    let body = r(area.x, area.y - w.settings_y, area.w, area.h);
    let proxy = panel(ui, body, "请求代理", heading, proxy_h);
    modes(ui, proxy, conf.mode);
    if custom {
        ui.line(body.x + 17., proxy.y + 60., body.w - 34.);
        input(
            ui,
            r(body.x, proxy.y + 60., body.w, entry_h),
            "代理地址",
            Field::Endpoint,
            &conf.endpoint,
            "http://127.0.0.1:7890",
        );
    }
    ui.text(
        r(body.x + 17., proxy.bottom() - 31., body.w - 34., 22.),
        "本机回环地址和 localhost 始终直连。设置仅对桌面端生效。",
        12.3,
        MUTED,
        false,
    );
    let tls = panel(
        ui,
        r(body.x, proxy.bottom(), body.w, 0.),
        "HTTPS 证书",
        heading,
        244.,
    );
    input(
        ui,
        r(tls.x, tls.y, tls.w, 59.),
        "目标地址",
        Field::Origin,
        &conf.origin,
        "https://api.example.com:8443",
    );
    for (i, kind) in [Pem::Ca, Pem::Identity].into_iter().enumerate() {
        file_row(
            ui,
            r(tls.x, tls.y + 59. + 64. * i as f32, tls.w, 64.),
            kind,
            conf,
        );
    }
    for (i, text) in [
        "证书仅绑定到指定的 HTTPS 主机和端口。此目标单独直连并验证服务端证书。",
        "仅在本机记录文件路径。证书文件更新后，请重新应用设置。",
    ]
    .into_iter()
    .enumerate()
    {
        ui.text(
            r(
                body.x + 17.,
                tls.y + 190. + i as f32 * 20.,
                body.w - 34.,
                20.,
            ),
            text,
            12.3,
            MUTED,
            false,
        );
    }
    let controls = r(body.x, tls.bottom() + 16., body.w, 34.);
    let changed = w.network.saved != *conf;
    let badge = r(controls.x + 3., controls.y + 13., 7., 7.);
    ui.fill(badge, if changed { ACCENT } else { GREEN }, 3.5);
    let label = if changed {
        "有未应用的更改".to_owned()
    } else {
        format!("当前模式 · {}", w.network.label())
    };
    ui.text(
        r(badge.right() + 8., controls.y, controls.w - 240., 34.),
        &label,
        12.7,
        MUTED,
        false,
    );
    ui.button(
        r(controls.right() - 215., controls.y, 97., 34.),
        "撤销更改",
        "",
        false,
        A::Network(Action::Revert),
    );
    ui.button(
        r(controls.right() - 106., controls.y, 106., 34.),
        "应用设置",
        "check",
        true,
        A::Network(Action::Apply),
    );
    ui.scrollbar(ui.clip.inset(3., 2.), total, w.settings_y);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_isolated_from_settings_and_custom_proxy_rejects_credentials() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut w = Work::new(rt.handle().clone(), None, true).unwrap();
        apply(&mut w, Action::Open).unwrap();
        assert_eq!((w.nav, w.settings_page), (3, 5));
        apply(&mut w, Action::Mode(Mode::Custom)).unwrap();
        w.network
            .change(Field::Endpoint, "http://user:abc@proxy.test".into());
        assert!(apply(&mut w, Action::Apply).is_err());
        assert_eq!(w.network.saved(), &Config::default());
        assert!(
            !serde_json::to_string(w.network.saved())
                .unwrap()
                .contains("abc")
        );
        w.network
            .change(Field::Endpoint, "http://127.0.0.1:7890/".into());
        apply(&mut w, Action::Apply).unwrap();
        assert_eq!(w.network.label(), "指定代理");
        assert_eq!(w.network.saved().endpoint, "http://127.0.0.1:7890");
        apply(&mut w, Action::Mode(Mode::Direct)).unwrap();
        apply(&mut w, Action::Revert).unwrap();
        assert_eq!(w.network.draft, *w.network.saved());
    }

    #[test]
    fn compact_layout_can_reach_both_pem_choosers_and_apply() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut w = Work::new(rt.handle().clone(), None, true).unwrap();
        apply(&mut w, Action::Open).unwrap();
        apply(&mut w, Action::Mode(Mode::Custom)).unwrap();
        let mut io = Interact::default();
        let mut renderer =
            folio_render::Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
        let mut paint = |w: &mut Work, io: &mut Interact| {
            renderer.invalidate();
            assert!(renderer.draw(|f| crate::view::paint(f, io, w)));
        };
        paint(&mut w, &mut io);
        assert_eq!(io.hits.rect_of(&A::Network(Action::Apply)).unwrap().h, 34.);
        for field in [Field::Endpoint, Field::Origin] {
            assert!(io.hits.rect_of(&A::Focus(F::Network(field))).is_some());
        }
        w.settings_y = f32::MAX;
        paint(&mut w, &mut io);
        for action in [
            Action::Pick(Pem::Ca),
            Action::Pick(Pem::Identity),
            Action::Apply,
            Action::Revert,
        ] {
            let hit = A::Network(action);
            let b = io.hits.rect_of(&hit).unwrap();
            assert_eq!(io.hits.at(b.x + b.w / 2., b.y + b.h / 2.), Some(&hit));
        }
    }
}
