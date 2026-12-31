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
