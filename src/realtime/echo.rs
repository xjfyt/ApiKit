//! Optional single-use local echo server. It receives no user destination,
//! handshake headers or project data. A new listener is created for each run.
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::{net::TcpListener, runtime::Handle, task::JoinHandle, time};
use tokio_tungstenite::{
    accept_hdr_async_with_config,
    tungstenite::{
        Message,
        handshake::server::{Callback, ErrorResponse, Request, Response},
        http::StatusCode,
        protocol::WebSocketConfig,
    },
};

pub(super) struct Echo(JoinHandle<()>);

impl Drop for Echo {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Route(String);
impl Callback for Route {
    fn on_request(self, req: &Request, response: Response) -> Result<Response, ErrorResponse> {
        if req.uri().path() == self.0 {
            Ok(response)
        } else {
            let mut error = ErrorResponse::new(None);
            *error.status_mut() = StatusCode::NOT_FOUND;
            Err(error)
        }
    }
}

pub(super) fn start(rt: &Handle, socket_io: bool) -> std::io::Result<(String, Echo)> {
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let path = format!("/echo/{}", apikit_core::id());
    let url = format!("ws://{}{path}", socket.local_addr()?);
    socket.set_nonblocking(true)?;
    let _entered = rt.enter();
    let listener = TcpListener::from_std(socket)?;
    let task = rt.spawn(async move {
        let Ok(Ok((stream, _))) = time::timeout(Duration::from_secs(5), listener.accept()).await else {
            return;
        };
        drop(listener);
        let cfg = WebSocketConfig::default()
            .max_frame_size(Some(1024 * 1024))
            .max_message_size(Some(1024 * 1024));
        let upgrade = accept_hdr_async_with_config(stream, Route(path), Some(cfg));
        let Ok(Ok(mut socket)) = time::timeout(Duration::from_secs(5), upgrade).await else {
            return;
        };
        if socket_io {
            let open = r#"0{"sid":"loopback","upgrades":[],"pingInterval":25000,"pingTimeout":20000,"maxPayload":1048576}"#;
            if socket.send(Message::text(open)).await.is_err() {
                return;
            }
        }
        let mut ping = time::interval(Duration::from_secs(25));
        ping.tick().await;
        loop {
            let reply = tokio::select! {
                _ = ping.tick(), if socket_io => Message::text("2"),
                packet = socket.next() => match packet {
                    Some(Ok(Message::Text(text))) if socket_io => {
                        if text.starts_with("40") {
                            Message::text(r#"40{"sid":"demo"}"#)
                        } else if text.starts_with("42") {
                            Message::Text(text)
                        } else if text.starts_with("41") {
                            break;
                        } else {
                            continue;
                        }
                    }
                    Some(Ok(message @ (Message::Text(_) | Message::Binary(_)))) => message,
                    Some(Ok(Message::Ping(_))) => {
                        if socket.flush().await.is_err() {
                            break;
                        }
                        continue;
                    }
                    Some(Ok(Message::Pong(_) | Message::Frame(_))) => continue,
                    _ => break,
                }
            };
            if socket.send(reply).await.is_err() {
                break;
            }
        }
        let _ = socket.close(None).await;
    });
    Ok((url, Echo(task)))
}
