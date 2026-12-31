//! An ephemeral desktop connection. Both queues are bounded; a stalled GUI
//! must never prevent the network worker from responding to a heartbeat.
mod endpoint;
mod pump;
mod socket_io;
#[cfg(test)]
mod tests;

use tokio::{runtime::Handle, sync::mpsc};
use tokio_util::sync::CancellationToken;

const MAX_SEND: usize = 256 * 1024;
const MAX_PREVIEW: usize = 16 * 1024;
const MAX_EVENTS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Connected,
    Sent(String),
    Received(String),
    Info(String),
    Error(String),
    Closed(String),
}

enum Command {
    Text(String),
    Ping,
}

pub struct Connection {
    socket_io: bool,
    connected: bool,
    closed: bool,
    cancel: CancellationToken,
    commands: mpsc::Sender<Command>,
    events: mpsc::Receiver<Event>,
}

impl Connection {
    pub fn connect(rt: &Handle, url: &str, headers: &str, socket_io: bool) -> Result<Self, String> {
        let request = endpoint::request(url, headers, socket_io)?;
        let cancel = CancellationToken::new();
        let (commands, rx) = mpsc::channel(8);
        let (tx, events) = mpsc::channel(MAX_EVENTS);
        let stop = cancel.clone();
        rt.spawn(async move {
            let mut log = Log { tx, omitted: 0 };
            let result = pump::run(request, socket_io, rx, &mut log, stop).await;
            log.finish(result);
        });
        Ok(Self {
            socket_io,
            connected: false,
            closed: false,
            cancel,
            commands,
            events,
        })
    }

    pub fn poll(&mut self) -> Option<Event> {
        if self.closed {
            return None;
        }
        let event = match self.events.try_recv() {
            Ok(event) => event,
            Err(mpsc::error::TryRecvError::Empty) => return None,
            Err(mpsc::error::TryRecvError::Disconnected) => Event::Closed("连接任务已结束".into()),
        };
        match event {
            Event::Connected => self.connected = true,
            Event::Closed(_) => {
                self.connected = false;
                self.closed = true;
            }
            _ => {}
        }
        Some(event)
    }

    pub fn send(&self, message: &str, event: &str) -> Result<(), String> {
        if message.len() > MAX_SEND || (self.socket_io && event.len() > MAX_SEND) {
            return Err("消息不能超过 256 KiB".into());
        }
        let text = if self.socket_io {
            socket_io::encode(event, message)?
        } else {
            message.to_owned()
        };
        if text.len() > MAX_SEND {
            return Err("编码后的消息不能超过 256 KiB".into());
        }
        self.enqueue(Command::Text(text))
    }

    pub fn ping(&self) -> Result<(), String> {
        self.enqueue(Command::Ping)
    }

    fn enqueue(&self, cmd: Command) -> Result<(), String> {
        if !self.connected || self.cancel.is_cancelled() {
            return Err("连接尚未建立或已关闭".into());
        }
        self.commands.try_send(cmd).map_err(|e| match e {
            mpsc::error::TrySendError::Closed(_) => "连接已关闭".into(),
            mpsc::error::TrySendError::Full(_) => "待发送消息过多，请稍后重试".into(),
        })
    }

    pub fn close(&self) {
        self.cancel.cancel();
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
    }
}

struct Log {
    tx: mpsc::Sender<Event>,
    omitted: usize,
}

impl Log {
    fn summarize(&mut self) {
        if self.omitted > 0 {
            let count = std::mem::take(&mut self.omitted);
            let _ = self
                .tx
                .try_send(Event::Info(format!("显示队列已满，已省略 {count} 条记录")));
        }
    }

    fn push(&mut self, e: Event) {
        // This worker is the sole producer. Reserve three slots for a possible
        // overflow summary, an error, and the terminal state.
        if self.tx.capacity() <= 3 + usize::from(self.omitted > 0) {
            self.omitted = self.omitted.saturating_add(1);
            return;
        }
        self.summarize();
        let _ = self.tx.try_send(e);
    }

    fn finish(mut self, result: Result<String, String>) {
        self.summarize();
        let reason = result.unwrap_or_else(|error| {
            let _ = self.tx.try_send(Event::Error(error));
            "连接异常结束".into()
        });
        let _ = self.tx.try_send(Event::Closed(reason));
    }
}

fn preview(text: &str) -> String {
    if text.len() <= MAX_PREVIEW {
        text.to_owned()
    } else {
        let head = &text[..text.floor_char_boundary(MAX_PREVIEW)];
        format!("{head}…（共 {} 字节，已截断）", text.len())
    }
}

fn binary(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = format!("二进制 · {} 字节", bytes.len());
    for b in bytes.iter().take(64) {
        let _ = write!(s, " {b:02X}");
    }
    if bytes.len() > 64 {
        s.push_str(" …");
    }
    s
}
