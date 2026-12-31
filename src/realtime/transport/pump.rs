use super::{
    Command, Event, Log, binary, preview,
    socket_io::{self, Packet},
};
use futures_util::{SinkExt, StreamExt};
use std::{io::ErrorKind, time::Duration};
use tokio::{
    net::TcpStream,
    sync::mpsc::Receiver,
    time::{Instant, sleep_until, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{Error, Message, handshake::client::Request, protocol::WebSocketConfig},
};
use tokio_util::sync::CancellationToken;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(8);
const CLOSE_TIMEOUT: Duration = Duration::from_millis(400);
const MAX_RECEIVE: usize = 1024 * 1024;

// Never format transport errors directly. Some variants carry the request,
// rejected HTTP response, server-supplied text or the unsent payload.
fn explain(error: Error) -> String {
    match error {
        Error::Http(res) => format!("WebSocket 握手失败 · HTTP {}", res.status().as_u16()),
        Error::Capacity(_) => "消息超过 1 MiB 或握手响应过大".into(),
        Error::Utf8(_) => "收到无效的 UTF-8 文本".into(),
        Error::Tls(_) => "TLS 握手失败，请检查系统信任的证书".into(),
        Error::Io(e) => match e.kind() {
            ErrorKind::ConnectionRefused => "服务器拒绝连接",
            ErrorKind::TimedOut => "网络连接超时",
            ErrorKind::InvalidData => "握手失败，请检查协议和服务器证书",
            ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof => "服务器异常断开",
            _ => "网络连接失败，请检查地址和直连网络",
        }
        .into(),
        _ => "WebSocket 协议错误或连接异常中断".into(),
    }
}

pub(super) async fn run(
    request: Request,
    socket_io: bool,
    mut commands: Receiver<Command>,
    log: &mut Log,
    cancel: CancellationToken,
) -> Result<String, String> {
    let config = WebSocketConfig::default()
        .read_buffer_size(16 * 1024)
        .write_buffer_size(16 * 1024)
        .max_write_buffer_size(2 * MAX_RECEIVE)
        .max_frame_size(Some(MAX_RECEIVE))
        .max_message_size(Some(MAX_RECEIVE));
    let connect = connect_async_with_config(request, Some(config), true);
    let (mut socket, response) = tokio::select! {
        biased;
        () = cancel.cancelled() => return Ok("已取消连接".into()),
        res = timeout(CONNECT_TIMEOUT, connect) => res.map_err(|_| "连接超时")?.map_err(explain)?,
    };
    if response.headers().contains_key("sec-websocket-extensions") {
        return Err("服务器启用了未请求的 WebSocket 扩展".into());
    }
    drop(response);
    let mut session = Session::new(socket_io);
    if !socket_io {
        log.push(Event::Connected);
    }
    // Cancellation also interrupts DNS, the opening handshake and blocked writes.
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => Ok("已断开连接".into()),
        res = session.exchange(&mut socket, &mut commands, log) => res,
    };
    let _ = timeout(CLOSE_TIMEOUT, async {
        if cancel.is_cancelled() && socket_io && session.ready {
            let _ = socket.send(Message::text("41")).await;
        }
        let _ = socket.close(None).await;
    })
    .await;
    result
}

struct Session {
    socket_io: bool,
    ready: bool,
    deadline: Option<Instant>,
    heartbeat: Option<Duration>,
    ping_number: u32,
    pending: std::collections::VecDeque<([u8; 4], Instant)>,
}

impl Session {
    fn new(socket_io: bool) -> Self {
        Self {
            socket_io,
            ready: !socket_io,
            deadline: socket_io.then(|| Instant::now() + CONNECT_TIMEOUT),
            heartbeat: None,
            ping_number: 0,
            pending: Default::default(),
        }
    }

    async fn exchange(
        &mut self,
        socket: &mut Socket,
        commands: &mut Receiver<Command>,
        log: &mut Log,
    ) -> Result<String, String> {
        loop {
            tokio::select! {
                () = deadline(self.deadline) => {
                    return Err(if self.ready { "Socket.IO 心跳超时" } else { "Socket.IO 握手超时" }.into());
                }
                cmd = commands.recv(), if self.ready => match cmd {
                    Some(Command::Text(text)) => {
                        let display = if self.socket_io {
                            let Packet::Event(s) = socket_io::packet(&text)? else {
                                return Err("Socket.IO 事件格式无效".into());
                            };
                            preview(&s)
                        } else {
                            preview(&text)
                        };
                        send(socket, Message::text(text)).await?;
                        log.push(Event::Sent(display));
                    }
                    Some(Command::Ping) => {
                        self.ping_number = self.ping_number.wrapping_add(1);
                        let id = self.ping_number.to_be_bytes();
                        if self.pending.len() == 8 {
                            self.pending.pop_front();
                        }
                        self.pending.push_back((id, Instant::now()));
                        send(socket, Message::Ping(id.to_vec().into())).await?;
                        log.push(Event::Info("已发送 Ping".into()));
                    }
                    None => return Ok("已断开连接".into()),
                },
                next = socket.next() => {
                    let Some(frame) = next else { return Ok("服务器已断开连接".into()) };
                    if let Some(reason) = self.handle(frame.map_err(explain)?, socket, log).await? {
                        return Ok(reason);
                    }
                }
            }
        }
    }

    async fn handle(
        &mut self,
        frame: Message,
        socket: &mut Socket,
        log: &mut Log,
    ) -> Result<Option<String>, String> {
        match frame {
            Message::Ping(_) => {
                // Tungstenite queues a matching pong automatically.
                timeout(WRITE_TIMEOUT, socket.flush())
                    .await
                    .map_err(|_| "回复 Pong 超时")?
                    .map_err(explain)?;
                if self.ready {
                    log.push(Event::Info("收到 Ping，已回复 Pong".into()));
                }
            }
            Message::Pong(bytes) if self.ready => {
                let reply = self
                    .pending
                    .iter()
                    .position(|(id, _)| bytes.as_ref() == id)
                    .and_then(|i| self.pending.remove(i));
                let label = reply.map_or_else(
                    || "收到 Pong".to_owned(),
                    |(_, start)| {
                        format!(
                            "收到 Pong · {:.1} ms",
                            start.elapsed().as_secs_f64() * 1_000.
                        )
                    },
                );
                log.push(Event::Info(label));
            }
            Message::Close(frame) => {
                // Flush the peer's close acknowledgement before dropping the stream.
                let _ = timeout(CLOSE_TIMEOUT, socket.flush()).await;
                let reason = frame.map_or_else(
                    || "服务器已关闭连接".to_owned(),
                    |f| format!("服务器已关闭连接 · {}", u16::from(f.code)),
                );
                return Ok(Some(reason));
            }
            Message::Text(text) if self.socket_io => {
                let Some(heartbeat) = self.heartbeat else {
                    self.heartbeat = Some(socket_io::handshake(&text)?);
                    send(socket, Message::text("40")).await?;
                    return Ok(None);
                };
                match socket_io::packet(&text)? {
                    Packet::Connected if !self.ready => {
                        self.ready = true;
                        self.deadline = Some(Instant::now() + heartbeat);
                        log.push(Event::Connected);
                    }
                    Packet::Closed => return Ok(Some("Socket.IO 服务端已断开连接".into())),
                    Packet::Ping(reply) => {
                        send(socket, Message::text(reply)).await?;
                        if self.ready {
                            self.deadline = Some(Instant::now() + heartbeat);
                            log.push(Event::Info("Socket.IO 心跳 · 已回复".into()));
                        }
                    }
                    Packet::Event(s) if self.ready => log.push(Event::Received(preview(&s))),
                    Packet::Info(s) if self.ready => log.push(Event::Info(preview(&s))),
                    _ => return Err("Socket.IO 握手顺序无效".into()),
                }
            }
            Message::Text(text) => log.push(Event::Received(preview(&text))),
            Message::Binary(bytes) if self.ready => log.push(Event::Received(binary(&bytes))),
            Message::Binary(_) => return Err("Socket.IO 握手不接受二进制帧".into()),
            Message::Pong(_) | Message::Frame(_) => {}
        }
        Ok(None)
    }
}

async fn deadline(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}

async fn send(socket: &mut Socket, msg: Message) -> Result<(), String> {
    timeout(WRITE_TIMEOUT, socket.send(msg))
        .await
        .map_err(|_| "发送超时")?
        .map_err(explain)
}
