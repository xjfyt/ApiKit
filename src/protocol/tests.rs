use super::*;
use crate::tests::{fixture, snap};
use apikit_core::{Request, Vars, http, store};
use folio_render::Renderer;
use serde_json::{Value, json};

fn message(req: &Request) -> Value {
    serde_json::from_str(&req.body).unwrap()
}

fn header<'a>(req: &'a Request, key: &str) -> Option<&'a str> {
    req.headers
        .iter()
        .find(|r| r.key.eq_ignore_ascii_case(key) && r.enabled)
        .map(|r| r.value.as_str())
}

#[test]
fn graphql_preserves_operation_document_and_variable_types_in_http_draft() {
    let (rt, mut app) = fixture();
    let w = &mut app.work;
    let old = w.tab().request.clone();
    let n = w.tabs.len();
    w.protocol.start(false);
    w.protocol
        .edit(&Field::Endpoint, "{{baseUrl}}/graphql".into());
    let document = "query Items($limit: Int) {\n  items(limit: $limit) { id }\n}";
    w.protocol.edit(&Field::Document, document.into());
    w.protocol.edit(
        &Field::Variables,
        r#"{"limit":4,"filters":["图书"]}"#.into(),
    );
    w.protocol.edit(&Field::Operation, " Items ".into());
    apply(w, Action::Format).unwrap();
    w.command(A::Send, Rect::default()).unwrap();
    assert_eq!(w.tabs.len(), n + 1);
    assert_eq!(w.tabs[0].request, old);
    assert!(!w.protocol.open);
    assert_eq!(w.tab().page, 1);
    assert!(w.tab().running.is_none() && w.tab().dirty);
    let req = &w.tab().request;
    assert_eq!(req.method, "POST");
    assert!(req.quick && !req.follow);
    assert_eq!(req.body_kind, "json");
    assert_eq!(
        header(req, "Accept"),
        Some("application/graphql-response+json, application/json")
    );
    let expected = json!({"query":document, "variables":{"limit":4, "filters":["图书"]}, "operationName":"Items"});
    assert_eq!(message(req), expected);
    let vars = Vars::from([("baseUrl".into(), "https://example.com".into())]);
    let msg = rt
        .block_on(http::build_in_memory(req, &vars, &http::Jar::default()))
        .unwrap();
    assert_eq!(msg.url().as_str(), "https://example.com/graphql");
    assert_eq!(msg.headers()["content-type"], "application/json");
    assert_eq!(
        serde_json::from_slice::<Value>(msg.body().unwrap().as_bytes().unwrap()).unwrap(),
        expected
    );
}

#[test]
fn malformed_drafts_are_left_intact_and_do_not_replace_an_active_request() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let n = w.tabs.len();
    w.protocol.start(false);
    for bad in [
        "",
        "file:///private",
        "//example.com",
        "http://a:b@example.com",
    ] {
        w.protocol.edit(&Field::Endpoint, bad.into());
        assert!(apply(w, Action::Build).is_err());
    }
    w.protocol.edit(&Field::Endpoint, "/graphql".into());
    for bad in ["[1]", "{", "123", "null"] {
        w.protocol.edit(&Field::Variables, bad.into());
        assert!(apply(w, Action::Format).is_err());
        assert!(apply(w, Action::Build).is_err());
        assert_eq!(w.protocol.graphql.variables, bad);
    }
    w.protocol.edit(&Field::Variables, String::new());
    for bad in ["1Test", "Unclosed query", "A-B"] {
        w.protocol.edit(&Field::Operation, bad.into());
        assert!(apply(w, Action::Build).is_err());
    }
    w.protocol.edit(&Field::Operation, String::new());
    let req = payload::build(w).unwrap();
    assert_eq!(message(&req), json!({"query": w.protocol.graphql.document}));
    assert_eq!(w.tabs.len(), n);
    assert!(w.protocol.open);
}

#[test]
fn mcp_handshake_and_request_headers_observe_the_selected_revision() {
    let (rt, mut app) = fixture();
    let w = &mut app.work;
    let c = &mut w.protocol;
    c.start(true);
    c.edit(&Field::Endpoint, "https://example.com/mcp".into());
    c.edit(&Field::Session, "old-id".into());
    apply(w, Action::Version("2025-06-18")).unwrap();
    apply(w, Action::Build).unwrap();
    let init = &w.tab().request;
    assert_eq!(message(init)["params"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        header(init, "Accept"),
        Some("application/json, text/event-stream")
    );
    assert!(header(init, "MCP-Protocol-Version").is_none());
    assert!(header(init, "MCP-Session-Id").is_none());
    assert!(w.protocol.rpc.session.is_empty());
    w.protocol.start(true);
    apply(w, Action::Method(Method::Ready)).unwrap();
    for bad in ["a\r\nb", "not visible", "中文"] {
        w.protocol.edit(&Field::Session, bad.into());
        assert!(payload::build(w).is_err());
    }
    w.protocol.edit(&Field::Session, "synthetic-id".into());
    let ready = payload::build(w).unwrap();
    assert_eq!(
        message(&ready),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    );
    assert_eq!(header(&ready, "MCP-Protocol-Version"), Some("2025-06-18"));
    let msg = rt
        .block_on(http::build_in_memory(
            &ready,
            &Vars::new(),
            &http::Jar::default(),
        ))
        .unwrap();
    assert_eq!(msg.headers()["mcp-session-id"], "synthetic-id");
    assert!(
        !http::message_preview(&ready, &msg)
            .1
            .contains("synthetic-id")
    );
    assert!(
        !serde_json::to_string(&store::redact(&ready))
            .unwrap()
            .contains("synthetic-id")
    );
    w.protocol
        .edit(&Field::Endpoint, "https://other.example.com".into());
    assert!(header(&payload::build(w).unwrap(), "MCP-Session-Id").is_none());
}

#[test]
fn mcp_keeps_arguments_and_cursors_separate_between_methods() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    w.protocol.start(true);
    w.protocol.edit(&Field::Endpoint, "/mcp".into());
    for method in [Method::Tools, Method::Resources, Method::Prompts] {
        apply(w, Action::Method(method)).unwrap();
        assert_eq!(message(&payload::build(w).unwrap())["params"], json!({}));
        w.protocol.edit(&Field::Cursor, "offset".into());
        let req = payload::build(w).unwrap();
        assert_eq!(message(&req)["params"], json!({"cursor":"offset"}));
        assert_eq!(message(&req)["method"], method.key());
        assert_ne!(
            message(&payload::build(w).unwrap())["id"],
            message(&req)["id"]
        );
    }
    apply(w, Action::Method(Method::Read)).unwrap();
    w.protocol.edit(&Field::Name, "example://guide".into());
    assert_eq!(
        message(&payload::build(w).unwrap())["params"],
        json!({"uri":"example://guide"})
    );
    apply(w, Action::Method(Method::Call)).unwrap();
    assert!(payload::build(w).is_err());
    w.protocol.edit(&Field::Name, "search".into());
    w.protocol.edit(&Field::Arguments, r#"{"count":2}"#.into());
    let call = message(&payload::build(w).unwrap());
    assert_eq!(
        call["params"],
        json!({"name":"search","arguments":{"count":2}})
    );
    apply(w, Action::Method(Method::Get)).unwrap();
    w.protocol.edit(&Field::Name, "guide".into());
    w.protocol.edit(&Field::Arguments, r#"{"count":1}"#.into());
    assert!(payload::build(w).is_err());
    w.protocol
        .edit(&Field::Arguments, r#"{"language":"zh"}"#.into());
    assert_eq!(
        message(&payload::build(w).unwrap())["params"]["arguments"],
        json!({"language":"zh"})
    );
}

#[test]
fn composers_are_reachable_and_keep_http_drafts_in_the_background() {
    let (_rt, mut app) = fixture();
    app.work.motion = false;
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.act(A::OpenProtocol(false));
    app.work
        .change(&F::Protocol(Field::Endpoint), "{{baseUrl}}/graphql".into());
    snap(&mut g, &mut app, "protocol-graphql");
    assert!(app.io.fields.contains(&F::Protocol(Field::Document)));
    assert!(app.io.hits.rect_of(&A::Send).is_none());
    app.act(A::OpenProtocol(true));
    app.work
        .change(&F::Protocol(Field::Endpoint), "{{baseUrl}}/mcp".into());
    snap(&mut g, &mut app, "protocol-init");
    for method in Method::ALL {
        assert!(
            app.io
                .hits
                .rect_of(&A::Protocol(Action::Method(method)))
                .is_some()
        );
    }
    app.act(A::Protocol(Action::Method(Method::Call)));
    app.act(A::Theme(crate::theme::Mode::Dark));
    app.work
        .change(&F::Protocol(Field::Name), "search_products".into());
    app.work.change(
        &F::Protocol(Field::Arguments),
        "{\n  \"q\": \"笔袋\"\n}".into(),
    );
    snap(&mut g, &mut app, "protocol-mcp-dark");
    for key in [Field::Session, Field::Name, Field::Arguments] {
        assert!(app.io.fields.contains(&F::Protocol(key)));
    }
    assert!(app.io.hits.rect_of(&A::Protocol(Action::Build)).is_some());
    app.act(A::Protocol(Action::Close));
    assert!(!app.work.special_pane());
    app.act(A::OpenProtocol(false));
    assert_eq!(app.work.protocol.graphql.endpoint, "{{baseUrl}}/graphql");
}
