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
        assert!(snippet.code.contains(&wire.url), "{}", client.language);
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
