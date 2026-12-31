use super::*;
use crate::{
    request::{Column, Table},
    tests::{fixture, snap},
    theme,
};
use apikit_core::Row;
use folio_render::Renderer;
use serde_json::json;
use winit::keyboard::ModifiersState;

fn body(app: &mut App, text: &str) {
    app.act(A::Page(1));
    let r = &mut app.work.t().request;
    r.method = "POST".into();
    r.body_kind = "json".into();
    r.body = text.to_owned();
    app.io.focus = Some(Focus {
        field: F::Req(Field::Body),
        editor: Editor::json(text.to_owned(), false, false),
        multi: true,
        secret: false,
        caret: (0., 0.),
    });
}

fn input(app: &mut App, text: &str) {
    app.key(Key::Character(text.into()), Some(text), false);
}

fn menu(app: &App) -> &Menu {
    app.io.completion.0.as_ref().expect("expected completions")
}

fn labels(app: &App) -> Vec<&str> {
    menu(app)
        .choices
        .items
        .iter()
        .map(|i| i.label.as_str())
        .collect()
}

#[test]
fn fields_follow_nested_model_types_but_never_copy_example_values_or_response_fields() {
    let (_rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    p.models.insert("订单".into(), json!({"properties":{"items":{"type":"array","items":{"properties":{
        "数量":{"type":"integer","default":5678}, "编号":{"type":"string","enum":["synthetic-value"]},
        "password":{"type":"string"}, "internal":{"writeOnly":true}, "redacted":{"format":"password"}
    }}}}}));
    p.models.insert(
        "其他模块".into(),
        json!({"properties":{"items":{"items":{"properties":{"other":{}}}}}}),
    );
    p.model_modules.insert("其他模块".into(), "outside".into());
    body(&mut app, r#"{"items":[{"编号":"T1","#);
    app.work.t().request.schema =
        r#"{"properties":{"items":{"items":{"properties":{"responseOnly":{}}}}}}"#.into();
    input(&mut app, "\"");
    assert_eq!(labels(&app), ["数量"]);
    let item = &menu(&app).choices.items[0];
    assert_eq!(item.insert, "\"数量\": 0");
    input(&mut app, "数");
    app.key(Key::Named(NamedKey::Tab), None, false);
    assert_eq!(
        app.work.tab().request.body,
        r#"{"items":[{"编号":"T1","数量": 0"#
    );
    let ed = &mut app.io.focus.as_mut().unwrap().editor;
    assert_eq!(ed.selected(), "0");
    ed.undo();
    assert!(ed.text().ends_with("\"数\""));
    ed.redo();
    assert_eq!(ed.selected(), "0");
    input(&mut app, "42");
    assert!(app.work.tab().request.body.ends_with("\"数量\": 42"));
}

#[test]
fn linked_request_hints_resolve_nested_aliases_and_ignore_unrelated_or_private_fields() {
    let (_rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    p.models.insert(
        "A~/B".into(),
        json!({"properties":{
            "server":{"readOnly":true},
            "entry":{"$ref":"#/components/schemas/Entry"},
            "pin":{"$ref":"#/components/schemas/Pin"},
            "protected":{"writeOnly":true,"properties":{"inside":{}}},
            "rows":{"items":{"$ref":"#/components/schemas/A~0~1B"}}
        }}),
    );
    p.model_modules.insert("A~/B".into(), "outside".into());
    p.models.insert("Pin".into(), json!({"format":"password"}));
    p.models.insert(
        "Entry".into(),
        json!({"type":["null","integer"],"default":123456}),
    );
    p.models.insert(
        "Alias".into(),
        json!({"$ref":"#/components/schemas/A~0~1B"}),
    );
    let mut saved = apikit_core::Request::new();
    saved.body_kind = "json".into();
    saved.body = r#"{"fromSaved":1,"server":2}"#.into();
    p.requests.push(saved);
    app.work.t().request.request_schema = r##"{"$ref":"#/components/schemas/Alias"}"##.into();
    app.work.t().request.schema = r#"{"properties":{"fromResponse":{}}}"#.into();
    for text in [r#"{""#, r#"{"rows":[{""#] {
        body(&mut app, text);
        typed(&mut app.io, &app.work);
        assert_eq!(labels(&app), ["entry", "rows"]);
        let choices = &menu(&app).choices;
        assert_eq!(choices.heading, "请求字段");
        assert_eq!(choices.items[0].insert, "\"entry\": 0");
        assert_eq!(choices.items[1].insert, "\"rows\": []");
    }
    body(&mut app, r#"{"protected":{""#);
    typed(&mut app.io, &app.work);
    assert!(app.io.completion.0.is_none());
    body(&mut app, r#"{"rows":[{"entry":"#);
    typed(&mut app.io, &app.work);
    assert_eq!(labels(&app)[0], "0");
}

#[test]
fn private_fields_are_not_reintroduced_by_saved_bodies_or_other_module_hints() {
    let (_rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    p.models.insert(
        "A".into(),
        json!({"properties":{"note":{},"meta":{"properties":{"code":{}}}}}),
    );
    p.models.insert(
        "B".into(),
        json!({"properties":{"note":{"readOnly":true},"meta":{"writeOnly":true}}}),
    );
    let mut saved = apikit_core::Request::new();
    saved.body_kind = "json".into();
    saved.body = r#"{"note":"private","meta":{"code":1,"label":"sample"}}"#.into();
    p.requests.push(saved);
    for text in [r#"{"no"#, r#"{"meta":{""#] {
        body(&mut app, text);
        typed(&mut app.io, &app.work);
        assert!(app.io.completion.0.is_none());
    }
}

#[test]
fn inline_request_contracts_hide_extra_keys_and_broken_links_never_offer_module_hints() {
    let (_rt, mut app) = fixture();
    app.work.t().request.request_schema =
        r#"{"properties":{"local":{"type":"boolean"}},"additionalProperties":false}"#.into();
    body(&mut app, r#"{""#);
    typed(&mut app.io, &app.work);
    assert_eq!(labels(&app), ["local"]);
    body(&mut app, r#"{"local":true}"#);
    manual(&mut app);
    assert!(app.io.completion.0.is_none());
    app.work.projects[0]
        .models
        .insert("Loop".into(), json!({"$ref":"#/components/schemas/Loop"}));
    body(&mut app, r#"{""#);
    for invalid in [
        "{",
        r##"{"$ref":"#/components/schemas/Missing"}"##,
        r##"{"$ref":"#/components/schemas/Loop"}"##,
        r#"{"$ref":"https://example.test/model.json"}"#,
    ] {
        app.work.t().request.request_schema = invalid.into();
        typed(&mut app.io, &app.work);
        assert!(app.io.completion.0.is_none());
    }
    app.work.t().request.request_schema = " ".into();
    typed(&mut app.io, &app.work);
    assert!(labels(&app).contains(&"sku"));
}

#[test]
fn variable_scope_omits_values_and_inactive_bindings_and_preserves_url_suffix() {
    let (_rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    let mut private = Row::new("apiUser", "synthetic-private");
    private.secret = true;
    let mut disabled = Row::new("off", "unused");
    disabled.enabled = false;
    p.environments[0].vars = vec![
        private,
        Row::new("apiUser", "public-duplicate"),
        Row::new("apiToken", "sensitive"),
        Row::new("apiHidden", apikit_core::store::PRIVATE),
        Row::new("apiRoot", "synthetic-base"),
        disabled,
        Row::new("sku", "base"),
        Row::new("__APIKIT_PRIVATE__", "reserved"),
    ];
    app.work.t().request.pre = vec![Row::new("sku", "override"), Row::new("后置", "never-read")];
    app.io.focus = Some(Focus {
        field: F::Url,
        editor: Editor::new("https://example.test/{{ap}}/items".into()),
        multi: false,
        secret: false,
        caret: (0., 0.),
    });
    for _ in 0..8 {
        app.key(Key::Named(NamedKey::ArrowLeft), None, false);
    }
    typed(&mut app.io, &app.work);
    assert_eq!(labels(&app), ["apiRoot"]);
    assert!(!format!("{:?}", menu(&app).choices.items).contains("synthetic-private"));
    app.key(Key::Named(NamedKey::Enter), None, false);
    assert_eq!(
        app.io.focus.as_ref().unwrap().editor.text(),
        "https://example.test/{{apiRoot}}/items"
    );
    assert!(app.work.tab().running.is_none());
    let f = app.io.focus.as_mut().unwrap();
    f.editor = Editor::new("{{".into());
    f.field = F::Req(Field::Cell(Table::Pre, 1, Column::Value));
    typed(&mut app.io, &app.work);
    assert_eq!(labels(&app), ["sku", "apiRoot"]);
    assert_eq!(menu(&app).choices.items[0].source, "前置赋值");
    app.io.focus.as_mut().unwrap().secret = true;
    typed(&mut app.io, &app.work);
    assert!(app.io.completion.0.is_none());
}

#[test]
fn value_templates_close_without_losing_focus_and_skip_ime_and_stale_drafts() {
    let (_rt, mut app) = fixture();
    body(&mut app, r#"{"available""#);
    input(&mut app, ":");
    assert_eq!(labels(&app)[0], "true");
    app.key(Key::Named(NamedKey::Escape), None, false);
    assert!(app.io.focus.is_some() && app.io.completion.0.is_none());
    input(&mut app, "f");
    assert_eq!(labels(&app), ["false"]);
    app.io.focus.as_mut().unwrap().editor.preedit = "文".into();
    app.key(Key::Named(NamedKey::Enter), None, false);
    assert!(app.work.tab().request.body.ends_with(":f"));
    typed(&mut app.io, &app.work);
    assert!(app.io.completion.0.is_none());
    app.io.focus.as_mut().unwrap().editor.preedit.clear();
    app.modifiers = ModifiersState::CONTROL;
    app.key(Key::Named(NamedKey::Space), Some(" "), false);
    app.modifiers = ModifiersState::empty();
    assert_eq!(labels(&app), ["false"]);
    app.work.t().uid = "another".into();
    app.act(A::Completion(Action::Pick(0)));
    assert!(app.work.tab().request.body.ends_with(":f"));
    input(&mut app, "a");
    app.key(Key::Named(NamedKey::Tab), None, false);
    assert!(app.work.tab().request.body.ends_with(":false"));
}

#[test]
fn toolbar_pointer_and_keyboard_use_the_same_menu_on_desktop_and_compact_dark() {
    let (_rt, mut app) = fixture();
    body(&mut app, "{\n  \"sku\": \"A01\"\n}");
    app.io.focus = None;
    let mut g = Renderer::offscreen(1350., 810., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "completion-toolbar");
    let action = A::Completion(Action::Open);
    assert!(app.io.hits.rect_of(&action).is_some());
    app.act(action);
    app.key(Key::Named(NamedKey::ArrowDown), None, false);
    snap(&mut g, &mut app, "completion-fields");
    assert_eq!(menu(&app).selected, 1);
    assert!(!labels(&app).contains(&"sku"));
    let i = labels(&app).iter().position(|s| *s == "name").unwrap();
    let hit = app
        .io
        .hits
        .rect_of(&A::Completion(Action::Pick(i)))
        .unwrap();
    app.pointer_down(hit.x + 10., hit.y + 12.);
    app.pointer_up(hit.x + 10., hit.y + 12.);
    assert_eq!(
        app.work.tab().request.body,
        "{\n  \"sku\": \"A01\",\n  \"name\": \"\"\n}"
    );
    app.work.projects[0].environments[0].vars = [
        "baseUrl",
        "currency",
        "productName",
        "category",
        "quantity",
        "priceCents",
        "shopId",
        "locale",
    ]
    .map(|s| Row::new(s, "unused"))
    .into();
    app.work.t().request.pre = vec![Row::new("displayName", "unused")];
    app.work.theme = theme::Mode::Dark;
    g.resize_offscreen(980., 660., 1.);
    input(&mut app, "{");
    input(&mut app, "{");
    snap(&mut g, &mut app, "completion-vars-dark");
    let b = menu(&app).bounds;
    assert!(b.right() <= 980. && b.bottom() <= 660.);
    app.io.cursor = (b.x + 27., b.y + 42.);
    app.wheel(0., 36.);
    assert_eq!(menu(&app).first, 1);
    app.key(Key::Named(NamedKey::ArrowUp), None, false);
    app.key(Key::Named(NamedKey::Enter), None, false);
    let data: serde_json::Value = serde_json::from_str(&app.work.tab().request.body).unwrap();
    assert_eq!(data["name"], "{{displayName}}");
}

#[test]
fn saved_keys_are_scoped_and_never_replay_values_or_shadow_a_model_type() {
    let (_rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    p.models.insert(
        "订单".into(),
        json!({"properties":{"rows":{"items":{"properties":{"amount":{"type":"number"}}}}}}),
    );
    for (module, text) in [
        (
            "",
            r#"{"rows":[{"sku":"SYNTHETIC","amount":"do not copy","tag":{{t}},"pass":"masked","sk-key":"opaque","hidden":"{{__APIKIT_PRIVATE__}}"},{"quantity":99}],"other":{"extra":0}}"#,
        ),
        ("elsewhere", r#"{"rows":[{"otherModule":"ignored"}]}"#),
        ("", r#"{"rows":[{"partial":"unfinished"#),
    ] {
        let mut saved = apikit_core::Request::new();
        saved.body_kind = "json".into();
        saved.body = text.into();
        saved.module_id = module.into();
        p.requests.push(saved);
    }
    body(&mut app, r#"{"rows":[{"sku":"A01","#);
    input(&mut app, "\"");
    assert_eq!(labels(&app), ["amount", "tag", "quantity"]);
    let items = &menu(&app).choices.items;
    assert_eq!(items[0].insert, "\"amount\": 0");
    assert_eq!(items[2].insert, "\"quantity\": \"\"");
    assert_eq!(items[2].source, "同模块接口");
}

#[test]
fn toolbar_append_keeps_tabs_and_existing_line_endings_and_can_be_undone() {
    let (_rt, mut app) = fixture();
    let original = "{\r\n\t\"sku\": \"A01\"\r\n}\r\n";
    body(&mut app, original);
    manual(&mut app);
    let i = labels(&app).iter().position(|name| *name == "id").unwrap();
    apply(&mut app, Action::Pick(i));
    let ed = &mut app.io.focus.as_mut().unwrap().editor;
    assert_eq!(
        ed.text(),
        "{\r\n\t\"sku\": \"A01\",\r\n\t\"id\": 0\r\n}\r\n"
    );
    ed.undo();
    assert_eq!(ed.text(), original);
}
