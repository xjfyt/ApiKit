//! A temporary, desktop-only realtime inspector. Nothing from this pane enters
//! an HTTP tab, a saved session, a project snapshot or the shared cookie jar.
mod echo;
mod history;
mod panel;
mod transport;

#[cfg(test)]
mod tests;

use crate::ui::Rect;
use history::{History, Kind};
pub use panel::draw;
use tokio::runtime::Handle;
use transport::{Connection, Event};

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum Field {
    Url,
    Headers,
    Event,
    Message,
    Search,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Protocol(bool),
    Headers(bool),
    Connect,
    Disconnect,
    Echo,
    Send,
    Ping,
    Sample,
    History(history::Choice),
    Close,
}

#[derive(Default)]
struct Draft {
    url: String,
    headers: String,
    event: String,
    message: String,
    history: History,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Connecting,
    Online,
    Closing,
    Closed,
}

#[derive(Default)]
pub struct Realtime {
    pub open: bool,
    rt: Option<Handle>,
    socket_io: bool,
    headers: bool,
    drafts: [Draft; 2],
    connection: Option<Connection>,
    phase: Phase,
    sandbox: Option<echo::Echo>,
}

impl Realtime {
    pub fn new(rt: Handle) -> Self {
        Self {
            rt: Some(rt),
            ..Default::default()
        }
    }

    pub fn active(&self) -> bool {
        self.connection.is_some()
    }

    fn draft(&self) -> &Draft {
        &self.drafts[usize::from(self.socket_io)]
    }

    fn draft_mut(&mut self) -> &mut Draft {
        &mut self.drafts[usize::from(self.socket_io)]
    }

    pub fn start(&mut self, socket_io: bool) {
        if !self.open {
            self.drafts[1].event = "message".into();
            self.open = true;
        }
        // Choosing a different entry in the create menu cannot disconnect
        // the current session or change the destination behind its controls.
        if !self.active() && self.socket_io != socket_io {
            self.phase = Phase::Idle;
            self.socket_io = socket_io;
            self.headers = false;
        }
    }

    pub fn close(&mut self) {
        *self = Self {
            rt: self.rt.take(),
            ..Default::default()
        };
    }

    pub fn edit(&mut self, field: &Field, value: String) {
        if !self.open {
            return;
        }
        let idle = !self.active();
        match field {
            Field::Url if idle => self.draft_mut().url = value,
            Field::Headers if idle && self.headers => self.draft_mut().headers = value,
            Field::Event if self.socket_io && !self.headers => self.draft_mut().event = value,
            Field::Message if !self.headers => self.draft_mut().message = value,
            Field::Search => self.draft_mut().history.search(value),
            _ => {}
        }
    }

    pub fn submit(&self) -> Action {
        if self.active() {
            Action::Send
        } else {
            Action::Connect
        }
    }

    pub fn apply(&mut self, action: Action) -> Result<(), String> {
        if !self.open {
            return Err("请先打开实时调试".into());
        }
        match action {
            Action::Close => self.close(),
            Action::Protocol(socket_io) => {
                if self.active() {
                    return Err("请先断开连接再切换协议".into());
                }
                self.start(socket_io);
            }
            Action::Headers(show) => self.headers = show,
            Action::Connect => self.connect(false)?,
            Action::Echo => self.connect(true)?,
            Action::Disconnect => {
                if let Some(connection) = &self.connection {
                    connection.close();
                    self.phase = Phase::Closing;
                }
            }
            Action::Ping => self.online()?.ping()?,
            Action::Send => {
                if self.headers {
                    return Err("请切换到消息页，再发送内容".into());
                }
                let draft = self.draft();
                self.online()?.send(&draft.message, &draft.event)?;
            }
            Action::Sample => {
                if !self.headers && self.draft().message.is_empty() {
                    self.draft_mut().message = "{\n  \"sku\": \"A17\",\n  \"stock\": 12\n}".into();
                }
            }
            Action::History(choice) => self.draft_mut().history.apply(choice)?,
        }
        Ok(())
    }

    fn online(&self) -> Result<&Connection, String> {
        self.connection
            .as_ref()
            .filter(|_| self.phase == Phase::Online)
            .ok_or_else(|| "请先建立连接".to_owned())
    }

    fn connect(&mut self, demo: bool) -> Result<(), String> {
        if self.active() {
            return Err("当前连接尚未断开".into());
        }
        let rt = self.rt.as_ref().ok_or("无法启动实时连接")?;
        let draft = self.draft();
        // The example never forwards a custom header or mutates the URL.
        let (link, sandbox) = if demo {
            let (url, echo) =
                echo::start(rt, self.socket_io).map_err(|_| "无法启动本机回显服务")?;
            (
                Connection::connect(rt, &url, "", self.socket_io)?,
                Some(echo),
            )
        } else {
            if draft.url.trim().is_empty() {
                return Err("请填写连接地址，或选择「本机回显」".into());
            }
            (
                Connection::connect(rt, &draft.url, &draft.headers, self.socket_io)?,
                None,
            )
        };
        self.connection = Some(link);
        self.sandbox = sandbox;
        self.phase = Phase::Connecting;
        self.headers = false;
        self.draft_mut().history.push(
            Kind::System,
            if demo {
                "正在连接本机回显服务，未使用自定义请求头".into()
            } else {
                "正在建立连接".into()
            },
        );
        Ok(())
    }

    // Limit both polling work and allocation per UI tick. A busy producer can
    // keep the queue nonempty indefinitely, including during cancellation.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for _ in 0..64 {
            let Some(event) = self.connection.as_mut().and_then(Connection::poll) else {
                break;
            };
            changed = true;
            let (kind, message) = match event {
                Event::Connected => {
                    if self.phase == Phase::Closing {
                        continue;
                    }
                    self.phase = Phase::Online;
                    (
                        Kind::System,
                        if self.sandbox.is_some() {
                            "已连接本机回显服务".into()
                        } else if self.socket_io {
                            "已连接 Socket.IO 默认命名空间".into()
                        } else {
                            "WebSocket 握手成功".into()
                        },
                    )
                }
                Event::Sent(s) => (Kind::Outgoing, s),
                Event::Received(s) => (Kind::Incoming, s),
                Event::Info(s) => (Kind::System, s),
                Event::Error(s) => (Kind::Error, s),
                Event::Closed(reason) => {
                    self.phase = Phase::Closed;
                    self.connection = None;
                    self.sandbox = None;
                    (Kind::System, reason)
                }
            };
            self.draft_mut().history.push(kind, message);
        }
        changed
    }

    pub fn scroll(&mut self, content: Rect, x: f32, y: f32, dy: f32) {
        // The host's content rectangle includes the pane border and footer.
        let b = content.inset(1., 1.);
        let body = crate::ui::r(b.x, b.y, b.w, b.h - 33.);
        let area = panel::history_area(body);
        if area.contains(x, y) {
            self.draft_mut().history.scroll(area, x, y, dy);
        }
    }
}
