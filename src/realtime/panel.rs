use super::{Action, Field, Phase, Realtime};
use crate::{ui::*, workbench::Work};

const PAD: f32 = 18.;
const INPUT: Color = Color::hex(0xf6f7fc);

fn act(a: Action) -> A {
    A::Realtime(a)
}

pub(super) fn history_area(area: Rect) -> Rect {
    let top = area.y + (area.h * 0.49).clamp(279., 366.);
    r(area.x + PAD, top, area.w - 2. * PAD, area.bottom() - top)
}

pub fn draw(ui: &mut Ui, area: Rect, work: &Work) {
    let state = &work.realtime;
    let log = history_area(area);
    let b = r(log.x, area.y, log.w, log.y - area.y);
    toolbar(ui, b, state);
    endpoint(ui, b, state);
    composer(ui, b, state);
    ui.line(area.x, log.y - 1., area.w);
    state.draft().history.draw(ui, log);
}

fn toolbar(ui: &mut Ui, b: Rect, s: &Realtime) {
    let top = b.y + 12.;
    let mark = r(b.x, top, 30., 30.);
    ui.fill(mark, PALE, 9.);
    ui.icon(mark.inset(6., 6.), "link", ACCENT);
    ui.text(
        r(mark.right() + 9., top, 75., 30.),
        "实时调试",
        15.,
        INK,
        true,
    );
    let bar = r(b.x + 117., top, 217., 30.);
    ui.fill(bar, Color::hex(0xf0f1f8), 12.);
    let pill = ui.slide(
        "realtime-protocol",
        r(if s.socket_io { 107. } else { 0. }, 0., 105., 26.),
    );
    ui.glass(r(bar.x + pill.x + 2., top + 2., pill.w, pill.h), 10.);
    for (socket_io, title) in [(false, "WebSocket"), (true, "Socket.IO")] {
        let item = r(
            bar.x + if socket_io { 109. } else { 2. },
            top + 2.,
            105.,
            26.,
        );
        let on = socket_io == s.socket_io;
        let ink = if on {
            ACCENT
        } else if s.active() {
            SOFT
        } else {
            MUTED
        };
        ui.center(item, title, 13., ink, on);
        if !on {
            if s.active() && ui.hover(item) {
                ui.io.hint = "断开连接后可切换协议".into();
            } else if !s.active() {
                ui.hit(item, act(Action::Protocol(socket_io)));
            }
        }
    }
    let (color, status) = match s.phase {
        Phase::Idle => (MUTED, "未连接"),
        Phase::Online => (GREEN, "已连接"),
        Phase::Connecting => (BLUE, "连接中"),
        Phase::Closing => (MUTED, "断开中"),
        Phase::Closed => (MUTED, "已断开"),
    };
    let badge = r(b.right() - 110., top + 3., 72., 24.);
    ui.fill(badge, color.alpha(0.09), 12.);
    ui.fill(r(badge.x + 11., top + 12., 6., 6.), color, 3.);
    ui.text(
        r(badge.x + 24., badge.y, 47., 24.),
        status,
        12.,
        color,
        true,
    );
    if !s.active() {
        ui.button(
            r(badge.x - 112., top, 100., 30.),
            "本机回显",
            "play",
            false,
            act(Action::Echo),
        );
    } else if s.phase == Phase::Online {
        let ping = r(badge.x - 82., top, 70., 30.);
        ui.button(ping, "Ping", "bolt", false, act(Action::Ping));
        if ui.hover(ping) {
            ui.io.hint = "发送 WebSocket Ping 帧".into();
        }
    }
    ui.tool(
        r(b.right() - 29., top, 30., 30.),
        "close",
        act(Action::Close),
        "关闭并清除本次会话",
    );
}

fn endpoint(ui: &mut Ui, b: Rect, s: &Realtime) {
    let input = r(b.x, b.y + 56., b.w - 108., 39.);
    ui.fill(input, INPUT, 12.);
    ui.border(input, LINE, 12.);
    let demo = s.sandbox.is_some();
    let icon = r(input.x + 11., input.y + 11., 17., 17.);
    ui.icon(
        icon,
        if demo { "terminal" } else { "globe" },
        if demo { ACCENT } else { MUTED },
    );
    let field = r(input.x + 30., input.y + 3., input.w - 35., 33.);
    if s.active() {
        let address = if demo {
            "127.0.0.1  ·  本机回显"
        } else {
            &s.draft().url
        };
        ui.text(field.inset(7., 0.), address, 13.4, INK, false);
    } else {
        ui.input(
            field,
            F::Realtime(Field::Url),
            &s.draft().url,
            if s.socket_io {
                "https://example.com/socket.io/"
            } else {
                "wss://example.com/events"
            },
            false,
            false,
        );
    }
    let button = r(input.right() + 10., input.y, 98., 39.);
    match s.phase {
        Phase::Online | Phase::Connecting => {
            ui.button(
                button,
                if s.phase == Phase::Online {
                    "断开"
                } else {
                    "取消"
                },
                "stop",
                false,
                act(Action::Disconnect),
            );
        }
        Phase::Closing => disabled(ui, button, "断开中"),
        Phase::Idle | Phase::Closed => {
            ui.button(button, "连接", "link", true, act(Action::Connect))
        }
    }
    ui.icon(r(b.x + 1., input.bottom() + 10., 14., 14.), "lock", MUTED);
    let note = if demo {
        "仅本机回显，未发送自定义请求头"
    } else {
        "离开此页清空记录与草稿 · 直连，使用系统根证书"
    };
    ui.text(
        r(b.x + 21., input.bottom() + 4., b.w - 242., 26.),
        note,
        12.,
        MUTED,
        false,
    );
    ui.center(
        r(b.right() - 218., input.bottom() + 4., 218., 26.),
        if s.socket_io {
            "Engine.IO 4   /   默认命名空间"
        } else {
            "不使用自定义代理或客户端证书"
        },
        12.,
        SOFT,
        false,
    );
}

fn disabled(ui: &mut Ui, b: Rect, title: &str) {
    ui.fill(b, INPUT, 11.);
    ui.border(b, LINE.alpha(0.7), 11.);
    ui.center(b, title, 13., SOFT, true);
}

fn composer(ui: &mut Ui, b: Rect, s: &Realtime) {
    let draft = s.draft();
    let y = b.y + 132.;
    let fields = draft
        .headers
        .lines()
        .filter(|v| !v.trim().is_empty())
        .count();
    let tabs = r(b.x, y, 166., 32.);
    ui.fill(tabs, INPUT, 11.);
    let pill = ui.slide(
        "realtime-editor",
        r(
            if s.headers { 73. } else { 0. },
            0.,
            if s.headers { 89. } else { 71. },
            28.,
        ),
    );
    ui.glass(r(tabs.x + 2. + pill.x, y + 2., pill.w, pill.h), 9.);
    let label = if fields == 0 {
        "握手头".into()
    } else {
        format!("握手头  {}", fields.min(999))
    };
    for (header, area, name) in [
        (false, r(b.x + 2., y + 2., 71., 28.), "消息"),
        (true, r(b.x + 75., y + 2., 89., 28.), label.as_str()),
    ] {
        let active = s.headers == header;
        ui.center(area, name, 13., if active { ACCENT } else { MUTED }, active);
        ui.hit(area, act(Action::Headers(header)));
    }
    let payload = r(b.x, y + 43., b.w, b.bottom() - y - 57.);
    ui.fill(payload, INPUT.alpha(0.65), 11.);
    ui.border(payload, LINE, 11.);
    let edit = payload.inset(4., 4.);
    if s.headers {
        ui.text(
            r(tabs.right() + 16., y, b.w - tabs.w - 18., 32.),
            "每行一项，握手字段由客户端自动添加。",
            12.5,
            MUTED,
            false,
        );
        if s.active() {
            let label = if s.sandbox.is_some() {
                "本机回显会忽略握手头，断开连接后可编辑。"
            } else {
                "连接期间已隐藏握手头，断开后可查看和编辑。"
            };
            ui.center(edit, label, 13., MUTED, false);
        } else {
            ui.input(
                edit,
                F::Realtime(Field::Headers),
                &draft.headers,
                "X-Client: desktop",
                true,
                false,
            );
        }
        return;
    }
    let submit = r(b.right() - 88., y, 88., 32.);
    if s.phase == Phase::Online {
        ui.button(submit, "发送", "send", true, act(Action::Send));
    } else {
        disabled(ui, submit, "发送");
    }
    let sample = r(submit.x - 91., y, 82., 32.);
    if draft.message.is_empty() {
        if ui.hover(sample) {
            ui.fill(sample, PALE, 9.);
        }
        ui.center(sample, "填入示例", 12.5, ACCENT, true);
        ui.hit(sample, act(Action::Sample));
    } else {
        let bytes = draft.message.len();
        ui.center(
            sample,
            &format!("{bytes} B"),
            12.,
            if bytes > 256 * 1024 { RED } else { MUTED },
            false,
        );
    }
    let help = r(tabs.right() + 16., y, sample.x - tabs.right() - 25., 32.);
    if s.socket_io {
        ui.text(r(help.x, y, 48., 32.), "事件名", 13., MUTED, false);
        let field = r(help.x + 51., y, (help.w - 51.).min(300.), 32.);
        ui.fill(field, INPUT, 9.);
        ui.border(field, LINE, 9.);
        ui.input(
            field,
            F::Realtime(Field::Event),
            &draft.event,
            "message",
            false,
            false,
        );
    } else {
        let hint = if cfg!(target_os = "macos") {
            "文本消息    ⌘ ↵  发送"
        } else {
            "文本消息    Ctrl + Enter  发送"
        };
        ui.text(help, hint, 12.5, MUTED, false);
    }
    ui.input(
        edit,
        F::Realtime(Field::Message),
        &draft.message,
        if s.socket_io {
            "输入 JSON 或文本作为事件参数，留空仅发送事件名"
        } else {
            "输入要发送的文本或 JSON"
        },
        true,
        false,
    );
}
