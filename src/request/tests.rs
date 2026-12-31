use super::*;

#[test]
fn editing_query_preserves_fragment_repeated_names_and_raw_escapes() {
    let mut req = Request::new();
    req.url = "https://example.test/a?q=a+b&q=keep%2f&flag#frag".into();
    let mut query = http::query_rows(&req.url);
    change(
        &Field::Cell(Table::Query, 0, Column::Value),
        "新 值".into(),
        &mut req,
        &mut query,
    );
    assert_eq!(
        req.url,
        "https://example.test/a?q=%E6%96%B0%20%E5%80%BC&q=keep%2f&flag#frag"
    );
    apply(Action::Toggle(Table::Query, 0), &mut req, &mut query).unwrap();
    assert_eq!(req.url, "https://example.test/a?q=keep%2f&flag#frag");
    assert_eq!(query[0].value, "新 值");
    change(
        &Field::Cell(Table::Query, 3, Column::Key),
        "new".into(),
        &mut req,
        &mut query,
    );
    assert!(req.url.ends_with("&new=#frag"));
    apply(Action::ToggleAll(Table::Query), &mut req, &mut query).unwrap();
    assert!(query.iter().all(|row| row.enabled));
}

#[test]
fn bulk_editor_keeps_secrets_and_attachment_paths_out_of_text() {
    let mut req = Request::new();
    let mut query = vec![];
    req.form = vec![
        Row::new("file", "/example/document.pdf"),
        Row::new("file", "test"),
        Row::new("API-Key", "private"),
        Row::new("name", "foo\nbar"),
        Row::new("a=b:c", "日本語"),
        Row::new("", ""),
        Row::new("# test", " trailing "),
    ];
    req.form[0].file = true;
    req.form[1].description = "备注".into();
    req.form[3].enabled = false;
    let old = req.clone();
    let text = bulk(Table::Form, &req, &query);
    assert!(!text.contains("document.pdf") && !text.contains("private"));
    apply_bulk(Table::Form, &text, &mut req, &mut query).unwrap();
    assert_eq!(req, old);
    let changed = text.replace("file: [保留原值 #1]", "file: /new.txt");
    assert!(apply_bulk(Table::Form, &changed, &mut req, &mut query).is_err());
    assert_eq!(req, old);
    assert!(apply_bulk(Table::Form, &format!("{text}\nwrong"), &mut req, &mut query).is_err());
    assert_eq!(req, old);
}

#[test]
fn multi_input_preserves_header_colons_and_repeated_entries() {
    let mut req = Request::new();
    let mut query = vec![];
    let text = "X-A: https://example.test:8000/a?query=1\n# X-A: old\nX-B=value\nX-C\tv";
    apply_bulk(Table::Headers, text, &mut req, &mut query).unwrap();
    assert_eq!(req.headers.len(), 4);
    assert_eq!(req.headers[0].value, "https://example.test:8000/a?query=1");
    assert!(!req.headers[1].enabled);
    assert_eq!(req.headers[2].value, "value");
    assert_eq!(req.headers[3].key, "X-C");
    apply(Action::Move(Table::Headers, 1, true), &mut req, &mut query).unwrap();
    assert_eq!(req.headers[0].value, "old");
    apply(Action::Remove(Table::Headers, 0), &mut req, &mut query).unwrap();
    assert_eq!(req.headers[0].key, "X-A");
    assert!(req.headers[0].enabled);
}

#[test]
fn edit_assertion_and_extraction() {
    let mut req = Request::new();
    let mut query = vec![];
    apply(Action::AddRule(false), &mut req, &mut query).unwrap();
    apply(Action::Source(0, "json"), &mut req, &mut query).unwrap();
    apply(Action::Compare(0, "gt"), &mut req, &mut query).unwrap();
    change(&Field::Path(0), "$.id".into(), &mut req, &mut query);
    change(&Field::Expected(0), "0".into(), &mut req, &mut query);
    apply(Action::AddRule(true), &mut req, &mut query).unwrap();
    change(&Field::Path(1), "$.id".into(), &mut req, &mut query);
    change(&Field::Capture(1), "item".into(), &mut req, &mut query);
    let resp = apikit_core::Response {
        body: r#"{"id":123}"#.into(),
        status: 200,
        ..Default::default()
    };
    let (checks, captures) = apikit_core::runner::evaluate(&resp, &req.rules, &Default::default());
    assert!(checks.iter().all(|c| c.passed));
    assert_eq!(captures["item"], "123");
    apply(Action::Source(0, "status"), &mut req, &mut query).unwrap();
    assert_eq!(req.rules[0].path, "");
    assert!(apply(Action::Compare(5, "eq"), &mut req, &mut query).is_err());
}

#[test]
fn switching_auth_schemes_resets_credentials() {
    let mut req = Request::new();
    let mut query = vec![];
    apply(Action::AuthKind("bearer"), &mut req, &mut query).unwrap();
    change(&Field::Credential, "synthetic".into(), &mut req, &mut query);
    apply(Action::AuthKind("api-key"), &mut req, &mut query).unwrap();
    assert!(req.auth_value.is_empty());
    assert_eq!(req.auth_key, "X-API-Key");
}
