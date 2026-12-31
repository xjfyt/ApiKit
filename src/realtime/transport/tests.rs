use super::*;
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

const BUDGET: Duration = Duration::from_secs(5);
type Peer = WebSocketStream<TcpStream>;

async fn next(conn: &mut Connection) -> Event {
    timeout(BUDGET, async {
        loop {
            if let Some(e) = conn.poll() {
                return e;
            }
            sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("missing connection event")
}

async fn listen(socket_io: bool) -> (Connection, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/echo?example=synthetic",
        listener.local_addr().unwrap()
    );
    let conn = Connection::connect(&Handle::current(), &url, "X-Test: 1", socket_io).unwrap();
    let (tcp, _) = timeout(BUDGET, listener.accept()).await.unwrap().unwrap();
    (conn, tcp)
}

async fn pair(socket_io: bool) -> (Connection, Peer) {
    let (conn, tcp) = listen(socket_io).await;
    let socket = timeout(BUDGET, accept_async(tcp)).await.unwrap().unwrap();
    (conn, socket)
}

async fn receive(peer: &mut Peer) -> Message {
    timeout(BUDGET, peer.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

#[test]
fn address_and_headers_respect_transport_ownership() {
    let req = endpoint::request(
        "https://example.com?t=1%20a&EIO=3&sid=discard&transport=polling&%62%36%34=1&t=2",
        "Origin: https://example.com\r\nX-Test: part:two",
        true,
    )
    .unwrap();
    assert_eq!(
        req.uri().to_string(),
        "wss://example.com/socket.io/?t=1%20a&t=2&EIO=4&transport=websocket"
    );
    assert_eq!(req.headers()["x-test"], "part:two");
    assert!(req.headers()["x-test"].is_sensitive());
    let protocols = "Sec-WebSocket-Protocol: graphql-transport-ws, graphql-ws";
    assert!(endpoint::request("ws://localhost", protocols, false).is_ok());
    assert!(endpoint::request("ws://localhost", protocols, true).is_err());
    for (url, io, expected) in [
        ("ws://[::1]:9000/x", false, "ws://[::1]:9000/x"),
        (
            "wss://example.com/channel?t=a%20b",
            false,
            "wss://example.com/channel?t=a%20b",
        ),
        (
            "http://localhost:8080/echo",
            true,
            "ws://localhost:8080/echo?EIO=4&transport=websocket",
        ),
    ] {
        assert_eq!(
            endpoint::request(url, "", io).unwrap().uri().to_string(),
            expected
        );
    }
    for url in [
        "http://example.com",
        "ws:///a",
        "ws:foo://example.com",
        "ws://secret@localhost",
        "ws://a:0",
        "ws://a/#secret",
        "ws://a/x y",
        "ws://a\\b",
        "ftp://example.com",
    ] {
        assert!(
            !endpoint::request(url, "", false)
                .unwrap_err()
                .contains("secret")
        );
    }
    for header in [
        "Connection: secret",
        "Host: secret",
        "X: a\nx: secret",
        "Sec-WebSocket-Key: secret",
        "Sec-WebSocket-Protocol: secret,secret",
        "Sec-WebSocket-Protocol: invalid value",
        "transfer-encoding: secret",
        "Proxy-Authorization: secret",
        "invalid secret",
        "X: a\rHost: secret",
        "x-test: secret\0",
    ] {
        assert!(
            !endpoint::request("ws://example.com", header, false)
                .unwrap_err()
                .contains("secret")
        );
    }
    let too_many: String = (0..33).map(|n| format!("X-{n}: 1\n")).collect();
    assert!(endpoint::request("ws://localhost", &too_many, false).is_err());
}

#[test]
fn previews_and_event_queue_stay_bounded_including_errors() {
    let text = "测".repeat(MAX_PREVIEW);
    let clipped = preview(&text);
    assert!(clipped.len() < MAX_PREVIEW + 128 && clipped.ends_with("已截断）"));
    assert!(binary(&[254; 512]).ends_with("FE …"));
    let (tx, mut rx) = mpsc::channel(MAX_EVENTS);
    let mut log = Log { tx, omitted: 0 };
    log.push(Event::Connected);
    for n in 0..500 {
        log.push(Event::Received(n.to_string()));
    }
    log.finish(Err("closed".into()));
    let all: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert_eq!(all.len(), MAX_EVENTS);
    assert_eq!(all[0], Event::Connected);
    assert!(matches!(&all[MAX_EVENTS-3],Event::Info(s) if s.contains("省略")));
    assert!(matches!(all[MAX_EVENTS - 2], Event::Error(_)));
    assert!(matches!(all[MAX_EVENTS - 1], Event::Closed(_)));
}

#[tokio::test]
async fn ws_text_binary_ping_and_server_close() {
    let (mut c, mut peer) = pair(false).await;
    assert_eq!(next(&mut c).await, Event::Connected);
    assert!(c.send(&"x".repeat(MAX_SEND + 1), "").is_err());
    c.send("回环", "").unwrap();
    assert_eq!(receive(&mut peer).await, Message::text("回环"));
    assert_eq!(next(&mut c).await, Event::Sent("回环".into()));
    peer.send(Message::text("你好")).await.unwrap();
    peer.send(Message::binary(vec![0, 63, 255])).await.unwrap();
    assert_eq!(next(&mut c).await, Event::Received("你好".into()));
    assert!(matches!(next(&mut c).await, Event::Received(s) if s.ends_with("00 3F FF")));
    c.ping().unwrap();
    assert!(matches!(receive(&mut peer).await, Message::Ping(_)));
    peer.flush().await.unwrap();
    assert!(matches!(next(&mut c).await,Event::Info(s) if s.contains("Ping")));
    assert!(matches!(next(&mut c).await,Event::Info(s) if s.contains("Pong") && s.contains(" ms")));
    peer.send(Message::Ping(vec![7].into())).await.unwrap();
    assert_eq!(receive(&mut peer).await, Message::Pong(vec![7].into()));
    assert!(matches!(next(&mut c).await,Event::Info(s) if s.contains("回复")));
    peer.close(None).await.unwrap();
    assert!(matches!(next(&mut c).await, Event::Closed(_)));
    assert!(c.poll().is_none() && c.ping().is_err());
}

async fn socket_io_pair(interval: u32) -> (Connection, Peer) {
    let (mut c, mut peer) = pair(true).await;
    let open = format!(r#"0{{"sid":"test","pingInterval":{interval},"pingTimeout":50}}"#);
    peer.send(Message::text(open)).await.unwrap();
    assert_eq!(receive(&mut peer).await, Message::text("40"));
    assert!(c.poll().is_none() && c.send("pending", "hello").is_err());
    peer.send(Message::text(r#"40{"sid":"socket"}"#))
        .await
        .unwrap();
    assert_eq!(next(&mut c).await, Event::Connected);
    (c, peer)
}

#[tokio::test]
async fn socket_io_waits_for_namespace_and_keeps_engine_alive() {
    let (mut c, mut peer) = socket_io_pair(25_000).await;
    peer.send(Message::text("2")).await.unwrap();
    assert_eq!(receive(&mut peer).await, Message::text("3"));
    assert!(matches!(next(&mut c).await,Event::Info(s) if s.contains("心跳")));
    assert!(c.send("hi", "disconnect").is_err());
    c.send(r#"{"n":3}"#, "stock").unwrap();
    assert_eq!(
        receive(&mut peer).await,
        Message::text(r#"42["stock",{"n":3}]"#)
    );
    assert_eq!(next(&mut c).await, Event::Sent(r#"stock {"n":3}"#.into()));
    peer.send(Message::text(r#"42["quote",1990]"#))
        .await
        .unwrap();
    assert_eq!(next(&mut c).await, Event::Received("quote 1990".into()));
    c.close();
    assert_eq!(receive(&mut peer).await, Message::text("41"));
    assert!(matches!(receive(&mut peer).await, Message::Close(_)));
    assert!(matches!(next(&mut c).await, Event::Closed(_)));
}

#[tokio::test]
async fn missing_socket_io_heartbeat_expires_the_session() {
    let (mut c, _peer) = socket_io_pair(50).await;
    assert!(matches!(next(&mut c).await,Event::Error(s) if s.contains("心跳超时")));
    assert!(matches!(next(&mut c).await, Event::Closed(_)));
}

#[tokio::test]
async fn rejected_handshake_reports_status_without_payload_and_cancel_is_prompt() {
    let (mut c, mut tcp) = listen(false).await;
    let mut buf = [0; 2048];
    let n = timeout(BUDGET, tcp.read(&mut buf)).await.unwrap().unwrap();
    assert!(n > 0);
    tcp.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 6\r\n\r\nsecret")
        .await
        .unwrap();
    assert!(
        matches!(next(&mut c).await,Event::Error(s) if s.contains("401") && !s.contains("secret"))
    );
    assert!(matches!(next(&mut c).await, Event::Closed(_)));
    let (mut pending, _tcp) = listen(false).await;
    pending.close();
    assert!(matches!(next(&mut pending).await, Event::Closed(_)));
}
