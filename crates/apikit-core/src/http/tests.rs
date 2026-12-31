use super::*;
use crate::Rule;
use reqwest::header::{HeaderMap, HeaderValue, SET_COOKIE};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[test]
fn untouched_query_keeps_every_original_escape() {
    let url = "{{baseUrl}}/x?flag&empty=&q=a+b&q=a%20b&x=%2b&v={{name}}&k=%e4%b8%ad#intro";
    let mut rows = query_rows(url);
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[2].value, "a b");
    assert_eq!(rows[6].value, "中");
    assert_eq!(set_query(url, &rows), url);
    rows[2].enabled = false;
    rows[4].value = "a +b&%/".into();
    rows.push(Row::new("新", "{{language}}"));
    assert_eq!(
        set_query(url, &rows),
        "{{baseUrl}}/x?flag&empty=&q=a%20b&x=a%20%2Bb%26%25%2F&v={{name}}&k=%e4%b8%ad&%E6%96%B0={{language}}#intro"
    );
    assert_eq!(set_query(url, &[]), "{{baseUrl}}/x#intro");
    assert_eq!(query_rows("https://example.test/a#?q=2").len(), 0);
}

#[test]
fn pre_assignments_are_local_and_validate_bounded_expansion() {
    let env = Vars::from([("user".into(), "Ada".into())]);
    let req = Request {
        pre: vec![
            Row::new("name", "{{user}}-1"),
            Row::new("label", "{{name}}-A"),
        ],
        ..Request::new()
    };
    let vars = prepare(&req, &env).unwrap();
    assert_eq!(vars["label"], "Ada-1-A");
    assert!(!env.contains_key("label"));
    let bad = Vars::from([
        ("a".into(), "{{b}}".into()),
        ("b".into(), "{{a}}".into()),
        ("secret".into(), store::PRIVATE.into()),
    ]);
    for s in ["{{a}}", "{{secret}}", "{{missing}}", "{{}}", "{{"] {
        assert!(resolve(s, &bad).is_err());
    }
}

#[test]
fn paths_and_json_use_context_sensitive_substitution() {
    let vars = Vars::from([
        ("baseUrl".into(), "https://example.test/v1/".into()),
        ("name".into(), "a/b&中 +".into()),
        ("qty".into(), "2".into()),
        ("message".into(), "a\"\\b\n".into()),
    ]);
    assert_eq!(
        resolve_url("{{baseUrl}}/items/{{name}}?q={{name}}#none", &vars)
            .unwrap()
            .as_str(),
        "https://example.test/v1/items/a%2Fb%26%E4%B8%AD%20%2B?q=a%2Fb%26%E4%B8%AD%20%2B"
    );
    assert_eq!(
        resolve_url("/items/1", &vars).unwrap().as_str(),
        "https://example.test/v1/items/1"
    );
    assert!(resolve_url("file:///tmp", &vars).is_err());
    assert!(resolve_url("https://user:pass@example.test", &vars).is_err());
    let json = template::json(
        r#"{"message":"{{message}}","name":{{name}},"qty": {{qty}}, "str":"{{qty}}"}"#,
        &vars,
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&json).unwrap(),
        serde_json::json!({"message":vars["message"],"name":vars["name"],"qty":2,"str":"2"})
    );
    assert!(
        template::json("{\"key\":", &vars)
            .unwrap_err()
            .contains("第 1 行")
    );
}

#[test]
fn cookies_do_not_cross_origin_or_path_and_respect_expiration() {
    let a = Url::parse("http://example.test:8000/api/items").unwrap();
    let mut set = HeaderMap::new();
    for cookie in [
        "theme=light; Path=/",
        "uid=12; Path=/api",
        "old=gone; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
        "other=x; Domain=invalid.local",
        "bad=t; Secure",
    ] {
        set.append(SET_COOKIE, HeaderValue::from_static(cookie));
    }
    let jar = Jar::default();
    jar.update(&a, &set);
    assert_eq!(jar.len(), 2);
    let mut cookies = vec![];
    jar.apply(&a, &mut cookies);
    assert_eq!(cookies, ["uid=12", "theme=light"]);
    for target in [
        "http://example.test:8001/api/items",
        "https://example.test:8000/api/items",
        "http://sub.example.test:8000/api/items",
    ] {
        let mut cookies = vec![];
        jar.apply(&Url::parse(target).unwrap(), &mut cookies);
        assert!(cookies.is_empty());
    }
    let mut cookies = vec!["theme=dark".into()];
    jar.apply(&a.join("/api2").unwrap(), &mut cookies);
    assert_eq!(cookies, ["theme=dark"]);
    set.insert(
        SET_COOKIE,
        HeaderValue::from_static("uid=; Max-Age=0; Path=/api"),
    );
    jar.update(&a, &set);
    assert_eq!(jar.len(), 1);
    jar.clear();
    assert!(jar.is_empty());
}

async fn wire(replies: Vec<&'static str>) -> (String, tokio::task::JoinHandle<Vec<Vec<u8>>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = tokio::spawn(async move {
        let mut seen = Vec::new();
        for reply in replies {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut raw = vec![];
            while !raw.ends_with(b"\r\n\r\n") && raw.len() < 65536 {
                raw.push(stream.read_u8().await.unwrap());
            }
            let len = String::from_utf8_lossy(&raw)
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    if key.eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            let pos = raw.len();
            raw.resize(pos + len, 0);
            stream.read_exact(&mut raw[pos..]).await.unwrap();
            seen.push(raw);
            stream.write_all(reply.as_bytes()).await.unwrap();
        }
        seen
    });
    (url, seen)
}

const OK: &str = "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n";
#[tokio::test]
async fn echo_preserves_repeated_fields_and_http_error_bodies() {
    let (base,seen)=wire(vec!["HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-type: application/json\r\nX-A: 1\r\nX-A: 2\r\n\r\n{\"code\":7}"]).await;
    let req = Request {
        url: format!("{base}/echo?x=1&x=2&token=hidden-query"),
        method: "POST".into(),
        headers: vec![
            Row::new("X-Color", "red"),
            Row::new("X-Color", "blue"),
            Row::new("Cookie", "a=1"),
        ],
        cookies: vec![Row::new("b", "2")],
        auth_kind: "api-key".into(),
        auth_key: "X-Custom".into(),
        auth_value: "hidden-auth".into(),
        body_kind: "form".into(),
        form: vec![Row::new("item", "A B"), Row::new("item", "中文")],
        rules: vec![Rule {
            source: "status".into(),
            op: "eq".into(),
            expected: "404".into(),
            ..Default::default()
        }],
        ..Request::new()
    };
    let r = execute(&req, &Vars::new(), CancellationToken::new()).await;
    assert!(r.error.is_empty(), "{}", r.error);
    assert_eq!(r.status, 404);
    assert_eq!(r.headers.iter().filter(|r| r.key == "x-a").count(), 2);
    assert_eq!(r.body, "{\"code\":7}");
    assert_eq!(r.size, r.bytes.len());
    assert!(r.checks[0].passed);
    for marker in ["hidden-auth", "hidden-query", "b=2"] {
        assert!(!r.actual.contains(marker));
    }
    let raw = String::from_utf8(seen.await.unwrap().remove(0)).unwrap();
    assert!(raw.starts_with("POST /echo?x=1&x=2&token=hidden-query HTTP/1.1"));
    assert!(raw.contains("x-color: red\r\nx-color: blue\r\n"));
    assert!(raw.contains("cookie: a=1; b=2"));
    assert!(raw.contains("x-custom: hidden-auth"));
    assert!(raw.ends_with("item=A+B&item=%E4%B8%AD%E6%96%87"));
    assert_eq!(raw.matches("content-type:").count(), 1);
}

#[tokio::test]
async fn upload_uses_real_file_bytes_with_single_boundary_and_filename() {
    let (base, seen) = wire(vec![OK, OK]).await;
    let file = tempfile::NamedTempFile::new().unwrap();
    let payload = b"binary\x00body\xff\r\n";
    std::fs::write(file.path(), payload).unwrap();
    let path = file.path().to_str().unwrap().to_owned();
    let mut req = Request {
        url: base,
        method: "POST".into(),
        body_kind: "binary".into(),
        body: path.clone(),
        ..Request::new()
    };
    let resp = execute(&req, &Vars::new(), CancellationToken::new()).await;
    assert_eq!(resp.status, 204, "{}", resp.error);
    req.body_kind = "multipart".into();
    req.headers.push(Row::new(
        "Content-Type",
        "multipart/form-data; boundary=stale",
    ));
    req.form = vec![
        Row::new("title", "hello"),
        Row {
            file: true,
            ..Row::new("file", path)
        },
    ];
    let resp = execute(&req, &Vars::new(), CancellationToken::new()).await;
    assert_eq!(resp.status, 204, "{}", resp.error);
    let wire = seen.await.unwrap();
    assert!(wire[0].ends_with(payload));
    assert!(wire[1].windows(payload.len()).any(|s| s == payload));
    let multipart = String::from_utf8_lossy(&wire[1]);
    assert!(multipart.contains("name=\"title\""));
    assert!(multipart.contains("filename="));
    assert_eq!(multipart.matches("boundary=").count(), 1);
    assert!(!multipart.contains("stale"));
}

#[tokio::test]
async fn redirect_keeps_same_origin_and_obeys_cookie_scope() {
    let (base,seen)=wire(vec!["HTTP/1.1 303 See Other\r\nLocation: /next\r\nSet-Cookie: sid=test; Path=/\r\nConnection: close\r\n\r\n",OK]).await;
    let req = Request {
        method: "POST".into(),
        url: base.clone(),
        follow: true,
        body_kind: "json".into(),
        body: "{}".into(),
        ..Request::new()
    };
    let r = execute(&req, &Vars::new(), CancellationToken::new()).await;
    assert_eq!(r.status, 204, "{}", r.error);
    assert_eq!(r.final_url, format!("{base}/next"));
    assert_eq!(r.timing.redirects, 1);
    assert!(r.timing.redirect_ms <= r.head_ms);
    assert_eq!(r.timing.connections, 2);
    assert_eq!(r.timing.reused, Some(false));
    assert!(r.timing.dns_ms.is_none());
    assert!(r.timing.connect_ms.is_some());
    assert!(r.timing.first_byte_ms.is_none());
    assert_eq!(r.timing.read_ms, Some(r.elapsed_ms - r.head_ms));
    let wire = seen.await.unwrap();
    let next = String::from_utf8_lossy(&wire[1]);
    assert!(next.starts_with("GET /next "));
    assert!(next.contains("cookie: sid=test"));
    assert!(!next.contains("content-type"));
    let origin = Url::parse("https://example.test").unwrap();
    for location in [
        "http://example.test",
        "https://example.test:8888",
        "https://other.test",
        "//user:password@example.test/",
    ] {
        assert!(next_url(&origin, 302, Some(&HeaderValue::from_static(location))).is_err());
    }
}

#[tokio::test]
async fn invalid_inputs_never_reach_local_service() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let mut req = Request {
        url: format!("http://{}", listener.local_addr().unwrap()),
        timeout_ms: 500,
        ..Request::new()
    };
    let check = async |req: &Request| {
        let r = execute(req, &Vars::new(), CancellationToken::new()).await;
        assert_ne!(r.error, "");
        assert!(!r.error.contains("超时"));
        assert!(r.actual.is_empty());
    };
    req.headers = vec![Row::new("X-Key", "bad\r\nx: 2")];
    check(&req).await;
    req.headers = vec![Row::new("X-Key", store::PRIVATE)];
    check(&req).await;
    req.headers.clear();
    req.body_kind = "binary".into();
    check(&req).await;
    req.body_kind = "json".into();
    req.body = "{bad}".into();
    check(&req).await;
    let token = CancellationToken::new();
    token.cancel();
    assert!(
        execute(&req, &Vars::new(), token)
            .await
            .error
            .contains("取消")
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(20), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn timeout_and_cancellation_stop_the_transfer_without_losing_received_bytes() {
    for cancel in [true, false] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let req = Request {
            url: format!("http://{}", listener.local_addr().unwrap()),
            timeout_ms: if cancel { 3000 } else { 500 },
            ..Request::new()
        };
        let token = CancellationToken::new();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            read_get(&mut stream).await;
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-length: 100\r\n\r\ndata: abc\n\n")
                .await
                .unwrap();
            std::future::pending::<()>().await;
        });
        let r = execute_live(
            &req,
            &Vars::new(),
            token.clone(),
            Arc::default(),
            |partial| {
                if cancel && partial.body.ends_with("\n\n") {
                    token.cancel();
                }
            },
        )
        .await;
        server.abort();
        assert!(
            r.error.contains(if cancel { "取消" } else { "超时" }),
            "{}",
            r.error
        );
        assert!(r.checks.is_empty());
        assert!(r.truncated);
        assert_eq!(r.status, 200);
        assert_eq!(r.body, "data: abc\n\n");
        assert_eq!(r.bytes, r.body.as_bytes());
        assert_eq!(r.timing.read_ms, Some(r.elapsed_ms - r.head_ms));
        assert!(r.llm.is_none());
    }
}

#[tokio::test]
async fn gzip_body_uses_decoded_size_and_declared_charset() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let req = Request {
        url: format!("http://{}", listener.local_addr().unwrap()),
        ..Request::new()
    };
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut raw = vec![];
        while !raw.ends_with(b"\r\n\r\n") && raw.len() < 65536 {
            raw.push(stream.read_u8().await.unwrap());
        }
        let mut reply=b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 26\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n".to_vec();
        reply.extend_from_slice(&[
            31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 123, 178, 99, 237, 179, 105, 237, 0, 55, 237, 9, 90,
            6, 0, 0, 0,
        ]);
        stream.write_all(&reply).await.unwrap();
    });
    let mut r = execute(&req, &Vars::new(), CancellationToken::new()).await;
    server.await.unwrap();
    assert!(r.error.is_empty(), "{}", r.error);
    assert_eq!(r.body, "中文");
    assert_eq!(r.size, 6);
    assert_eq!(r.bytes, "中文".as_bytes());
    r.bytes = vec![0xd6, 0xd0, 0xce, 0xc4];
    decode(&mut r, "text/plain; charset=GBK");
    assert_eq!(r.body, "中文");
}

#[tokio::test]
async fn auth_and_secrets_are_separate_from_the_summary() {
    let mut req = Request {
        url: "https://example.test/test".into(),
        method: "POST".into(),
        auth_kind: "basic".into(),
        auth_key: "test".into(),
        auth_value: "test".into(),
        headers: vec![Row {
            secret: true,
            ..Row::new("X-Custom", "private-field")
        }],
        body_kind: "json".into(),
        body: r#"{"privateKey":"private-body","item":"not-private","pin":"private-pin","inner":{"k":"private-ref"}}"#.into(),
        request_schema: r##"{"properties":{"pin":{"format":"password"},"inner":{"$ref":"#/components/schemas/Item"}}}"##.into(),
        ..Request::new()
    };
    let vars = Vars::new();
    let target = resolve_url(&req.url, &vars).unwrap();
    let pool = &crate::network::client(&target).await.unwrap();
    let jar = Jar::default();
    let built = request::build(pool, &req, &vars, &jar, &Method::POST, &target, true)
        .await
        .unwrap();
    assert_eq!(built.headers()["authorization"], "Basic dGVzdDp0ZXN0");
    assert_eq!(
        built.body().unwrap().as_bytes().unwrap(),
        req.body.as_bytes()
    );
    let summary = request::summary(&built, &req, true, &req.url);
    for private in [
        "dGVzdDp0ZXN0",
        "private-field",
        "private-body",
        "private-pin",
        "private-ref",
    ] {
        assert!(!summary.contains(private), "{summary}");
    }
    assert!(summary.contains("not-private"));
    req.auth_kind = "bearer".into();
    let bearer = request::build(pool, &req, &vars, &jar, &Method::POST, &target, true)
        .await
        .unwrap();
    assert_eq!(bearer.headers()["authorization"], "Bearer test");
    req.headers.push(Row::new("authorization", "duplicate"));
    assert!(
        request::build(pool, &req, &vars, &jar, &Method::POST, &target, true)
            .await
            .is_err()
    );
}

#[test]
fn oversized_text_preview_never_discards_downloaded_bytes() {
    let mut r = Response {
        bytes: vec![b'a'; MAX_TEXT + 1],
        ..Default::default()
    };
    decode(&mut r, "text/plain");
    assert!(r.truncated);
    assert_eq!(r.body.len(), MAX_TEXT);
    assert_eq!(r.bytes.len(), MAX_TEXT + 1);
}

async fn read_get(stream: &mut tokio::net::TcpStream) {
    let mut header = vec![];
    while !header.ends_with(b"\r\n\r\n") {
        header.push(stream.read_u8().await.unwrap());
    }
}

#[tokio::test]
async fn observes_real_dns_and_connection_reuse_without_cross_request_leakage() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let req = Request {
        url: format!(
            "http://localhost:{}/",
            listener.local_addr().unwrap().port()
        ),
        timeout_ms: 5000,
        ..Request::new()
    };
    let server = tokio::spawn(async move {
        // Both requests have to arrive on this one socket. There is no
        // separate timing probe or warmup request.
        let (mut stream, _) = listener.accept().await.unwrap();
        for _ in 0..2 {
            read_get(&mut stream).await;
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .await
                .unwrap();
        }
    });
    let (ip, other) = wire(vec![OK]).await;
    let literal = Request {
        url: ip,
        ..Request::new()
    };
    let vars = Vars::new();
    let (first, separate) = tokio::join!(
        execute(&req, &vars, CancellationToken::new()),
        execute(&literal, &vars, CancellationToken::new())
    );
    assert_eq!(first.body, "ok", "{}", first.error);
    assert_eq!(first.timing.reused, Some(false));
    assert_eq!(first.timing.connections, 1);
    assert!(first.timing.dns_ms.is_some());
    assert!(first.timing.dns_ms <= first.timing.connect_ms);
    assert!(first.timing.connect_ms.unwrap() <= first.head_ms);
    assert_eq!(separate.status, 204);
    assert_eq!(separate.timing.connections, 1);
    assert_eq!(separate.timing.dns_ms, None);
    let second = execute(&req, &vars, CancellationToken::new()).await;
    assert_eq!(second.body, "ok", "{}", second.error);
    assert_eq!(second.timing.reused, Some(true));
    assert_eq!(second.timing.connections, 0);
    assert_eq!(second.timing.connect_ms, None);
    assert_eq!(second.timing.dns_ms, None);
    server.await.unwrap();
    other.await.unwrap();
}

const SSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\n";

#[tokio::test]
async fn publishes_visible_tokens_before_eof_and_preserves_raw_stream() {
    const START: &str = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n";
    const TEXT: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n";
    const END: &str = "data: [DONE]\n\n";
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let req = Request {
        url: format!("http://{}", listener.local_addr().unwrap()),
        timeout_ms: 5000,
        ..Request::new()
    };
    let next = Arc::new(tokio::sync::Notify::new());
    let proceed = next.clone();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_get(&mut stream).await;
        stream.write_all(SSE.as_bytes()).await.unwrap();
        stream.write_all(START.as_bytes()).await.unwrap();
        // Wait for the application to receive each preview. This would
        // deadlock a transport that buffered everything until the end.
        proceed.notified().await;
        tokio::time::sleep(Duration::from_millis(16)).await;
        let split = TEXT.find('你').unwrap() + 1;
        let (a, b) = TEXT.as_bytes().split_at(split);
        stream.write_all(a).await.unwrap();
        tokio::task::yield_now().await;
        stream.write_all(b).await.unwrap();
        proceed.notified().await;
        stream.write_all(END.as_bytes()).await.unwrap();
    });
    let previews = std::sync::Mutex::new(Vec::new());
    let done = execute_live(
        &req,
        &Vars::new(),
        CancellationToken::new(),
        Arc::default(),
        |resp| {
            let ready = resp.llm.as_ref().is_some_and(|out| !out.text.is_empty());
            let mut frames = previews.lock().unwrap();
            if (resp.llm.is_some() && frames.iter().all(|r: &Response| r.llm.is_none())) || ready {
                next.notify_one();
            }
            frames.push(resp);
        },
    )
    .await;
    assert_eq!(done.error, "");
    server.await.unwrap();
    let frames = previews.into_inner().unwrap();
    assert!(
        frames
            .iter()
            .all(|f| f.bytes.is_empty() && !f.body.contains('\u{fffd}'))
    );
    let mut decoded = frames.iter().filter_map(|f| f.llm.as_ref());
    assert_eq!(decoded.next().unwrap().first_token_ms, None);
    let word = decoded.find(|o| o.text == "你好").unwrap();
    assert!(!word.complete);
    let complete = done.llm.unwrap();
    assert!(complete.complete);
    assert_eq!(complete.text, "你好");
    assert_eq!(word.first_token_ms, complete.first_token_ms);
    let first = done.timing.first_byte_ms.unwrap();
    let token = complete.first_token_ms.unwrap();
    assert!(done.head_ms <= first && first < token && token <= done.elapsed_ms);
    assert_eq!(done.timing.read_ms, Some(done.elapsed_ms - done.head_ms));
    assert_eq!(done.body, format!("{START}{TEXT}{END}"));
    assert_eq!(done.bytes, done.body.as_bytes());
}

#[tokio::test]
async fn cancelled_responses_stream_retains_partial_text_and_raw_frame() {
    const DELTA: &str = "event: response.output_text.delta\ndata: {\"delta\":\"part\"}\n\n";
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let req = Request {
        url: format!("http://{}", listener.local_addr().unwrap()),
        timeout_ms: 3000,
        ..Request::new()
    };
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_get(&mut stream).await;
        stream.write_all(SSE.as_bytes()).await.unwrap();
        stream.write_all(DELTA.as_bytes()).await.unwrap();
        std::future::pending::<()>().await;
    });
    let cancel = CancellationToken::new();
    let response = execute_live(
        &req,
        &Vars::new(),
        cancel.clone(),
        Arc::default(),
        |preview| {
            if preview.llm.is_some() {
                cancel.cancel();
            }
        },
    )
    .await;
    server.abort();
    assert_eq!(response.status, 200);
    assert!(response.error.contains("取消"));
    assert!(response.truncated);
    assert_eq!(response.body, DELTA);
    assert_eq!(response.size, DELTA.len());
    let llm = response.llm.unwrap();
    assert!(!llm.complete);
    assert_eq!(llm.text, "part");
    assert!(llm.first_token_ms.is_some());
    assert_eq!(
        response.timing.read_ms,
        Some(response.elapsed_ms - response.head_ms)
    );
}

#[tokio::test]
async fn nonstream_message_retains_body_without_guessing_first_token() {
    let (url, server) = wire(vec![concat!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n",
        r#"{"type":"message","role":"assistant","content":[{"type":"text","text":"hello"}]}"#
    )])
    .await;
    let req = Request {
        url,
        ..Request::new()
    };
    let done = execute_live(
        &req,
        &Vars::new(),
        CancellationToken::new(),
        Arc::default(),
        |_| {
            panic!("ordinary JSON does not need streamed previews");
        },
    )
    .await;
    server.await.unwrap();
    assert_eq!(done.error, "");
    assert!(done.body.contains("\"role\":\"assistant\""));
    let output = done.llm.unwrap();
    assert!(!output.streaming);
    assert_eq!(output.first_token_ms, None);
    assert_eq!(output.text, "hello");
}

#[tokio::test]
async fn a_reference_uses_the_supplied_models_and_preserves_http_and_rule_results() {
    const REPLY: &str =
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{\"qty\":3}";
    let (url, seen) = wire(vec![REPLY; 4]).await;
    let mut req = Request {
        url,
        validate_response: true,
        schema: r##"{"$ref":"#/components/schemas/Order"}"##.into(),
        rules: vec![Rule {
            source: "status".into(),
            op: "eq".into(),
            expected: "200".into(),
            ..Default::default()
        }],
        ..Request::new()
    };
    let vars = Vars::new();
    let models = |kind| {
        BTreeMap::from([(
            "Order".into(),
            serde_json::json!({"type":"object","required":["qty"],"properties":{"qty":{"type":kind}}}),
        )])
    };
    let valid =
        execute_with_models(&req, &vars, CancellationToken::new(), &models("integer")).await;
    assert_eq!(valid.checks.len(), 2);
    assert!(valid.checks.iter().all(|c| c.passed));
    let invalid = execute_live_with_models(
        &req,
        &vars,
        CancellationToken::new(),
        Arc::new(Jar::default()),
        &models("string"),
        |_| {},
    )
    .await;
    assert!(invalid.error.is_empty());
    assert_eq!(invalid.status, 200);
    assert_eq!(invalid.body, valid.body);
    assert!(invalid.checks[0].passed && !invalid.checks[1].passed);
    assert!(invalid.checks[1].actual.contains("qty"));
    let unresolved = execute(&req, &vars, CancellationToken::new()).await;
    assert!(!unresolved.checks[1].passed);
    req.validate_response = false;
    let off = execute(&req, &vars, CancellationToken::new()).await;
    assert_eq!(off.checks.len(), 1);
    assert_eq!(seen.await.unwrap().len(), 4);
}
