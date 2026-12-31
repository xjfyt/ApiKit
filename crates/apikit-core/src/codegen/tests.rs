use super::*;
use crate::{Environment, Row};

fn request() -> Request {
    Request {
        method: "POST".into(),
        url: "{{baseUrl}}/items/{{id}}?tag=blue&tag={{label}}#fragment".into(),
        headers: vec![Row::new("X-Trace", "one"), Row::new("X-Trace", "two")],
        pre: vec![Row::new("id", "a/b"), Row::new("label", "节 日")],
        body_kind: "json".into(),
        body: r#"{"id":"{{id}}","detail":"{{word}}","qty":{{qty}}}"#.into(),
        ..Request::new()
    }
}

fn vars() -> Vars {
    Vars::from([
        ("baseUrl".into(), "https://example.test/v1/".into()),
        ("word".into(), "test\"1\n新".into()),
        ("qty".into(), "2".into()),
    ])
}

#[test]
fn renders_each_client_and_preserves_wire_values() {
    let req = request();
    let vars = vars();
    let (wire, _) = Wire::prepare(&req, &vars).unwrap();
    assert_eq!(
        wire.url,
        "https://example.test/v1/items/a%2Fb?tag=blue&tag=%E8%8A%82%20%E6%97%A5"
    );
    assert_eq!(wire.headers.len(), 3);
    assert_eq!(
        wire.body.unwrap(),
        r#"{"id":"a/b","detail":"test\"1\n新","qty":2}"#
    );
    for (i, client) in CLIENTS.iter().enumerate() {
        let snippet = generate(&req, &vars, i).unwrap();
        if client.language == "HTTP" {
            assert!(
                snippet
                    .code
                    .contains("POST /v1/items/a%2Fb?tag=blue&tag=%E8%8A%82%20%E6%97%A5 HTTP/1.1")
            );
        } else {
            assert!(snippet.code.contains(&wire.url), "{}", client.language);
        }
        assert!(
            snippet.code.contains("application/json"),
            "{}",
            client.language
        );
        assert!(!snippet.code.contains("{{"), "{}", client.language);
    }
    assert!(generate(&req, &vars, CLIENTS.len()).is_err());
}

#[test]
fn hides_private_fields_and_environment_before_and_after_expansion() {
    let mut row = Row::new("unusual", "s3cr3t-env");
    row.secret = true;
    let project = Project {
        environments: vec![Environment {
            id: "e".into(),
            vars: vec![
                row,
                Row::new("baseUrl", "https://example.test"),
                Row::new("alias", "{{unusual}}"),
                Row::new("token", "s3cr3t-token"),
                Row::new("keyName", "api-key"),
            ],
            ..Default::default()
        }],
        active_env: "e".into(),
        ..Default::default()
    };
    let vars = public_vars(&project);
    assert!(!format!("{vars:?}").contains("s3cr3t"));
    let mut req = Request {
        url: "{{baseUrl}}/{{alias}}?apiKey=s3cr3t-query&name={{token}}&ok=1".into(),
        method: "POST".into(),
        headers: vec![
            Row::new("X-Token", "s3cr3t-header"),
            Row::new("X-Ordinary", "{{alias}}"),
        ],
        cookies: vec![Row::new("sid", "s3cr3t-cookie")],
        auth_kind: "basic".into(),
        auth_key: "s3cr3t-user".into(),
        auth_value: "s3cr3t-password".into(),
        body_kind: "json".into(),
        body: r#"{"password":"s3cr3t-body","note":"{{alias}}","num":2}"#.into(),
        ..Request::new()
    };
    let mut pre = Row::new("hidden", "s3cr3t-pre");
    pre.secret = true;
    req.pre.push(pre);
    let snapshot = public_request(&req);
    assert!(!format!("{snapshot:?}").contains("s3cr3t"));
    for i in 0..CLIENTS.len() {
        let result = generate(&snapshot, &vars, i).unwrap();
        assert!(!format!("{result:?}").contains("s3cr3t"));
        assert!(result.code.contains(MASK));
        assert!(result.warnings[0].contains(MASK));
        assert!(result.code.contains("ok=1"));
    }
    req.body = r#"{"{{keyName}}":"s3cr3t-derived"}"#.into();
    assert!(!generate(&req, &vars, 0).unwrap().code.contains("s3cr3t"));
}

#[test]
fn linked_models_keep_public_fields_without_retaining_the_definition() {
    let mut req = request();
    req.request_schema = r##"{"$ref":"#/components/schemas/Order"}"##.into();
    req.body =
        r#"{"title":"book","lines":[{"code":"{{word}}","pin":"private-pin","sku":"P-1"}]}"#.into();
    req.example = "private-example".into();
    req.schema = "private-schema".into();
    req.validate_response = true;
    req.description = "private-description".into();
    let models = serde_json::from_value(serde_json::json!({
        "Order":{"properties":{"lines":{"type":"array","items":{"$ref":"#/components/schemas/Line"}}}},
        "Line":{"properties":{"pin":{"format":"password"},"code":{"writeOnly":true},"sku":{"type":"string"}}}
    })).unwrap();
    assert!(!public_request(&req).body.contains("book"));
    let snapshot = public_request_with_models(&req, &models);
    let serialized = serde_json::to_string(&snapshot).unwrap();
    assert!(!serialized.contains("private-") && !serialized.contains("{{word}}"));
    assert!(snapshot.request_schema.is_empty() && !snapshot.validate_response);
    assert!(snapshot.schema.is_empty() && snapshot.example.is_empty());
    let mut env = vars();
    env.insert("word".into(), "private-code".into());
    for i in 0..CLIENTS.len() {
        let code = generate(&snapshot, &env, i).unwrap().code;
        assert!(!code.contains("private-"));
        assert!(code.contains("P-1") && code.contains("book") && code.contains(MASK));
    }
    assert!(req.body.contains("private-pin") && req.validate_response);
    req.body = r#"{"title":"{{id}}","qty":{{qty}},"lines":[{"code":{{word}},"sku":"P-2"}]}"#.into();
    let snapshot = public_request_with_models(&req, &models);
    assert!(snapshot.body.contains("{{qty}}") && !snapshot.body.contains("{{word}}"));
    let (wire, _) = Wire::prepare(&snapshot, &env).unwrap();
    let body = serde_json::from_str::<Value>(&wire.body.unwrap()).unwrap();
    assert_eq!(body["qty"], 2);
    assert_eq!(body["title"], "a/b");
    assert_eq!(body["lines"][0]["code"], MASK);
    assert_eq!(body["lines"][0]["sku"], "P-2");
    req.body = r#"{"title":"book","lines":{{payload}}}"#.into();
    let snapshot = public_request_with_models(&req, &models);
    assert!(snapshot.body.contains("book") && !snapshot.body.contains("{{payload}}"));
}

#[test]
fn schema_privacy_holds_before_variable_expansion_for_every_client() {
    let mut req = request();
    req.request_schema = r##"{"properties":{"code":{"format":"password"},"data":{"$ref":"#/components/schemas/User"},"pin":{"writeOnly":true}}}"##.into();
    req.body = r#"{"code":"{{word}}","pin":"private-pin","data":{"id":"private-id"},"title":"public-title"}"#.into();
    let mut env = vars();
    env.insert("word".into(), "private-value".into());
    let snapshot = public_request(&req);
    assert!(snapshot.request_schema.is_empty());
    assert!(!snapshot.body.contains("private-") && !snapshot.body.contains("{{word}}"));
    for i in 0..CLIENTS.len() {
        let snippet = generate(&snapshot, &env, i).unwrap();
        assert!(!snippet.code.contains("private-"));
        assert!(snippet.code.contains("public-title") && snippet.code.contains(MASK));
    }
    req.body = r#"{"{{keyName}}":"private-derived"}"#.into();
    env.insert("keyName".into(), "pin".into());
    assert!(
        !generate(&req, &env, 0)
            .unwrap()
            .code
            .contains("private-derived")
    );
    req.body = "{{payload}}".into();
    env.insert("payload".into(), r#"{"pin":"private-unquoted"}"#.into());
    assert!(
        !generate(&req, &env, 0)
            .unwrap()
            .code
            .contains("private-unquoted")
    );
    req.request_schema = r#"{"format":"PASSWORD""#.into();
    assert_eq!(public_request(&req).body, store::PRIVATE);
}

#[test]
fn url_encoded_and_multipart_preserve_duplicate_names_and_mask_secrets() {
    let mut req = request();
    req.body_kind = "form".into();
    let mut disabled = Row::new("ignored", "oops");
    disabled.enabled = false;
    req.form = vec![
        Row::new("q", "a b"),
        Row::new("q", "x&y"),
        Row::new("secret", "not-for-export"),
        disabled,
    ];
    let snippets = |req: &Request| generate(req, &vars(), 0).unwrap().code;
    let code = snippets(&req);
    assert!(code.contains("q=a+b&q=x%26y&secret=REPLACE_WITH_PRIVATE_VALUE"));
    assert!(!code.contains("not-for-export") && !code.contains("oops"));
    req.body_kind = "multipart".into();
    req.headers.push(Row::new(
        "Content-Type",
        "multipart/form-data; boundary=stale",
    ));
    let code = snippets(&req);
    assert!(code.contains("multipart/form-data; boundary=ApiKitBoundary"));
    assert_eq!(code.matches("name=\"q\"").count(), 2);
    assert!(!code.contains("stale") && !code.contains("not-for-export"));
}

#[test]
fn unsupported_attachments_and_invalid_headers_never_produce_partial_examples() {
    let mut req = request();
    req.body_kind = "binary".into();
    req.body = "/private/local-file".into();
    assert!(
        !generate(&req, &vars(), 0)
            .unwrap_err()
            .contains("local-file")
    );
    req.body_kind = "multipart".into();
    let mut file = Row::new("image", "/private/local-file");
    file.file = true;
    req.form.push(file);
    assert!(generate(&req, &vars(), 2).is_err());
    req.body_kind = "none".into();
    req.headers.push(Row::new("Also", "a\r\nX-Unsafe: b"));
    assert!(generate(&req, &vars(), 0).is_err());
    req.headers.pop();
    req.headers.push(Row::new("@filename", "foo"));
    assert!(generate(&req, &vars(), 0).is_err());
}

#[test]
fn curl_roundtrip_and_script_literals_are_well_formed() {
    let mut req = request();
    req.body_kind = "text".into();
    req.body = "@body's\n\x60text\x60 $name \\ \"json\" </script>\u{2028}".into();
    req.follow = true;
    let curl = generate(&req, &vars(), 0).unwrap();
    assert!(!curl.code.contains("--location"));
    assert!(curl.warnings.iter().any(|s| s.contains("重定向")));
    let parsed = crate::curl::parse(&curl.code).unwrap();
    assert_eq!(parsed.body, req.body);
    assert_eq!(
        parsed.headers.iter().filter(|h| h.key == "X-Trace").count(),
        2
    );
    for i in 1..4 {
        let snippet = generate(&req, &vars(), i).unwrap();
        assert!(!snippet.code.contains("</script>"));
        assert!(snippet.code.contains(r"\u2028"));
        assert!(snippet.warnings.iter().any(|s| s.contains("同名")));
    }
    req.method = "GET".into();
    assert!(generate(&req, &vars(), 2).is_err());
}

#[test]
fn http_text_has_a_host_request_target_and_exact_content_length() {
    let req = Request {
        url: "https://[::1]:8443/p?x=1&x=2#skip".into(),
        method: "post".into(),
        headers: vec![
            Row::new("Host", "bad-host"),
            Row::new("Content-Length", "99"),
            Row::new("X-A", "one"),
            Row::new("X-A", "two"),
        ],
        body_kind: "text".into(),
        body: "中文".into(),
        ..Request::new()
    };
    let result = generate(&req, &Vars::new(), 12).unwrap();
    assert_eq!(
        result.code,
        concat!(
            "POST /p?x=1&x=2 HTTP/1.1\r\nHost: [::1]:8443\r\n",
            "X-A: one\r\nX-A: two\r\nContent-Type: text/plain; charset=utf-8\r\n",
            "Content-Length: 6\r\n\r\n中文"
        )
    );
    let mut req = req;
    req.body_kind = "json".into();
    req.body = r#"{"token":"hidden"}"#.into();
    let result = generate(&req, &Vars::new(), 12).unwrap();
    assert!(!result.code.contains("hidden"));
    assert!(result.warnings.iter().any(|s| s.contains("Content-Length")));
    req.method = "GET".into();
    req.body_kind = "none".into();
    assert!(
        generate(&req, &Vars::new(), 12)
            .unwrap()
            .code
            .ends_with("\r\n\r\n")
    );
}

#[test]
fn shell_arguments_and_httpie_special_items_are_never_treated_as_file_inputs() {
    let mut req = request();
    req.body_kind = "text".into();
    req.body = "@text's $(literal) 中文".into();
    let vars = vars();
    let httpie = generate(&req, &vars, 14).unwrap();
    let wget = generate(&req, &vars, 15).unwrap();
    assert!(httpie.code.contains("--ignore-stdin"));
    assert!(httpie.code.contains(r"--raw='@text'\''s $(literal) 中文'"));
    assert!(wget.code.contains("--max-redirect=0"));
    assert!(
        wget.code
            .contains(r"--body-data='@text'\''s $(literal) 中文'")
    );
    assert!(wget.code.ends_with("%E6%97%A5'"));
    for v in ["@file", "  @file", "=term", r"\token"] {
        req.headers = vec![Row::new("X-Data", v)];
        assert!(generate(&req, &vars, 14).is_err());
    }
    req.headers.clear();
    req.method = "--help".into();
    assert!(generate(&req, &vars, 14).is_err());
}

#[test]
fn python_http_client_preserves_duplicate_headers_and_utf8_bytes() {
    let mut req = request();
    let code = generate(&req, &vars(), 16).unwrap();
    assert_eq!(code.code.matches("conn.putheader(\"X-Trace\"").count(), 2);
    assert!(code.code.contains("HTTPSConnection"));
    assert!(code.code.contains("conn.endheaders(body)"));
    assert!(code.warnings.is_empty());
    req.url = "http://example.test/".into();
    req.method = "GET".into();
    req.body_kind = "none".into();
    let code = generate(&req, &vars(), 16).unwrap().code;
    assert!(code.contains("HTTPConnection"));
    assert!(code.contains("conn.endheaders()"));
}
