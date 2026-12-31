use super::*;
use crate::tests::{fixture, snap};
use folio_render::Renderer;
use serde_json::json;

#[test]
fn nested_models_are_current_local_and_bounded() {
    let mut project = Project::default();
    let root = json!({"$ref":"#/components/schemas/Item~1Order~0"}).to_string();
    let missing = Table::schema(&root, &project);
    assert_eq!(missing.model, "Item/Order~");
    assert!(missing.notice.contains("不存在"));
    project.models.insert(
        "Item/Order~".into(),
        json!({
            "type":"object", "properties":{
                "items":{"type":"array","items":{"$ref":"#/components/schemas/Item"}},
                "parent":{"$ref":"#/components/schemas/Item~1Order~0"}
            }
        }),
    );
    project.models.insert(
        "Item".into(),
        json!({"type":"object","required":["sku"],"properties":{
            "sku":{"type":"string","description":"商品编码"}
        }}),
    );
    let table = Table::schema(&root, &project);
    assert!(table.notice.contains("循环"));
    let sku = table.rows.iter().find(|f| f.name == "sku").unwrap();
    assert!(sku.required);
    assert_eq!(sku.kind, "string");
    assert_eq!(sku.depth, 2);
    assert_eq!(sku.description, "商品编码");
    let merged = Table::schema(&json!({"allOf":[{"$ref":"#/components/schemas/Item"}],"additionalProperties":{"type":"boolean"}}).to_string(), &project);
    assert!(merged.rows.iter().any(|f| f.kind == "Item"));
    assert!(merged.rows.iter().any(|f| f.name == "sku" && f.required));
    assert!(
        merged
            .rows
            .iter()
            .any(|f| f.name == "*" && f.kind == "boolean")
    );
    project.models.get_mut("Item").unwrap()["properties"]["sku"]["type"] = json!("integer");
    assert!(
        Table::schema(&root, &project)
            .rows
            .iter()
            .any(|f| f.name == "sku" && f.kind == "integer")
    );
    let remote = Table::schema(r#"{"$ref":"https://example.test/model"}"#, &project);
    assert!(remote.notice.contains("本项目"));
    assert!(remote.rows.is_empty());
    let big: serde_json::Map<String, Value> = (0..900)
        .map(|i| (format!("key{i}"), json!({"type":"string"})))
        .collect();
    let table = Table::schema(&json!({"properties":big}).to_string(), &project);
    assert!(table.rows.len() <= 256 && !table.notice.is_empty());
}

#[test]
fn preview_does_not_cache_live_values_or_secrets() {
    let mut project = Project::default();
    project.models.insert("Result".into(),json!({
        "properties":{"pin":{"type":"string","writeOnly":true}, "id":{"type":"integer","default":"hidden-default"}}
    }));
    let req = Request {
        url: "https://demo:hidden-auth@example.test/api/{{id}}?lang=hidden-query#hidden-anchor"
            .into(),
        body: r#"{"param":"hidden-body"}"#.into(),
        auth_value: "hidden-auth".into(),
        schema: json!({"$ref":"#/components/schemas/Result"}).to_string(),
        headers: vec![
            Row::new("Authorization", "hidden-auth"),
            Row::new("X-Trace", "hidden-header"),
        ],
        example: r#"{"id":123,"pin":"hidden-code","items":[{"token":"hidden-token"}]}"#.into(),
        ..Request::new()
    };
    let draft = Preview::new(&req, &[Row::new("lang", "hidden-query")], &project, 450.);
    assert_eq!(draft.params.rows.len(), 4);
    assert_eq!(draft.params.rows[0].kind, "Path");
    assert_eq!(draft.params.rows[1].name, "lang");
    assert!(draft.sample.join("").contains("123"));
    assert!(!format!("{draft:?}").contains("hidden-"));
    assert!(!format!("{draft:?}").contains(store::PRIVATE));
    let mut req = req;
    req.example = r#"{"partial": "hidden-example"#.into();
    assert!(!format!("{:?}", Preview::new(&req, &[], &project, 350.)).contains("hidden-example"));
    req.example = r#"{"pin":"hidden-example"}"#.into();
    req.schema = "{".into();
    assert!(!format!("{:?}", Preview::new(&req, &[], &project, 350.)).contains("hidden-example"));
}

#[test]
fn long_drafts_do_not_leave_partial_literals_in_the_layout() {
    let req = Request {
        url: format!("https://hidden:{}", "x".repeat(65536)),
        description: format!("hidden{}", "文".repeat(1600)),
        example: format!("hidden{}", "x".repeat(16384)),
        request_schema: "x".repeat(256 * 1024 + 1),
        schema: "x".repeat(256 * 1024 + 1),
        ..Request::new()
    };
    let doc = Preview::new(&req, &[], &Project::default(), 380.);
    assert!(!format!("{doc:?}").contains("hidden"));
    assert!(doc.sample[0].contains("16 KiB"));
    assert!(doc.request.notice.contains("256 KiB"));
    assert!(doc.response.notice.contains("256 KiB"));
    assert!(doc.height() < 400.);
}

#[test]
fn document_pane_reflows_scrolls_and_goes_back_to_design() {
    let (_rt, mut app) = fixture();
    app.work.projects[0].models.insert("Order".into(),json!({
        "type":"object","required":["id","items"],"properties":{
            "id":{"type":"string","description":"订单编号"},
            "items":{"type":"array","description":"商品明细","items":{"$ref":"#/components/schemas/LineItem"}},
            "total":{"type":"number","description":"实付金额"}
        }
    }));
    app.work.projects[0].models.insert(
        "LineItem".into(),
        json!({
            "type":"object","required":["sku"],"properties":{
                "sku":{"type":"string","description":"商品编码"},
                "qty":{"type":"integer","description":"购买数量"}
            }
        }),
    );
    app.work.change(
        &F::Url,
        "{{baseUrl}}/shops/{{shopId}}/orders?lang=zh".into(),
    );
    let req = &mut app.work.t().request;
    req.method = "POST".into();
    req.name = "提交订单".into();
    req.description = "根据商品编码和数量创建订单，返回订单明细与结算金额。".into();
    req.request_schema=json!({"type":"object","required":["items"],"properties":{
        "items":{"type":"array","description":"选购商品","items":{"$ref":"#/components/schemas/LineItem"}},
        "note":{"type":"string","description":"买家留言"}
    }}).to_string();
    req.schema = json!({"$ref":"#/components/schemas/Order"}).to_string();
    req.validate_response = true;
    req.example = json!({"id":"OD-304","items":[{"sku":"A17","qty":2}],"total":50.5}).to_string();
    app.act(A::Page(9));
    let mut g = Renderer::offscreen(1350., 820., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "contract-doc");
    assert!(
        app.io
            .hits
            .rect_of(&A::Resource(crate::resources::Action::EditModel(
                "Order".into()
            )))
            .is_some()
    );
    let back = app.io.hits.rect_of(&A::Page(8)).unwrap();
    assert!(back.y >= app.work.req_area.y);
    let (x, y) = (back.x + back.w / 2., back.y + back.h / 2.);
    app.pointer_down(x, y);
    let _ = app.pointer_up(x, y);
    assert_eq!(app.work.tab().page, 8);
    app.act(A::Page(9));
    app.act(A::Theme(crate::theme::Mode::Dark));
    g.resize_offscreen(980., 660., 1.);
    snap(&mut g, &mut app, "contract-doc-dark");
    app.work.t().scroll = 99_999.;
    snap(&mut g, &mut app, "contract-doc-dark-end");
    assert!((1.0..99_999.).contains(&app.work.tab().scroll));
    assert!(app.io.hits.rect_of(&A::Page(8)).unwrap().y < app.work.req_area.y);
}
