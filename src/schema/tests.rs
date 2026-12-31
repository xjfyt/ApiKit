use super::*;
use crate::tests::{fixture, snap};
use folio_render::Renderer;
use serde_json::{Value, json};

fn output(tree: &Tree) -> Value {
    serde_json::from_str(&tree.serialize().unwrap()).unwrap()
}

#[test]
fn preserves_constraints_and_required_fields_on_rename_and_remove() {
    let original = json!({
        "properties":{
            "id":{"type":"integer","minimum":1,"x-precision":2},
            "lines":{"items":{"type":"object","additionalProperties":false,"properties":{
                "quantity":{"type":"number","minimum":0},
                "title":{"$ref":"#/$defs/Title"}
            },"required":["title"]}},
            "pin":{"oneOf":[false,{"type":"string"}]}
        },
        "required":["lines","unlisted","id"],
        "$defs":{"Title":{"type":"string","pattern":"^a:"}}
    });
    let mut tree = Tree::parse(&original.to_string()).unwrap();
    assert_eq!(output(&tree), original);
    let id = tree
        .root
        .children
        .iter()
        .find(|c| c.name.as_deref() == Some("id"))
        .unwrap()
        .id;
    let field = tree.node(id).unwrap();
    assert!(field.set_type("string").is_err());
    field.name = Some("sku".into());
    let changed = output(&tree);
    assert_eq!(changed["properties"]["sku"], original["properties"]["id"]);
    assert_eq!(changed["required"], json!(["lines", "unlisted", "sku"]));
    assert_eq!(
        changed["properties"]["lines"],
        original["properties"]["lines"]
    );
    tree.node(id).unwrap().name = Some("lines".into());
    assert!(tree.serialize().is_err());
    tree.node(id).unwrap().name = Some("unlisted".into());
    assert!(tree.serialize().is_err());
    assert!(tree.root.remove(id));
    assert_eq!(output(&tree)["required"], json!(["lines", "unlisted"]));
}

#[test]
fn refuses_invalid_and_duplicate_input_without_rewriting_opaque_schemas() {
    for invalid in [
        r#"{"a":1,"\u0061":2}"#,
        "{",
        "[]",
        r#"{"type":"array","items":null}"#,
        r#"{"required":["x","x"]}"#,
        r#"{"type":["number","number"]}"#,
        r#"{"minimum":0.10000000000000000000000000001}"#,
        r#"{"maximum":1844674407370955161712}"#,
    ] {
        assert!(Tree::parse(invalid).is_err());
    }
    assert!(Tree::parse(r#"{"minimum":1.20e-3, "maximum":1000000000000000000}"#).is_ok());
    for value in [
        json!({"$ref":"#/components/schemas/Order"}),
        json!(false),
        json!({"type":["number","null"]}),
        json!({"items":[{},false]}),
    ] {
        let mut tree = Tree::build(value.clone()).unwrap();
        assert!(tree.add(0).is_err());
        assert!(tree.root.set_type("integer").is_err());
        tree.root.describe("no".into());
        assert_eq!(output(&tree), value);
    }
    let mut tree =
        Tree::build(json!({"properties":{"a":{},"b":{"$ref":"#/properties/a"}}})).unwrap();
    assert!(!tree.root.children[0].can_rename(tree.protected));
    assert!(!tree.root.children[0].can_remove(tree.protected));
    let added = tree.add(0).unwrap();
    assert!(tree.node(added).unwrap().can_rename(true));
}

#[test]
fn example_requires_replacement_confirmation_and_never_bypasses_apply() {
    let (_rt, mut app) = fixture();
    app.act(A::Page(8));
    let raw = r##"{"$ref":"#/components/schemas/Profile"}"##;
    app.work.t().request.schema = raw.into();
    app.work.t().request.example = r#"{"users":[{"name":"test"}]}"#.into();
    app.act(act(Action::Open));
    app.act(act(Action::Infer));
    app.act(A::Confirm);
    assert!(matches!(
        app.work.schema.draft.as_ref().unwrap().prompt,
        Some(Prompt::Replace(_))
    ));
    app.act(A::Dismiss);
    assert!(!app.work.schema.dirty());
    app.act(act(Action::Infer));
    app.act(act(Action::Accept));
    app.act(A::Confirm);
    assert!(app.work.schema.draft.as_ref().unwrap().preview.is_some());
    assert_eq!(app.work.tab().request.schema, raw);
    app.act(A::Dismiss);
    app.act(act(Action::Accept));
    assert_eq!(app.work.modal, None);
    assert_eq!(app.work.tab().request.schema, raw);
    app.act(act(Action::Open));
    app.act(act(Action::Infer));
    app.act(act(Action::Accept));
    app.act(act(Action::Apply));
    assert!(app.work.tab().dirty);
    assert!(!app.work.tab().request.schema.contains("test"));
    let schema: Value = serde_json::from_str(&app.work.tab().request.schema).unwrap();
    assert_eq!(
        schema["properties"]["users"]["items"]["properties"]["name"]["type"],
        "string"
    );
}

#[test]
fn request_body_tree_uses_only_the_json_draft_and_returns_to_design() {
    fn click(app: &mut crate::App, action: Action) {
        let r = app.io.hits.rect_of(&act(action)).unwrap();
        let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
        app.pointer_down(x, y);
        app.pointer_up(x, y);
    }

    let (_rt, mut app) = fixture();
    app.act(A::Page(8));
    let body = r#"{"orderId":145,"customer":{"id":3,"name":"never-copy"},"items":[{"sku":"cup","quantity":2}],"paid":false}"#;
    let original = app.work.p().clone();
    let req = &mut app.work.t().request;
    req.name = "创建订单".into();
    req.body_kind = "json".into();
    req.request_schema.clear();
    req.body = body.into();
    req.schema = "true".into();
    req.example = r#"{"code":200}"#.into();
    req.validate_response = true;
    let mut g = Renderer::offscreen(1350., 822., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "request-fields-entry");
    click(&mut app, Action::OpenRequest);
    snap(&mut g, &mut app, "request-fields-empty");
    click(&mut app, Action::Infer);
    snap(&mut g, &mut app, "request-fields");
    assert!(app.work.tab().request.request_schema.is_empty());
    app.act(A::Theme(crate::theme::Mode::Dark));
    g.resize_offscreen(980., 660., 1.);
    snap(&mut g, &mut app, "request-fields-dark");
    click(&mut app, Action::Apply);
    assert!(app.work.modal.is_none());
    let tab = app.work.tab();
    assert_eq!(tab.page, 8);
    assert!(tab.dirty);
    assert_eq!(app.work.p(), &original);
    assert!(tab.request.validate_response);
    assert_eq!(tab.request.schema, "true");
    assert_eq!(tab.request.body, body);
    assert!(!tab.request.request_schema.contains("never-copy"));
    let schema: Value = serde_json::from_str(&tab.request.request_schema).unwrap();
    assert!(schema["properties"].get("code").is_none());
    assert_eq!(
        schema["properties"]["items"]["items"]["properties"]["quantity"]["type"],
        "integer"
    );
}

#[test]
fn incompatible_body_and_stale_tab_never_supply_an_inference_source() {
    let (_rt, mut app) = fixture();
    app.act(A::Page(8));
    let tab = app.work.t();
    tab.scroll = 117.;
    tab.request.request_schema = r#"{"type":"object"}"#.into();
    tab.request.example = r#"{"unexpected":true}"#.into();
    tab.request.body = r#"{"name":"secret-value"}"#.into();
    tab.request.body_kind = "text".into();
    app.act(act(Action::OpenRequest));
    app.act(act(Action::Infer));
    assert!(app.work.banner.contains("Body"));
    assert!(!app.work.schema.dirty());
    app.work.t().request.body_kind = "json".into();
    let uid = std::mem::take(&mut app.work.t().uid);
    app.act(act(Action::Infer));
    assert!(app.work.banner.contains("切换"));
    app.work.t().uid = uid;
    app.act(act(Action::Infer));
    assert!(matches!(
        app.work.schema.draft.as_ref().unwrap().prompt,
        Some(Prompt::Replace(_))
    ));
    app.act(act(Action::Accept));
    app.work.t().request.request_schema = "false".into();
    app.act(act(Action::Apply));
    assert!(app.work.banner.contains("变更"));
    assert_eq!(app.work.tab().request.request_schema, "false");
    app.act(A::Dismiss);
    app.act(act(Action::Accept));
    assert_eq!(app.work.tab().scroll, 117.);
}

#[test]
fn model_edits_are_nested_drafts_and_preserve_the_saved_project() {
    let (_rt, mut app) = fixture();
    let before = app.work.p().clone();
    app.act(A::Resource(crate::resources::Action::NewModel));
    app.act(act(Action::Open));
    app.act(act(Action::Add(0)));
    app.act(act(Action::Apply));
    assert!(!app.work.banner.is_empty());
    app.work.change(&F::Schema(Field::Name(1)), "lines".into());
    app.act(act(Action::SetType(1, "array")));
    app.act(act(Action::Add(1)));
    app.act(act(Action::SetType(2, "object")));
    app.act(act(Action::Add(2)));
    app.work
        .change(&F::Schema(Field::Name(3)), "product".into());
    app.work
        .change(&F::Schema(Field::Description(3)), "商品名称".into());
    app.act(act(Action::Required(3)));
    app.act(act(Action::Remove(1)));
    app.act(A::Dismiss);
    app.act(act(Action::Apply));
    assert_eq!(app.work.modal, Some(Modal::Resource));
    let (_, text) = app.work.resources.model_input().unwrap();
    let value: Value = serde_json::from_str(text).unwrap();
    let item = &value["properties"]["lines"]["items"];
    assert_eq!(item["required"], json!(["product"]));
    assert_eq!(item["properties"]["product"]["description"], "商品名称");
    assert!(app.work.resources.dirty());
    assert_eq!(app.work.p(), &before);
}

#[test]
fn malformed_inputs_and_stale_sources_keep_the_existing_draft() {
    let (_rt, mut app) = fixture();
    app.act(A::Page(8));
    app.work.t().request.schema = "{".into();
    assert!(open(&mut app.work, Side::Response).is_err());
    assert!(app.work.modal.is_none());
    assert_eq!(app.work.tab().request.schema, "{");
    app.work.t().request.schema = "{  \"type\": \"object\"  }".into();
    app.act(act(Action::Open));
    app.act(act(Action::Apply));
    assert_eq!(app.work.tab().request.schema, "{  \"type\": \"object\"  }");
    app.act(act(Action::Open));
    app.act(act(Action::Add(0)));
    app.work.change(&F::Schema(Field::Name(1)), "code".into());
    app.work.t().request.schema = "false".into();
    app.act(act(Action::Apply));
    assert_eq!(app.work.modal, Some(Modal::Schema));
    assert_eq!(app.work.tab().request.schema, "false");
    assert!(app.work.schema.dirty());
}

#[test]
fn offscreen_tree_deep_fields_and_preview() {
    let (_rt, mut app) = fixture();
    app.act(A::Page(8));
    app.work.t().request.name = "查询订单详情".into();
    app.work.t().request.schema=json!({
        "type":"object",
        "description":"订单响应",
        "properties":{
            "code":{"type":"integer","description":"业务状态码"},
            "data":{"type":"object","description":"订单详情","properties":{
                "id":{"type":"string","description":"订单编号"},
                "items":{"type":"array","description":"商品清单","items":{"type":"object","properties":{
                    "price":{"type":"number","description":"含税单价"},
                    "quantity":{"type":"integer","description":"数量"},
                    "sku":{"type":"string","description":"商品编号"}
                },"required":["sku","quantity"]}},
                "paid":{"type":"boolean","description":"已完成支付"}
            },"required":["id","items"]},
            "message":{"type":"string","description":"提示信息"}
        },"required":["code","data"]
    }).to_string();
    let mut g = Renderer::offscreen(1350., 822., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "schema-entry");
    assert!(app.io.hits.rect_of(&act(Action::Open)).is_some());
    app.act(act(Action::Open));
    snap(&mut g, &mut app, "schema-fields");
    assert!(app.io.hits.rect_of(&act(Action::Toggle(0))).is_some());
    app.act(act(Action::Toggle(0)));
    snap(&mut g, &mut app, "schema-collapse");
    assert!(app.io.hits.rect_of(&act(Action::Required(1))).is_none());
    app.act(act(Action::Toggle(0)));
    app.act(A::Theme(crate::theme::Mode::Dark));
    g.resize_offscreen(980., 660., 1.);
    app.act(act(Action::Add(0)));
    snap(&mut g, &mut app, "schema-fields-dark");
    assert_eq!(
        app.io.focus.as_ref().unwrap().field,
        F::Schema(Field::Name(11))
    );
    app.work
        .change(&F::Schema(Field::Name(11)), "traceId".into());
    app.act(act(Action::Preview(true)));
    snap(&mut g, &mut app, "schema-json-dark");
    assert!(app.io.hits.rect_of(&act(Action::Apply)).is_some());
    assert!(app.io.hits.rect_of(&act(Action::Add(0))).is_none());
    assert!(app.io.hits.rect_of(&act(Action::Copy)).is_some());
    let gutter = app.io.hits.rect_of(&act(Action::Fold)).unwrap();
    let (x, y) = (gutter.right() - 13., gutter.y + 10.);
    app.io.cursor = (x, y);
    app.pointer_down(x, y);
    app.pointer_up(x, y);
    snap(&mut g, &mut app, "schema-folded-dark");
    assert!(
        app.work
            .schema
            .draft
            .as_ref()
            .unwrap()
            .preview
            .as_ref()
            .unwrap()
            .caret_byte()
            > 0
    );
}
