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
async fn body_timeout_and_cancellation_drop_inflight_body() {
    for cancel in [true, false] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let req = Request {
            url: format!("http://{}", listener.local_addr().unwrap()),
            timeout_ms: if cancel { 3000 } else { 150 },
            ..Request::new()
        };
        let token = CancellationToken::new();
        let switch = token.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-length: 100\r\n\r\nabc")
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            if cancel {
                switch.cancel();
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        });
        let r = execute(&req, &Vars::new(), token).await;
        server.abort();
        assert!(
            r.error.contains(if cancel { "取消" } else { "超时" }),
            "{}",
            r.error
        );
        assert!(r.checks.is_empty());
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
        body: r#"{"privateKey":"private-body","item":"not-private"}"#.into(),
        ..Request::new()
    };
    let vars = Vars::new();
    let pool = client().await.unwrap();
    let target = resolve_url(&req.url, &vars).unwrap();
    let jar = Jar::default();
    let built = request::build(pool, &req, &vars, &jar, &Method::POST, &target, true)
        .await
        .unwrap();
    assert_eq!(built.headers()["authorization"], "Basic dGVzdDp0ZXN0");
    let summary = request::summary(&built, &req, true, &req.url);
    for private in ["dGVzdDp0ZXN0", "private-field", "private-body"] {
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
