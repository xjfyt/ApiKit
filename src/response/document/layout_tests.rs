use super::*;

#[test]
fn dense_documents_keep_their_indexes_within_budget() {
    let body = format!(
        "[{}]",
        (0..4000)
            .map(|n| format!(r#"{{"id":{n},"label":"蓝莓果酱","active":true}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    let resp = Response {
        body,
        ..Default::default()
    };
    let doc = Document::new(Page::Pretty, Some(&resp), &Request::new(), false);
    assert!(doc.json);
    assert_eq!(doc.lines.len(), 20_002);
    eprintln!(
        "json layout={} json_index={} rendered={} lines={} bytes/row={} bytes/hit={}",
        doc.layout_bytes(),
        doc.json_bytes(),
        doc.text.capacity(),
        doc.lines.capacity() * size_of::<Line>(),
        size_of::<Line>(),
        size_of::<Hit>()
    );
    assert!(doc.layout_bytes() < 1_500_000);
    let raw = "sku\t42\tCNY\n".repeat(MAX_LINES);
    let mut text = Document::plain(&raw);
    assert_eq!(text.lines.len(), MAX_LINES);
    eprintln!(
        "text layout={} text_index={} rendered={}",
        text.layout_bytes(),
        text.lines.capacity() * size_of::<Line>(),
        text.text.capacity()
    );
    assert!(text.layout_bytes() < 1_300_000);
    assert!(text.search("sku"));
    assert_eq!(text.matches.len(), MAX_MATCHES);
    eprintln!(
        "searched text layout={} hits={} matches={}",
        text.layout_bytes(),
        text.hits.capacity() * size_of::<Hit>(),
        text.matches.capacity() * size_of::<usize>()
    );
    assert!(text.layout_bytes() < 1_700_000);
    assert!(text.search(""));
    assert_eq!(text.hits.capacity() + text.matches.capacity(), 0);
    assert_eq!(text.text, raw);
}

#[test]
fn final_row_and_hit_keep_full_positions_after_truncation() {
    let body = format!(
        "{}{}excluded",
        "不匹配\n".repeat(MAX_LINES - MAX_MATCHES),
        "💡\tSKU\n".repeat(MAX_MATCHES)
    );
    let response = Response {
        body,
        ..Default::default()
    };
    let mut doc = Document::new(Page::Raw, Some(&response), &Request::new(), false);
    assert!(doc.search("SKU"));
    assert_eq!(doc.lines.len(), MAX_LINES);
    assert_eq!(doc.matches.len(), MAX_MATCHES);
    let last = &doc.hits[doc.matches[MAX_MATCHES - 1]];
    assert_eq!(last.line(), MAX_LINES - 1);
    assert_eq!(last.match_index(), MAX_MATCHES - 1);
    let row = &doc.lines[last.line()];
    assert_eq!(row.number(), MAX_LINES - 1);
    let last_text = &doc.text[row.span()];
    assert_eq!(&last_text[last.span()], "SKU");
    assert_eq!(doc.line_text(row.number()), Some("💡\tSKU"));
    assert!(!doc.text.ends_with("excluded"));
    assert!(response.body.ends_with("excluded"));
}

#[test]
fn field_actions_borrow_the_pretty_literal_and_bound_capture_labels() {
    let name = "𝟙".repeat(70);
    let quoted = format!(r#"{}\": text"#, "中".repeat(300));
    let source = serde_json::json!({
        name.clone(): quoted,
        "quoted.名": [[true, null], {"number": 17}],
        "protected": {"password": "private"},
        "other": "A".repeat(1025),
    });
    let body = source.to_string();
    let raw = Response {
        body,
        ..Default::default()
    };
    let mut doc = Document::new(Page::Pretty, Some(&raw), &Request::new(), false);
    assert_eq!(doc.text, serde_json::to_string_pretty(&source).unwrap());
    doc.fold_all();
    let fields: Vec<_> = (0..doc.lines.len()).filter_map(|n| doc.field(n)).collect();
    let find = |key: &str| fields.iter().find(|f| f.path == key).unwrap();
    let long = find(&format!("$.{name}"));
    assert_eq!(long.capture().capture, "𝟙".repeat(64));
    assert_eq!(long.assertion().expected, source[&name].to_string());
    let nested = find(r#"$["quoted.名"][0][1]"#);
    assert_eq!(nested.assertion().expected, "null");
    assert_eq!(nested.capture().capture, "quoted名_0_1");
    assert_eq!(
        find(r#"$["quoted.名"][1].number"#).assertion().expected,
        "17"
    );
    for key in ["$.other", "$.protected", "$.protected.password"] {
        let rule = find(key).assertion();
        assert_eq!(rule.op, "exists");
        assert!(rule.expected.is_empty());
    }
}

#[test]
fn pretty_print_stops_during_oversized_indentation_and_falls_back_to_raw() {
    let body = format!(
        "{}{}0{}",
        "[".repeat(72),
        "1,".repeat(15_500),
        "]".repeat(72)
    );
    let value: Value = serde_json::from_str(&body).unwrap();
    let mut writer = PrettyWriter::default();
    assert!(serde_json::to_writer_pretty(&mut writer, &value).is_err());
    assert!(writer.0.capacity() <= PREVIEW * 2);
    let raw = Response {
        body,
        ..Default::default()
    };
    let doc = Document::new(Page::Pretty, Some(&raw), &Request::new(), false);
    assert!(!doc.json);
    assert!(doc.notice.contains("原文"));
    assert_eq!(doc.text, raw.body);
}
