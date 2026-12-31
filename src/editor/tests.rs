use super::*;
use NamedKey::*;
use folio_render::{Color, Rect, Renderer};

#[test]
fn graphemes_are_whole_edit_units() {
    let mut ed = Editor::new("🇨🇳e\u{301}🙂👩🏽‍💻".to_owned());
    ed.key(&ArrowLeft, true, false, false);
    assert_eq!(ed.selected(), "👩🏽‍💻");
    ed.insert("");
    ed.key(&Backspace, false, false, false);
    assert_eq!(ed.text(), "🇨🇳e\u{301}");
    ed.key(&Backspace, false, false, false);
    assert_eq!(ed.text(), "🇨🇳");
    ed.key(&Backspace, false, false, false);
    assert_eq!(ed.text(), "");
    for _ in 0..4 {
        ed.undo();
    }
    assert_eq!(ed.selected(), "👩🏽‍💻");
    ed.redo();
    assert_eq!(ed.text(), "🇨🇳e\u{301}🙂");
}

#[test]
fn navigation_and_word_deletions_preserve_line_ends() {
    let mut ed = Editor::new("first\r\nx\rthird\n".into());
    ed.key(&ArrowUp, false, false, true);
    ed.key(&End, false, false, true);
    ed.key(&ArrowUp, false, false, true);
    assert_eq!(ed.selection.head, 8);
    ed.key(&ArrowUp, false, false, true);
    assert_eq!(ed.selection.head, 5);
    ed.key(&Delete, false, false, true);
    assert_eq!(ed.text(), "firstx\rthird\n");
    ed.undo();
    assert_eq!(ed.starts, vec![0, 7, 9, 15]);
    ed.key(&ArrowDown, true, false, true);
    assert_eq!(ed.selected(), "\r\nx");
    ed.key(&Home, true, false, true);
    assert_eq!(ed.selected(), "\r\n");
}

#[test]
fn composition_is_not_an_edit() {
    let mut ed = Editor::new("abc".into());
    ed.select_all();
    ed.preedit = "拼音".into();
    ed.key(&Enter, false, false, true);
    assert_eq!(ed.text(), "abc");
    ed.insert("瓶");
    assert_eq!(ed.text(), "瓶");
    ed.undo();
    assert_eq!(ed.text(), "abc");
    assert_eq!(ed.selected(), "abc");
    assert!(ed.preedit.is_empty());
}

#[test]
fn undo_coalesces_typing_and_resets_redo_after_new_edit() {
    let mut ed = Editor::new(String::new());
    for v in ["a", "b", "c"] {
        ed.insert(v);
    }
    ed.key(&ArrowLeft, false, false, false);
    ed.insert("z");
    ed.undo();
    assert_eq!(ed.text(), "abc");
    ed.undo();
    assert_eq!(ed.text(), "");
    ed.redo();
    ed.insert("new");
    ed.redo();
    assert_eq!(ed.text(), "abcnew");
}

#[test]
fn incremental_index_matches_whole_text_even_when_crlf_joins() {
    let mut ed = Editor::new("a\rZ\n🇨🇳\r\nx".into());
    ed.replace(2..3, "");
    assert_eq!(ed.starts, vec![0, 3, 13]);
    ed.undo();
    let mut state = 1777u32;
    for _ in 0..2000 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        match state % 12 {
            0 => ed.key(&ArrowLeft, state & 16 != 0, false, true),
            1 => ed.key(&ArrowRight, state & 16 != 0, false, true),
            2 => ed.key(&Backspace, false, false, true),
            3 => ed.key(&Delete, false, false, true),
            4 => ed.undo(),
            5 => ed.redo(),
            6 => ed.insert("\r"),
            7 => ed.insert("\n"),
            8 => ed.insert("\r\n"),
            9 => ed.insert("🍒"),
            10 => ed.insert("z"),
            _ => ed.key(&ArrowUp, state & 16 != 0, false, true),
        }
        let truth = Editor::new(ed.value.clone());
        assert_eq!(ed.starts, truth.starts);
        for i in [ed.selection.anchor, ed.selection.head] {
            assert_eq!(i, snap_right(ed.text(), i));
        }
    }
}

fn surface() -> Renderer {
    Renderer::offscreen(320., 160., 1., Color::hex(0xffffff), None, None).unwrap()
}

#[test]
fn first_click_uses_top_row_and_drag_uses_visible_geometry() {
    let mut r = surface();
    let bounds = Rect::new(8., 8., 220., 56.);
    let mut ed = Editor::new("中文\nsecond\nthird\nfourth\nfifth".into());
    ed.click(8., 12., false);
    r.draw(|f| {
        ed.draw(f, bounds, 13., true, false, true);
    });
    ed.click(215., 12., true);
    assert_eq!(ed.selected(), "中文");
    ed.wheel(40.);
    r.draw(|f| {
        ed.draw(f, bounds, 13., true, false, true);
    });
    ed.click(8., 12., false);
    ed.click(215., 12., true);
    assert_eq!(ed.selected(), "third");
}

#[test]
fn long_single_lines_scroll_and_are_never_truncated_in_model() {
    let mut r = surface();
    let bounds = Rect::new(8., 8., 192., 32.);
    let mut ed = Editor::new(format!("{}末尾", "x".repeat(1 << 20)));
    ed.key(&End, false, false, false);
    r.draw(|f| {
        let (x, y) = ed.draw(f, bounds, 14., false, false, true);
        assert!(bounds.contains(x, y));
        ed.click(bounds.right() - 0.1, y + 2., false);
    });
    assert_eq!(ed.selection.head, ed.value.len());
    ed.wheel_x(-128.);
    r.draw(|f| {
        ed.draw(f, bounds, 14., false, false, true);
    });
    ed.click(12., 20., false);
    assert!(ed.selection.head + 12 < ed.text().len());
    ed.key(&Home, false, false, false);
    ed.insert("A");
    assert!(ed.text().starts_with('A'));
    assert!(ed.text().ends_with("末尾"));
}

#[test]
fn masked_fields_paint_only_bullets_including_preedit() {
    let mut r = surface();
    let render = |r: &mut Renderer, s: &str, ime: &str| {
        let mut ed = Editor::new(s.into());
        ed.preedit = ime.into();
        r.draw(|f| {
            ed.draw(f, Rect::new(0., 0., 280., 40.), 14., false, true, true);
        });
        let mut pixels = Vec::new();
        r.image().unwrap().write_rgba(&mut pixels);
        pixels
    };
    assert_eq!(render(&mut r, "a1🙌", "汉字"), render(&mut r, "xyz", "AB"));
}

fn json_editor(text: &str) -> Editor {
    Editor::json(text.to_owned(), false, false)
}

#[test]
fn json_pairs_completion_is_undoable_and_never_rewrites_paste() {
    let mut ed = json_editor("");
    ed.type_text("{");
    assert_eq!(ed.text(), "{}");
    assert_eq!(ed.selection.head, 1);
    ed.key(&Enter, false, false, true);
    assert_eq!(ed.text(), "{\n  \n}");
    ed.undo();
    assert_eq!(ed.selection.head, 1);
    ed.redo();
    assert_eq!(ed.selection.head, 4);
    for key in ["\"", "名字", "\"", ":", " ", "\"", "张三", "\""] {
        ed.type_text(key);
    }
    assert_eq!(ed.text(), "{\n  \"名字\": \"张三\"\n}");
    assert_eq!(ed.syntax().error(), None);
    ed.select_all();
    ed.insert("{");
    assert_eq!(ed.text(), "{");
    ed.insert("}");
    ed.key(&ArrowLeft, false, false, true);
    ed.key(&Backspace, false, false, true);
    assert_eq!(ed.text(), "");
    ed.undo();
    assert_eq!(ed.text(), "{}");
    ed.redo();
    assert_eq!(ed.text(), "");
}

#[test]
fn json_template_and_string_input_preserve_escaped_quotes() {
    let mut ed = json_editor("");
    for key in [
        "{", "\"", "姓名", "\"", ":", "\"", "{", "{", "姓名", "}", "}", "\"", ",", "\"", "n", "\"",
        ":", "{", "{", "qty", "}", "}", "}",
    ] {
        ed.type_text(key);
    }
    assert_eq!(ed.text(), r#"{"姓名":"{{姓名}}","n":{{qty}}}"#);
    assert_eq!(ed.syntax().error(), None);

    let mut ed = json_editor("");
    for key in ["\"", "拼音", "\\", "\"", "🙂"] {
        ed.type_text(key);
    }
    ed.key(&Enter, false, false, true);
    ed.type_text("\"");
    assert_eq!(ed.text(), r#""拼音\"🙂\n""#);
    assert_eq!(ed.selection.head, ed.text().len());
    assert_eq!(ed.syntax().error(), None);
}

#[test]
fn json_tab_shifts_complete_lines_in_one_undo_step_preserving_crlf() {
    let text = "{\r\n  \"🧑‍💻\": [\r\n    1\r\n  ]\r\n}";
    let mut ed = json_editor(text);
    ed.set_head(ed.starts[3], false);
    ed.set_head(ed.starts[1], true);
    ed.key(&Tab, false, false, true);
    assert_eq!(ed.text(), "{\r\n    \"🧑‍💻\": [\r\n      1\r\n  ]\r\n}");
    ed.key(&Tab, true, false, true);
    assert_eq!(ed.text(), text);
    ed.undo();
    ed.undo();
    assert_eq!(ed.selected(), "  \"🧑‍💻\": [\r\n    1\r\n");
    ed.set_head(ed.line(1).end, false);
    ed.key(&Enter, false, false, true);
    assert!(ed.text().contains("[\r\n    \r\n"));
}

#[test]
fn json_fold_uses_visual_rows_but_keeps_original_selection_bytes() {
    let text = "{\n  \"数组\": [\n    1,\n    2\n  ],\n  \"b\": 2\n}";
    let mut ed = json_editor(text);
    let mut renderer = surface();
    let rect = Rect::new(10., 10., 290., 140.);
    ed.click(40., 40., false); // first click in the gutter on the array
    renderer.draw(|f| {
        ed.draw(f, rect, 13., true, false, true);
    });
    assert!(ed.folded(1));
    assert_eq!(ed.visible_lines(), 5);
    ed.key(&ArrowDown, false, false, true);
    assert_eq!(ed.row(ed.selection.head), 4);
    ed.click(58., 80., false);
    assert_eq!(ed.row(ed.selection.head), 5);
    ed.select_all();
    assert_eq!(ed.selected(), text);
    ed.set_head(ed.starts[3], false);
    assert_eq!(ed.visible_lines(), 7);
    assert_eq!(ed.text(), text);
    assert!(ed.toggle_fold(1));
    assert!(ed.toggle_fold(0));
    assert_eq!(ed.visible_lines(), 2);
    assert!(ed.toggle_fold(0));
    assert_eq!(ed.visible_lines(), 7);
}

#[test]
fn json_error_click_scrolls_to_invalid_line_without_mutation() {
    let mut ed = json_editor(&format!("[\n{}  错误\n]", "  1,\n".repeat(450)));
    let p = ed.syntax().error().unwrap().0;
    let mut renderer = surface();
    let rect = Rect::new(6., 6., 300., 145.);
    ed.click(245., 145., false);
    renderer.draw(|f| {
        ed.draw(f, rect, 13., true, false, true);
    });
    assert_eq!(ed.selection.head, p);
    assert!(ed.undo.is_empty());
    assert!(ed.view.page_lines() >= 4);
    assert_eq!(ed.row(p), 451);
}

#[test]
fn json_large_body_keeps_literal_editing_and_navigation() {
    let mut ed = json_editor(&".".repeat(syntax::MAX_BYTES + 1));
    ed.type_text("[");
    assert!(ed.text().ends_with("["));
    ed.key(&Home, false, false, true);
    ed.insert("中文");
    ed.key(&End, false, false, true);
    let mut renderer = surface();
    renderer.draw(|f| {
        ed.draw(f, Rect::new(0., 0., 315., 100.), 13., true, false, true);
    });
    assert_eq!(ed.selection.head, ed.text().len());
}

#[test]
fn json_folds_track_line_insertions_and_reset_when_quotes_change() {
    let mut ed = json_editor("{\n  \"rows\": [\n    1,\n    2\n  ],\n  \"b\": 2\n}");
    assert!(ed.toggle_fold(1));
    ed.set_head(1, false);
    ed.insert("\n");
    assert!(ed.folded(2));
    ed.undo();
    assert!(ed.folded(1));
    ed.insert("\"");
    assert!(!ed.folded(1));
}

#[test]
fn suggestions_only_defer_the_current_token_diagnostic() {
    let text = r#"{"sku":"{{}}"}"#;
    let start = text.find("{{").unwrap();
    let mut ed = Editor::json(text.into(), false, false);
    let error = ed.diagnostic().unwrap();
    assert_eq!(error.0, start);
    ed.completion_site(Some(start..start + 4));
    assert!(ed.diagnostic().is_none());
    ed.completion_site(None);
    assert_eq!(ed.diagnostic(), Some(error));
    ed.completion_site(Some(0..1));
    assert_eq!(ed.diagnostic(), Some(error));
}

#[test]
fn json_passive_preview_never_reports_a_prefix_as_invalid() {
    let mut cache = None;
    let partial = Editor::json_preview(&mut cache, "[\"中文\", ", true);
    assert!(partial.diagnostic().is_none());
    let whole = Editor::json_preview(&mut cache, "[\"中文\", ", false);
    assert!(whole.diagnostic().is_some());
    assert_eq!(whole.error_column(whole.value.len()), 8);
    let valid = Editor::json_preview(&mut cache, "[\"中文\"]", false);
    assert!(valid.diagnostic().is_none());
}
