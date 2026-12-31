use super::*;
use crate::tests::{fixture, snap};
use apikit_core::{Module, ProjectDoc};
use folio_render::Renderer;
use serde_json::json;

fn save(w: &mut Work) -> Result<(), String> {
    w.projects[w.project].revision += 1;
    Ok(())
}

fn conflict(w: &mut Work) -> Result<(), String> {
    w.projects[w.project].revision += 1;
    Err("冲突".into())
}

#[test]
fn drafts_require_an_explicit_discard_and_save_does_not_confirm_delete() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    apply(w, Action::NewDoc).unwrap();
    assert!(!w.resources.dirty());
    change(w, &Field::Body, "# 草稿".into());
    assert!(w.resources.dirty());
    apply(w, Action::Preview(true)).unwrap();
    dismiss(w).unwrap();
    assert_eq!(w.modal, Some(Modal::Resource));
    confirm(w).unwrap();
    assert!(w.resources.dirty());
    dismiss(w).unwrap();
    assert!(w.resources.draft.as_ref().unwrap().prompt.is_none());
    assert!(apply(w, Action::Discard).is_err());
    dismiss(w).unwrap();
    apply(w, Action::Discard).unwrap();
    assert!(w.modal.is_none());
    assert!(!w.resources.dirty());
    assert!(!w.p().documents.iter().any(|d| d.body == "# 草稿"));
}

#[test]
fn module_and_document_saves_roll_back_without_losing_the_draft() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    apply(w, Action::NewModule).unwrap();
    change(w, &Field::Name, " 默认模块 ".into());
    assert!(edit::commit(w, false, save).is_err());
    change(w, &Field::Name, "  订单服务 ".into());
    let before = w.p().clone();
    assert!(edit::commit(w, false, conflict).is_err());
    assert_eq!(w.p(), &before);
    edit::commit(w, false, save).unwrap();
    let module = w.library.module_id.clone();
    assert!(!module.is_empty());
    assert_eq!(w.p().modules.last().unwrap().name, "订单服务");
    apply(w, Action::NewDoc).unwrap();
    change(w, &Field::Name, "下单流程".into());
    change(w, &Field::Body, "第一版".into());
    edit::commit(w, false, save).unwrap();
    let doc = w.p().documents.last().unwrap().clone();
    assert_eq!(doc.module_id, module);
    apply(w, Action::EditDoc(doc.id.clone())).unwrap();
    change(w, &Field::Body, "第二版".into());
    let before = w.p().clone();
    for remove in [false, true] {
        assert!(edit::commit(w, remove, conflict).is_err());
        assert_eq!(w.p(), &before);
        assert!(w.resources.dirty());
    }
    apply(w, Action::Move(String::new())).unwrap();
    edit::commit(w, false, save).unwrap();
    let updated = w.p().documents.last().unwrap();
    assert_eq!(updated.body, "第二版");
    assert_eq!(updated.id, doc.id);
    assert!(updated.module_id.is_empty());
    apply(w, Action::EditDoc(doc.id)).unwrap();
    apply(w, Action::AskRemove).unwrap();
    confirm(w).unwrap();
    assert!(w.modal.is_some());
    dismiss(w).unwrap();
    edit::commit(w, true, save).unwrap();
    assert!(!w.p().documents.iter().any(|d| d.name == "下单流程"));
}

#[test]
fn module_deletion_requires_empty_contents_including_live_tabs() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    w.projects[0].modules = vec![Module {
        id: "m".into(),
        name: "子模块".into(),
        folders: vec!["目录".into()],
        ..Default::default()
    }];
    apply(w, Action::EditModule("m".into())).unwrap();
    assert!(edit::commit(w, true, save).is_err());
    w.projects[0].modules[0].folders.clear();
    w.t().request.module_id = "m".into();
    assert!(edit::commit(w, true, save).is_err());
    w.t().request.module_id.clear();
    edit::commit(w, true, save).unwrap();
    assert!(w.p().modules.is_empty());
    assert!(w.library.module_id.is_empty());
}

#[test]
fn schema_validation_and_ref_guards_cover_escaped_keys_and_nested_drafts() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    for invalid in [
        "[]",
        "null",
        "{",
        r#"{"properties":[]}"#,
        r#"{"required":["id",1]}"#,
    ] {
        assert!(edit::schema(invalid).is_err());
    }
    w.projects[0]
        .models
        .insert("A/B".into(), json!({"type":"object"}));
    w.projects[0].models.insert(
        "Child".into(),
        json!({"allOf":[{"$ref":"#/components/schemas/A~1B"}]}),
    );
    apply(w, Action::EditModel("A/B".into())).unwrap();
    change(w, &Field::Name, "Child".into());
    assert!(edit::commit(w, false, save).is_err());
    change(w, &Field::Name, "Parent".into());
    assert!(edit::commit(w, false, save).unwrap_err().contains("$ref"));
    w.projects[0].models.remove("Child");
    w.t().request.schema = r##"{"$ref":"#/components/schemas/A~1B/properties/title"}"##.into();
    assert!(edit::commit(w, true, save).unwrap_err().contains("$ref"));
    w.t().request.schema = r##"{"$ref":"#/components/schemas/A~1B2"}"##.into();
    let before = w.p().clone();
    assert!(edit::commit(w, false, conflict).is_err());
    assert_eq!(w.p(), &before);
    edit::commit(w, false, save).unwrap();
    assert!(!w.p().models.contains_key("A/B"));
    assert!(w.p().models.contains_key("Parent"));
}

#[test]
fn request_schema_guards_saved_requests_and_open_tabs_when_deleting_or_renaming() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    w.projects[0].models.insert("A~/B".into(), json!({}));
    apply(w, Action::EditModel("A~/B".into())).unwrap();
    change(w, &Field::Name, "New".into());
    let link = r##"{"properties":{"list":{"items":{"\u0024ref":"#/components/schemas/A~0~1B"}}}}"##;
    w.projects[0].requests[0].request_schema = link.into();
    for remove in [false, true] {
        assert!(edit::commit(w, remove, save).unwrap_err().contains("$ref"));
    }
    w.projects[0].requests[0].request_schema.clear();
    w.t().request.request_schema = link.into();
    for remove in [false, true] {
        assert!(edit::commit(w, remove, save).unwrap_err().contains("$ref"));
    }
    w.t().request.request_schema = link.replace("~1B", "~1B2");
    edit::commit(w, false, save).unwrap();
    assert!(w.p().models.contains_key("New"));
}

#[test]
fn minimum_size_reader_filters_quick_and_foreign_entries_and_keeps_modals_interactive() {
    let (_rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    p.modules = vec![Module {
        id: "m".into(),
        name: "客户服务".into(),
        ..Default::default()
    }];
    p.documents = vec![ProjectDoc {
        id:"welcome".into(),name:"接入指南".into(),
        body:"## 开始使用\n\n通过示例商店查看接口定义和响应。\n\n| 参数 | 类型 | 说明 |\n| --- | --- | --- |\n| lang | string | 地区 |\n| limit | integer | 每页商品数 |\n\n### 响应示例\n\n```json\n{\"name\": \"青梨\", \"price\": 12}\n```".into(),
        ..Default::default()
    }];
    p.models.insert("库存".into(), json!({"type":"object"}));
    p.requests[0].quick = true;
    p.requests[1].module_id = "m".into();
    let hidden = [p.requests[0].id.clone(), p.requests[1].id.clone()];
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.act(A::Nav(4));
    snap(&mut g, &mut app, "project-documents");
    for id in hidden {
        assert!(
            app.io
                .hits
                .rect_of(&act(Action::Show(Page::Endpoint(id))))
                .is_none()
        );
    }
    let link = act(Action::Show(Page::Model("库存".into())));
    app.act(link.clone());
    snap(&mut g, &mut app, "model-documents");
    assert!(app.io.hits.rect_of(&link).is_some());
    assert!(app.work.tree_y > 0.);
    app.act(act(Action::Show(Page::Doc("welcome".into()))));
    snap(&mut g, &mut app, "document-return");
    let edit = act(Action::EditDoc("welcome".into()));
    assert!(app.io.hits.rect_of(&edit).is_some());
    app.act(edit);
    snap(&mut g, &mut app, "document-sheet");
    assert!(app.io.fields.contains(&F::Resource(Field::Body)));
    assert!(app.io.hits.rect_of(&A::Confirm).is_some());
    app.act(act(Action::Preview(true)));
    snap(&mut g, &mut app, "document-preview");
    assert!(!app.io.fields.contains(&F::Resource(Field::Body)));
    app.act(A::Dismiss);
    assert!(app.work.modal.is_none());
    app.act(act(Action::NewModel));
    app.work.change(&F::Resource(Field::Name), "Product".into());
    app.work.change(&F::Resource(Field::Body),r#"{"type":"object","properties":{"name":{"type":"string","description":"商品名称"},"price":{"type":"number"}},"required":["name"]}"#.into());
    app.act(act(Action::Preview(true)));
    app.act(A::Theme(crate::theme::Mode::Dark));
    snap(&mut g, &mut app, "schema-preview-dark");
    assert!(app.io.hits.rect_of(&A::Confirm).is_some());
    app.act(A::Dismiss);
    snap(&mut g, &mut app, "resource-discard");
    assert!(app.io.hits.rect_of(&act(Action::Discard)).is_some());
    assert!(app.io.fields.is_empty());
}

#[test]
fn design_links_models_by_escaped_key_and_the_project_reader_shows_their_fields() {
    let (_rt, mut app) = fixture();
    let name = "产品~/3".to_owned();
    app.work.projects[0].models.insert(
        name.clone(),
        json!({"properties":{"sku":{"type":"string"}}}),
    );
    app.act(A::Page(8));
    app.work.t().scroll = 300.;
    let mut g = Renderer::offscreen(1170., 770., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "design-schema");
    let menu = act(Action::SchemaMenu);
    let anchor = app.io.hits.rect_of(&menu).unwrap();
    app.dispatch(menu, anchor);
    let attach = act(Action::Attach(name.clone()));
    assert!(
        app.work
            .popup
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(_, a)| a == &attach)
    );
    app.act(attach);
    let t = app.work.tab();
    assert!(t.dirty);
    assert_eq!(
        t.request.schema,
        r##"{"$ref":"#/components/schemas/产品~0~13"}"##
    );
    let docs = reader::request(&t.request, app.work.p());
    assert!(docs.contains("sku | string"));
    app.work
        .change(&F::Req(crate::request::Field::Schema), String::new());
    assert!(app.work.tab().request.schema.is_empty());
}
