use super::*;
use crate::tests::{fixture, snap};
use folio_render::Renderer;
use serde_json::json;
use std::rc::Rc;

#[test]
fn cached_preview_is_invalidated_by_draft_and_project_model_edits() {
    let mut project = Project::default();
    let mut req = Request::new();
    req.schema = r##"{"$ref":"#/components/schemas/Product"}"##.into();
    project
        .models
        .insert("Product".into(), json!({"type":"object"}));
    let mut cache = DesignState::default();
    let first = cache.preview(&req, &[], &project, 900.);
    req.auth_value = "private".into();
    assert!(Rc::ptr_eq(
        &first,
        &cache.preview(&req, &[], &project, 900.)
    ));
    project.models.insert(
        "Product".into(),
        json!({"properties":{"id":{"type":"integer"},"sku":{"type":"string"}}}),
    );
    project.revision += 1;
    let next = cache.preview(&req, &[], &project, 900.);
    assert!(next.height() > first.height());
    req.example = r#"{"id":27,"sku":"56A"}"#.into();
    let sample = cache.preview(&req, &[], &project, 900.);
    assert!(sample.height() > next.height());
    req.request_schema.clone_from(&req.schema);
    assert!(!Rc::ptr_eq(
        &sample,
        &cache.preview(&req, &[], &project, 900.)
    ));
}

fn click(app: &mut crate::App, action: A) {
    let target = app.io.hits.rect_of(&action).expect("visible action");
    let x = target.x + target.w / 2.;
    let y = target.y + target.h / 2.;
    app.pointer_down(x, y);
    app.pointer_up(x, y);
}

#[test]
fn design_links_request_only_checks_examples_locally_and_switches_panes() {
    let (_rt, mut app) = fixture();
    let model = "订单/创建~1".to_owned();
    app.work.projects[0].models.insert(
        model.clone(),
        json!({
            "type":"object",
            "required":["sku","quantity"],
            "properties": {
                "sku":{"type":"string","description":"商品编号"},
                "quantity":{"type":"integer","description":"商品数量"},
                "customer":{"type":"object","description":"收货信息","properties":{
                    "name":{"type":"string","description":"收货人"},
                    "city":{"type":"string","description":"所在城市"}
                }}
            }
        }),
    );
    let tab = app.work.t();
    tab.request = Request {
        method:"POST".into(), url:"https://example.test/v1/orders".into(),
        name:"提交订单".into(), folder:"订单管理".into(),
        description:"提交商品编号与数量，返回订单编号和处理状态。".into(),
        body_kind:"json".into(), body:r#"{"sku":"S-01","quantity":2}"#.into(),
        schema:r#"{"type":"object","required":["orderId"],"properties":{"orderId":{"type":"integer","description":"订单编号"},"status":{"type":"string","description":"处理状态"}}}"#.into(),
        example:"{\n  \"orderId\": 735, \"status\": \"created\"\n}".into(),
        ..Request::new()
    };
    tab.query.clear();
    let original_response = tab.request.schema.clone();
    app.act(A::Page(8));
    let mut g = Renderer::offscreen(1350., 822., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "design-entry");
    click(&mut app, A::Resource(Resource::RequestSchemaMenu));
    snap(&mut g, &mut app, "design-request-menu");
    click(
        &mut app,
        A::Resource(Resource::AttachRequest(model.clone())),
    );
    let t = app.work.tab();
    assert_eq!(t.request.schema, original_response);
    assert_eq!(
        t.request.request_schema,
        r##"{"$ref":"#/components/schemas/订单~1创建~01"}"##
    );
    assert!(t.dirty);
    snap(&mut g, &mut app, "design-linked");
    assert!(
        app.io
            .hits
            .rect_of(&A::Resource(Resource::EditModel(model)))
            .is_some()
    );
    click(&mut app, A::Req(Action::ValidateResponse));
    assert!(app.work.tab().request.validate_response);
    app.work.t().dirty = false;
    for (action, ok) in [
        (Resource::CheckBody, "请求正文符合结构"),
        (Resource::CheckExample, "响应示例符合结构"),
    ] {
        click(&mut app, A::Resource(action));
        assert_eq!(app.work.toast.take().unwrap().0, ok);
    }
    assert!(!app.work.tab().dirty);
    assert!(app.work.tab().response.is_none());
    snap(&mut g, &mut app, "design-live");
    let pane = app.work.resp_area;
    app.io.cursor = (pane.x + 20., pane.y + 30.);
    app.wheel(0., 122.);
    snap(&mut g, &mut app, "design-scroll");
    assert!(app.io.design.offset > 0.);
    assert_eq!(app.work.tab().scroll, 0.);
    click(&mut app, A::Resource(Resource::ShowDocs(false)));
    assert!(!live(&app.work));
    snap(&mut g, &mut app, "design-response");
    click(&mut app, A::Resource(Resource::ShowDocs(true)));
    assert!(live(&app.work));
    assert!(!app.work.tab().dirty);
    app.wheel(0., -400.);
    app.act(A::Theme(crate::theme::Mode::Dark));
    g.resize_offscreen(980., 660., 1.);
    snap(&mut g, &mut app, "design-live-dark");
    assert!(app.io.hits.rect_of(&A::Schema(Tree::OpenRequest)).is_some());
    assert!(app.io.hits.rect_of(&A::Schema(Tree::Open)).is_some());
    app.act(A::Page(9));
    snap(&mut g, &mut app, "design-preview-dark");
    assert!(!live(&app.work));
    app.act(A::Theme(crate::theme::Mode::Light));
    g.resize_offscreen(1350., 822., 1.);
    snap(&mut g, &mut app, "design-preview");
    assert_eq!(app.work.resp_area.h, 0.);
    app.act(A::CodeDraft);
    assert_eq!(app.work.tab().page, 0);
    app.act(A::Page(8));
    assert!(live(&app.work));
    app.act(A::CodeDraft);
    assert!(!live(&app.work));
    assert!(app.work.tab().draft.is_some());
}

#[test]
fn manual_checks_never_expose_draft_values_or_send_requests() {
    let (_rt, mut app) = fixture();
    app.act(A::Page(8));
    let t = app.work.t();
    t.request.body_kind = "json".into();
    t.request.request_schema = r#"{"type":"integer"}"#.into();
    t.request.body = r#""PRIVATE-EXAMPLE""#.into();
    t.request.schema = r#"{"type":"array"}"#.into();
    t.request.example = r#"{"id":"PRIVATE-EXAMPLE"}"#.into();
    let before = t.request.clone();
    for (action, label) in [
        (Resource::CheckBody, "请求正文"),
        (Resource::CheckExample, "响应示例"),
    ] {
        app.act(A::Resource(action));
        let failure = app.work.toast.take().unwrap().0;
        assert!(failure.starts_with(label));
        assert!(!failure.contains("符合结构"));
        assert!(!failure.contains("PRIVATE-EXAMPLE"));
    }
    assert_eq!(app.work.tab().request, before);
    assert!(app.work.tab().response.is_none());
    assert!(app.work.tab().running.is_none());
}
