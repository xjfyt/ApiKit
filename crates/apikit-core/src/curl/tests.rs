use super::*;

const EXAMPLE: &str = "https://example.test/v1/list";

fn draft(args: &str) -> Request {
    parse(&format!("curl '{EXAMPLE}' {args}")).unwrap()
}

fn bytes(r: &Request) -> String {
    if r.body_kind == "form" {
        encode_form(&r.form)
    } else {
        r.body.clone()
    }
}

#[test]
fn clipboard_from_developer_tools() {
    let raw = r#"curl 'https://example.test/v1/list?k=&k=two&flag&z=a+b%2B' \
      -H 'accept: */*' \
      -H 'accept-language: zh-CN,zh;q=0.9,en;q=0.8' \
      -H 'content-type: application/json; charset=UTF-8' \
      -b 'mode=test; opaque=abc==' \
      -H 'sec-ch-ua: "Chromium";v="123", "Browser";v="123"' \
      -H 'sec-fetch-site: same-origin' \
      -H 'x-demo: first' \
      -H 'x-demo: second' \
      --data-raw '{"text":"你好","enabled":true}' \
      --compressed"#;
    let req = parse(raw).unwrap();
    assert_eq!(req.method, "POST");
    assert_eq!(req.url, format!("{EXAMPLE}?k=&k=two&flag&z=a+b%2B"));
    assert_eq!(
        req.headers[3].value,
        r#""Chromium";v="123", "Browser";v="123""#
    );
    assert_eq!(req.headers[5].value, "first");
    assert_eq!(req.headers[6].value, "second");
    assert_eq!(req.headers[7].value, "gzip, deflate, br");
    assert_eq!(req.cookies[1].value, "abc==");
    assert!(req.cookies.iter().all(|r| r.secret));
    assert_eq!(req.body_kind, "json");
    assert_eq!(req.body, r#"{"text":"你好","enabled":true}"#);
}

#[test]
fn common_command_variants() {
    for (args, want, body_kind) in [
        ("", "GET", "none"),
        ("-sSLi", "GET", "none"),
        ("-LIXHEAD", "HEAD", "none"),
        ("--request=OPTIONS", "OPTIONS", "none"),
        ("-XDELETE -H'Accept: */*'", "DELETE", "none"),
        ("-XPATCH --json '{}'", "PATCH", "json"),
        (
            "-H 'Content-Type: application/x-demo+json' --data-raw '[]'",
            "POST",
            "json",
        ),
        (
            "-H 'Content-Type: application/xml' -d'<doc/>'",
            "POST",
            "xml",
        ),
        ("--data-binary 'plain' -XPUT", "PUT", "text"),
        ("--form-string 'title=Two Words'", "POST", "multipart"),
        ("--data-raw 'foo=yes&foo='", "POST", "form"),
        ("-GXPOST --data-urlencode 'q=search'", "POST", "none"),
        ("-GI -d 'q=search'", "HEAD", "none"),
        ("-XGET -d value", "GET", "text"),
        ("--compressed -H 'Accept-Encoding: gzip'", "GET", "none"),
    ] {
        let r = draft(args);
        assert_eq!((&*r.method, &*r.body_kind), (want, body_kind), "{args}");
        assert!(
            r.headers
                .iter()
                .filter(|h| h.key.eq_ignore_ascii_case("accept-encoding"))
                .count()
                <= 1
        );
    }
    let r = parse("curl.exe --url='https://example.test/v1/list' -m2.5 --location").unwrap();
    assert_eq!(r.url, EXAMPLE);
    assert!(r.follow);
    assert_eq!(r.timeout_ms, 2500);
}

#[test]
fn quoting_and_unicode() {
    for (args, want) in [
        ("--data-raw ''", ""),
        ("-d 'a'\"b\"'c'", "abc"),
        (r#"-d 'it'\''s here'"#, "it's here"),
        (r#"-d "a\"b""#, "a\"b"),
        (r#"-d "path\\file\test""#, r#"path\file\test"#),
        (r#"-d $'A\nB\r\nC\tD'"#, "A\nB\r\nC\tD"),
        (r#"-d $'\xE6\x9D\xB1\344\272\254'"#, "東京"),
        (r#"-d $'\u4e2d\U0001F344'"#, "中🍄"),
        (r#"-d $'Joe\'s 猫'"#, "Joe's 猫"),
        (r#"-d 'a; $(literal) | $HOME'"#, "a; $(literal) | $HOME"),
        ("-d unquoted\\ space", "unquoted space"),
        ("--data-raw \\\r\n  '多行\n文本'", "多行\n文本"),
    ] {
        let r = draft(args);
        assert_eq!(bytes(&r), want);
        let restored = parse(&export(&r)).unwrap();
        assert_eq!(bytes(&restored), want, "{args}");
    }
}

#[test]
fn data_and_form_bytes_are_not_normalized() {
    for (args, want) in [
        ("-da=1 -db=2 -da=3", "a=1&b=2&a=3"),
        ("--data-raw '@literal'", "@literal"),
        ("--data-binary 'a\nb'", "a\nb"),
        (
            "--data-urlencode 'q=上海 +/=:~'",
            "q=%E4%B8%8A%E6%B5%B7+%2B%2F%3D%3A~",
        ),
        ("--data-urlencode '=foo=bar'", "foo%3Dbar"),
        ("--data-urlencode 'a b'", "a+b"),
        (
            "--data-urlencode 'name=name@example.test'",
            "name=name%40example.test",
        ),
        ("--data 'k=%2b&q=%20&flag'", "k=%2b&q=%20&flag"),
        ("--data '&&k=&'", "&&k=&"),
        ("-d 'x=1&x=2&x='", "x=1&x=2&x="),
        ("--json '[1' --json ',2]'", "[1,2]"),
        ("--data-ascii abc -d ''", "abc&"),
    ] {
        let r = draft(args);
        assert_eq!(bytes(&r), want, "{args}");
        let back = parse(&export(&r)).unwrap();
        assert_eq!(bytes(&back), want, "{args}");
    }
    let r = draft("-d 'k=a+b&k=a%2Bb'");
    assert_eq!(r.form[0].value, "a b");
    assert_eq!(r.form[1].value, "a+b");
}

#[test]
fn get_preserves_raw_query_and_fragment() {
    let r = parse(
        "curl -G 'https://example.test/v1/list?a=old&x=%2b#anchor' -d a=2 --data-urlencode 'n=1 2'",
    )
    .unwrap();
    assert_eq!(r.url, format!("{EXAMPLE}?a=old&x=%2b&a=2&n=1+2#anchor"));
    assert!(r.form.is_empty());
    assert_eq!(r.body_kind, "none");
    assert_eq!(r.method, "GET");
}

#[test]
fn local_files_are_unbound() {
    for arg in [
        "-d @private.bin",
        "--data-binary @private.bin",
        "--json @private.bin",
        "-F 'doc=@private.bin;type=image/png'",
        "-F 'doc=@-'",
    ] {
        let (r, warnings) = parse_with_warnings(&format!("curl {EXAMPLE} {arg}")).unwrap();
        assert!(!warnings.is_empty());
        assert!(r.body.is_empty());
        assert!(r.body_kind == "binary" || r.form.iter().any(|r| r.file && r.value.is_empty()));
        assert!(
            !serde_json::to_string(&(r.clone(), warnings))
                .unwrap()
                .contains("private.bin")
        );
        assert!(export(&r).starts_with('#'));
    }
    let r = draft("--form-string 'note=@literal;not-a-file' -F 'title=上传'");
    assert!(!r.form[0].file);
    assert_eq!(r.form[0].value, "@literal;not-a-file");
    assert_eq!(parse(&export(&r)).unwrap().form, r.form);
}

#[test]
fn sensitive_fields_are_marked_and_never_copied() {
    for args in [
        "-H 'Authorization: Bearer hide-me'",
        "-H 'Cookie: x=hide-me'",
        "-b 'hello=hide-me'",
        "-H 'X-API-Key: hide-me'",
        "-u 'alice:hide-me:two'",
        "--json '{\"password\":\"hide-me\"}'",
        "-d 'password=hide-me'",
        "-F 'api_key=hide-me'",
        "-G --data-urlencode 'token=hide-me'",
    ] {
        let r = draft(args);
        let copied = export(&r);
        assert!(!copied.contains("hide-me"), "{args}");
        assert!(copied.contains("__APIKIT_PRIVATE__"));
    }
    let r = draft("-H 'Authorization: Bearer hide-me'");
    assert!(r.headers[0].secret);
    let r = draft("-u 'alice:a:b:c'");
    assert_eq!(r.auth_key, "alice");
    assert_eq!(r.auth_value, "a:b:c");
}

#[test]
fn standalone_curl_redacts_only_the_unresolved_branch_and_private_fields() {
    let mut req = draft(
        r#"--json '{"pin":"private-pin","data":{"code":"private-code"},"name":"public-title"}'"#,
    );
    req.request_schema = r##"{"properties":{"data":{"$ref":"#/components/schemas/User"},"pin":{"writeOnly":true}}}"##.into();
    let command = export(&req);
    assert!(!command.contains("private-"));
    assert!(command.contains("public-title"));
    assert_eq!(command.matches("__APIKIT_PRIVATE__").count(), 2);
    assert!(req.body.contains("private-pin"));
}

#[test]
fn curl_resolves_models_before_redacting_private_templates() {
    let mut req = draft(r#"--json '{"code":"{{internal}}","name":"{{title}}","count":3}'"#);
    req.request_schema = r##"{"$ref":"#/components/schemas/Item"}"##.into();
    let models = serde_json::from_value(serde_json::json!({
        "Item":{"properties":{"code":{"writeOnly":true},"name":{"type":"string"}}}
    }))
    .unwrap();
    let command = export_with_models(&req, &models);
    assert!(command.contains("{{title}}") && command.contains("count"));
    assert!(command.contains(store::PRIVATE) && !command.contains("{{internal}}"));
    assert!(!export(&req).contains("count"));
}

#[test]
fn ignores_insecure_but_warns() {
    let (r, notes) = parse_with_warnings("curl -kL https://example.test").unwrap();
    assert!(r.follow);
    assert!(notes.iter().any(|x| x.contains("-k")));
    assert!(!export(&r).contains("insecure"));
}

#[test]
fn cannot_execute_shell_or_load_config_or_hidden_headers() {
    for cmd in [
        "curl https://example.test | echo hi",
        "curl https://example.test; echo hi",
        "curl https://example.test && echo hi",
        "curl https://example.test > out",
        "curl https://example.test\ncurl https://example.test",
        "curl https://example.test -H \"$X\"",
        "curl https://example.test -d $(echo hi)",
        "curl https://example.test --config file",
        "curl https://example.test -Kconfig",
        "curl https://example.test -H @secret",
        "curl https://example.test -b cookie.jar",
        "curl https://example.test -F 'name=<file'",
        "curl https://example.test --data-urlencode 'key@file'",
        "curl https://example.test -H $'bad: value\\nother: bad'",
        "curl https://example.test -d $'bad\\x00data'",
        "curl https://example.test --next https://example.test/other",
        "curl https://example.test https://example.test/other",
        "curl https://example.test --unexpected",
        "curl https://example.test -F x=y -d x=y",
        "curl file:///example",
        "curl https://hide-me@example.test",
        "curl https://example.test -d 'unclosed hide-me",
        "curl https://example.test -d",
        "curl https://example.test -XHEAD -d x",
        "curl https://example.test -u name",
        "curl https://example.test -m NaN",
        "/unknown curl https://example.test",
        "curl",
        "",
    ] {
        let e = parse(cmd).unwrap_err();
        assert!(!e.contains("hide-me"));
    }
}

#[test]
fn terminal_copy_does_not_reinterpret_arguments() {
    let mut req = Request::new();
    req.url = EXAMPLE.into();
    req.method = "POST".into();
    req.body_kind = "text".into();
    req.body = "@literal; $(echo test) 'abc' \n > foo".into();
    req.headers.push(Row::new("X-Demo", "O'Neil"));
    let command = export(&req);
    assert!(command.contains("--data-raw"));
    let back = parse(&command).unwrap();
    assert_eq!(back.body, req.body);
    assert_eq!(back.headers[0].value, req.headers[0].value);
    req.headers.push(Row::new("@file", "must-not-emit"));
    assert!(export(&req).starts_with('#'));
}

#[tokio::test]
async fn imported_request_reaches_only_loopback_with_original_target_and_bytes() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_util::sync::CancellationToken;
    let service = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let endpoint = service.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = service.accept().await.unwrap();
        let mut captured = Vec::new();
        let mut buf = [0; 2048];
        loop {
            let len = socket.read(&mut buf).await.unwrap();
            assert!(len != 0 && captured.len() < 8192);
            captured.extend_from_slice(&buf[..len]);
            if captured.ends_with(b"n=1&n=2&note=a+b%2Bc") {
                break;
            }
        }
        socket
            .write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .await
            .unwrap();
        String::from_utf8(captured).unwrap()
    });
    let req=parse(&format!("curl 'http://{endpoint}/list?flag&x=%2b&x=a+b' -XPATCH -H 'X-Probe: one' -H 'X-Probe: two' -d n=1 -d n=2 --data-urlencode 'note=a b+c'")).unwrap();
    let out = tokio::time::timeout(
        Duration::from_secs(6),
        crate::http::execute(&req, &Default::default(), CancellationToken::new()),
    )
    .await
    .unwrap();
    assert!(out.error.is_empty(), "{}", out.error);
    assert_eq!(out.status, 201);
    let wire = server.await.unwrap();
    assert!(wire.starts_with("PATCH /list?flag&x=%2b&x=a+b HTTP/1.1\r\n"));
    assert!(
        wire.to_ascii_lowercase()
            .contains("\r\nx-probe: one\r\nx-probe: two\r\n")
    );
    assert_eq!(
        wire.split_once("\r\n\r\n").unwrap().1,
        "n=1&n=2&note=a+b%2Bc"
    );
}
#[test]
fn only_negotiates_supported_content_codings() {
    let (r, notes) = parse_with_warnings(
        "curl --compressed https://example.test -H 'Accept-Encoding: gzip;q=0.5, br, zstd'",
    )
    .unwrap();
    assert_eq!(r.headers[0].value, "gzip;q=0.5, br");
    assert!(!notes.is_empty());
    let r = draft("-H 'Accept-Encoding: zstd'");
    assert_eq!(r.headers[0].value, "identity");
}

#[test]
fn copied_relative_path_uses_environment_base_instead_of_a_local_path() {
    let mut r = Request::new();
    r.url = "/v1/accounts/3?items=2".into();
    let (back, warnings) = parse_with_warnings(&export(&r)).unwrap();
    assert!(!warnings.is_empty());
    assert_eq!(back.url, "{{baseUrl}}/v1/accounts/3?items=2");
}

#[test]
fn escaped_terminal_space_and_encoded_templates_are_literal() {
    let r = draft("--data-raw preserve\\ \n   ");
    assert_eq!(r.body, "preserve ");
    let r = draft("-d 'field=%7B%7Bvariable%7D%7D'");
    assert_eq!(r.body_kind, "text");
    assert_eq!(r.body, "field=%7B%7Bvariable%7D%7D");
}

#[tokio::test]
async fn unbound_files_block_before_any_network_io() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    for args in ["--data-binary @unbound.bin", "-F doc=@unbound.pdf"] {
        let r = parse(&format!("curl http://{addr}/files {args}")).unwrap();
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            crate::http::execute(
                &r,
                &Default::default(),
                tokio_util::sync::CancellationToken::new(),
            ),
        )
        .await
        .unwrap();
        assert!(out.error.contains("选择"), "{}", out.error);
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
