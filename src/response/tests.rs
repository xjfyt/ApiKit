use super::*;
use apikit_core::{Row, Vars, runner};

fn response(body: &str) -> Response {
    Response {
        status: 200,
        body: body.into(),
        bytes: body.as_bytes().to_owned(),
        size: body.len(),
        ..Default::default()
    }
}

#[test]
fn leaf_actions_replay_against_original_json() {
    let resp = response(
        r#"{"empty":[],"items":[{},{"product.sku":"007","price":123,"nested":[null,true]}],"more":{"id":3}}"#,
    );
    let pretty = Document::new(Page::Pretty, Some(&resp), &Request::new(), false);
    let index = pretty
        .lines
        .iter()
        .position(|row| pretty.text[row.span.clone()].contains("product.sku"))
        .unwrap();
    let field = pretty.field(index).unwrap();
    assert_eq!(field.path, r#"$.items[1]["product.sku"]"#);
    let check = field.assertion();
    assert_eq!(check.expected, r#""007""#);
    let (checks, captures) = runner::evaluate(&resp, &[check, field.capture()], &Vars::new());
    assert!(checks.iter().all(|c| c.passed));
    assert_eq!(captures["productsku"], "007");
    for (idx, _) in pretty.lines.iter().enumerate() {
        if let Some(field) = pretty.field(idx) {
            assert!(runner::evaluate(&resp, &[field.assertion()], &Vars::new()).0[0].passed);
        }
    }
}

#[test]
fn secret_fields_do_not_become_assertion_literals() {
    let resp = response(r#"{"access_token":"private-value","title":"{{name}}"}"#);
    let doc = Document::new(Page::Pretty, Some(&resp), &Request::new(), false);
    for idx in [1, 2] {
        let rule = doc.field(idx).unwrap().assertion();
        assert!(rule.expected.is_empty());
        assert_eq!(rule.op, "exists");
    }
}

#[test]
fn binary_and_headers_have_different_safe_previews() {
    let mut resp = response("A\u{0}Z");
    resp.headers = vec![
        Row::new("X-Header", "value"),
        Row::new("set-cookie", "auth=abc; Secure; Path=/"),
        Row::new("Set-Cookie", "ui=xyz; Secure"),
    ];
    let request = Request::new();
    let doc = Document::new(Page::Pretty, Some(&resp), &request, false);
    assert!(doc.text.contains("41 00 5a"));
    for page in [Page::Headers, Page::Cookies] {
        let hidden = Document::new(page, Some(&resp), &request, false);
        assert!(!hidden.text.contains("abc") && !hidden.text.contains("xyz"));
        let shown = Document::new(page, Some(&resp), &request, true);
        assert!(shown.text.contains("abc") && shown.text.contains("xyz"));
        assert_eq!(shown.text.contains("X-Header"), page == Page::Headers);
    }
}

#[test]
fn variable_byte_search_survives_wrap_and_tab_changes() {
    let req = Request::new();
    let resp = response(&format!("{}测a中\r\n测a中", "a".repeat(767)));
    let mut doc = Document::new(Page::Raw, Some(&resp), &req, false);
    assert!(doc.search("a测a中"));
    assert!(!doc.search("a测a中"));
    assert_eq!(doc.matches.len(), 1);
    assert_eq!(doc.hits.len(), 2);
    assert!(doc.search("测a中"));
    assert_eq!(doc.matches.len(), 2);
    let mut viewer = Viewer {
        document: Some(doc),
        ..Viewer::default()
    };
    viewer.change_match(false);
    assert_eq!(viewer.current, 1);
    viewer.change_match(true);
    assert_eq!(viewer.current, 0);
    apply(
        Action::Tab(Page::Checks),
        &mut viewer,
        Some(&resp),
        &mut Request::new(),
    )
    .unwrap();
    assert!(viewer.document.is_none());
}

#[test]
fn large_preview_does_not_mutate_or_index_entire_transport_payload() {
    let resp = response(&"中".repeat(600_000));
    let doc = Document::new(Page::Pretty, Some(&resp), &Request::new(), false);
    assert!(doc.text.len() <= 1 << 20);
    assert!(resp.body.starts_with(&doc.text));
    assert_eq!(resp.bytes.len(), 1_800_000);
    assert!(!doc.notice.is_empty());
    assert!(
        doc.lines
            .iter()
            .all(|row| doc.text[row.span.clone()].len() <= 768)
    );
}

#[test]
fn offscreen_visible_field_exposes_an_assertion_action() {
    let mut renderer =
        folio_render::Renderer::offscreen(810., 320., 1., WHITE, None, None).unwrap();
    let mut state = Interact::default();
    let mut viewer = Viewer::default();
    let req = Request {
        example: r#"{"id":42}"#.into(),
        ..Request::new()
    };
    let area = r(0., 0., 810., 320.);
    let mut paint = |state: &mut Interact, mouse| {
        renderer.invalidate();
        state.hits.clear();
        renderer.draw(|f| {
            let mut ui = Ui {
                f,
                mouse,
                clip: area,
                io: state,
            };
            draw(&mut ui, area, &mut viewer, None, &req, false, None, &[]);
        });
    };
    paint(&mut state, (-1., -1.));
    let row = state.hits.rect_of(&A::Resp(Action::Hover(1))).unwrap();
    let point = (row.right() - 110., row.y + row.h / 2.);
    paint(&mut state, point);
    let Some(A::AddRule(rule)) = state.hits.at(point.0, point.1) else {
        panic!("missing assertion hot spot")
    };
    assert_eq!(rule.path, "$.id");
    assert_eq!(rule.expected, "42");
    assert_eq!(rule.op, "eq");
}

#[test]
fn stream_repaint_preserves_source_search_and_never_reuses_a_different_transcript() {
    let mut v = Viewer::default();
    let mut req = Request::new();
    let mut r = response("data: delta");
    r.llm = Some(apikit_core::llm::Output {
        streaming: true,
        protocol: "Responses".into(),
        text: "**你好**".into(),
        ..Default::default()
    });
    v.begin(None, false);
    v.receive(&r, false);
    assert_eq!(v.page, Page::Model);
    v.scroll(0., -1.);
    assert!(v.detached);
    apply(Action::Section(Section::Source), &mut v, Some(&r), &mut req).unwrap();
    apply(Action::Search, &mut v, Some(&r), &mut req).unwrap();
    v.find = "世界".into();
    r.llm.as_mut().unwrap().text.push_str("，世界");
    v.receive(&r, true);
    assert!(v.search);
    assert_eq!(model::source(&r, v.section), "**你好**，世界");
    v.begin(Some(&r), false);
    assert!(!v.search);
    v.receive(&response("ordinary"), true);
    assert_eq!(v.page, Page::Pretty);
}

#[test]
fn tool_only_results_do_not_land_on_an_empty_answer() {
    let mut v = Viewer::default();
    let mut r = response("{}");
    r.llm = Some(apikit_core::llm::Output {
        tools: "weather({})".into(),
        complete: true,
        ..Default::default()
    });
    v.begin(None, false);
    v.receive(&r, true);
    assert_eq!(v.section, Section::Tools);
    assert_eq!(model::source(&r, v.section), "weather({})");
}
