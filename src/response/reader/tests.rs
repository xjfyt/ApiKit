use super::super::{Action as ResponseAction, paint};
use super::*;
use apikit_core::Request;
use folio_render::Renderer;

const EXAMPLE: &str = r#"{"items":[{"product.sku":"AP-001","name":"雾蓝方格笔记本","price":19.9,"stock":12},{"product.sku":"AP-002","name":"大号笔袋","price":25.9}],"count":2}"#;

fn viewer(body: &str, page: Page) -> Viewer {
    Viewer {
        page,
        document: Some(Document::new(
            page,
            None,
            &Request {
                example: body.to_owned(),
                ..Request::new()
            },
            false,
        )),
        ..Viewer::default()
    }
}

fn paint(
    v: &mut Viewer,
    width: f32,
    height: f32,
    scale: f32,
    mouse: (f32, f32),
    shot: &str,
) -> Interact {
    let mut g = Renderer::offscreen(width, height, scale, WHITE, None, None).unwrap();
    let bounds = r(0., 0., width, height);
    let mut state = Interact::default();
    assert!(g.draw(|f| {
        let mut ui = Ui {
            f,
            mouse,
            io: &mut state,
            clip: bounds,
        };
        ui.fill(bounds, WHITE, 0.);
        paint::rows(&mut ui, bounds.inset(4., 6.), v);
    }));
    if !shot.is_empty()
        && let Some(out) = std::env::var_os("APIKIT_SNAPSHOTS")
    {
        let im = g.image().unwrap();
        let mut rgba = Vec::new();
        im.write_rgba(&mut rgba);
        let f =
            std::fs::File::create(std::path::Path::new(&out).join(format!("reader-{shot}.png")))
                .unwrap();
        let mut enc = png::Encoder::new(f, im.width, im.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
    state
}

fn point(v: &Viewer, needle: &str) -> (f32, f32) {
    let text = &v.document.as_ref().unwrap().text;
    let byte = text.find(needle).unwrap();
    for (i, row) in v.reader.rows.iter().enumerate() {
        if let Some((_, x)) = row.stops.iter().find(|(at, _)| *at == byte) {
            return (
                v.reader.origin.0 + x,
                v.reader.origin.1 + i as f32 * ROW + 0.5 * ROW,
            );
        }
    }
    panic!("could not find visible text {needle}");
}

#[test]
fn selection_uses_graphemes_and_preserves_exact_line_breaks() {
    let text = "abc👩‍💻e\u{301}中文\r\n  下一行\n\nend";
    let mut v = viewer(text, Page::Raw);
    for scale in [1., 2.] {
        paint(&mut v, 520., 210., scale, (-1., -1.), "");
        let (a, b) = point(&v, "👩");
        let (c, d) = point(&v, "行");
        let row = &v.reader.rows[0];
        for (at, _) in &row.stops {
            assert!(text.grapheme_indices(true).any(|(i, _)| i == *at));
        }
        assert!(v.read_press(c, d, false));
        assert!(v.read_drag(a, b));
        assert!(v.read_release(a, b));
        assert_eq!(v.read_selected(), Some("👩‍💻e\u{301}中文\r\n  下一"));
        assert!(v.reader.has_state());
        let Some(A::Select(menu)) = v.read_menu(a, b) else {
            panic!("missing context menu")
        };
        assert!(
            menu.iter()
                .any(|(_, cmd)| *cmd == action(Action::CopySelection))
        );
        assert!(v.read_select_all());
        assert_eq!(v.read_selected(), Some(text));
    }
    v.invalidate();
    assert!(v.read_selected().is_none());
    assert!(!v.read_select_all());
    assert!(!v.reader.has_state());
}

#[test]
fn click_word_line_and_shift_anchor_are_independent_of_selection_direction() {
    let mut v = viewer("hello world\nxy", Page::Raw);
    paint(&mut v, 460., 150., 1., (-1., -1.), "");
    let (x, y) = point(&v, "ell");
    assert!(v.read_press(x, y, false));
    assert!(!v.read_release(x, y));
    v.reader.last.as_mut().unwrap().0 = Instant::now();
    assert!(v.read_press(x, y, false));
    assert!(v.read_release(x, y));
    assert_eq!(v.read_selected(), Some("hello"));
    v.reader.last.as_mut().unwrap().0 = Instant::now();
    assert!(v.read_press(x, y, false));
    assert!(v.read_release(x, y));
    assert_eq!(v.read_selected(), Some("hello world"));
    let (x, y) = point(&v, "xy");
    assert!(v.read_press(x, y, true));
    assert!(v.read_release(x, y));
    assert_eq!(v.read_selected(), Some("hello world\n"));
    assert!(!v.read_press(100., 140., false));
    assert!(v.read_menu(100., 140.).is_none());
}

#[test]
fn right_click_commands_resolve_quoted_values_and_stable_json_paths() {
    let mut v = viewer(EXAMPLE, Page::Pretty);
    paint(&mut v, 690., 380., 1., (-1., -1.), "");
    let (x, y) = point(&v, "AP-001");
    let Some(A::Select(menu)) = v.read_menu(x, y) else {
        panic!("missing menu")
    };
    let target = A::Copy(r#"$.items[0]["product.sku"]"#.into());
    assert!(menu.iter().any(|(_, cmd)| *cmd == target));
    assert!(
        menu.iter()
            .any(|(_, cmd)| *cmd == action(Action::CopyValue(3)))
    );
    assert_eq!(v.document.as_ref().unwrap().value(3), Some(r#""AP-001""#));
    assert_eq!(
        menu.iter()
            .filter(|(_, cmd)| matches!(cmd, A::AddRule(_)))
            .count(),
        2
    );
    let (a, b) = point(&v, "雾蓝");
    let (c, d) = point(&v, ",\n      \"stock\"");
    v.read_press(a, b, false);
    v.read_release(c, d);
    assert_eq!(
        v.read_selected(),
        Some("雾蓝方格笔记本\",\n      \"price\": 19.9")
    );
    paint(&mut v, 690., 380., 1., (a, b), "selected");
}

#[test]
fn folding_shortens_scroll_range_and_search_opens_only_the_hit_branch() {
    let mut v = viewer(EXAMPLE, Page::Pretty);
    let io = paint(&mut v, 440., 210., 1., (-1., -1.), "");
    let btn = io.hits.rect_of(&action(Action::Fold(1))).unwrap();
    assert_eq!(
        io.hits.at(btn.x + 6., btn.y + 6.),
        Some(&action(Action::Fold(1)))
    );
    v.read_action(Action::Fold(1), EXAMPLE).unwrap();
    let _theme = crate::theme::enter(1.);
    let io = paint(&mut v, 440., 210., 2., (-1., -1.), "folded");
    assert_eq!(v.reader.rows.len(), 4);
    assert!(
        io.hits
            .rect_of(&A::Resp(ResponseAction::Hover(3)))
            .is_none()
    );
    let (x, y) = point(&v, "count");
    let Some(A::Select(options)) = v.read_menu(x, y) else {
        panic!("missing menu")
    };
    assert!(
        options
            .iter()
            .any(|(_, cmd)| *cmd == A::Copy("$.count".into()))
    );
    assert!(
        options
            .iter()
            .any(|(_, cmd)| *cmd == action(Action::UnfoldAll))
    );
    v.read_action(Action::FoldAll, EXAMPLE).unwrap();
    v.document.as_mut().unwrap().search("大号笔袋");
    v.jump = true;
    paint(&mut v, 440., 240., 1., (-1., -1.), "search");
    let doc = v.document.as_ref().unwrap();
    assert_eq!(doc.folded(2), Some(true));
    let (x, y) = point(&v, "大号笔袋");
    assert!(v.read_menu(x, y).is_some());
    v.read_action(Action::UnfoldAll, EXAMPLE).unwrap();
    assert!(!v.document.as_ref().unwrap().has_folds());
}

#[test]
fn scroll_reuses_visible_layout_and_never_materializes_every_line() {
    let mut v = viewer(&"one two three\n".repeat(30_000), Page::Raw);
    paint(&mut v, 520., 150., 1., (-1., -1.), "");
    let old = v.reader.rows[2].stops.as_ptr();
    v.offset += ROW;
    paint(&mut v, 520., 150., 1., (-1., -1.), "");
    assert_eq!(old, v.reader.rows[1].stops.as_ptr());
    v.offset = f32::MAX;
    paint(&mut v, 520., 150., 1., (-1., -1.), "");
    assert_eq!(v.reader.rows.back().unwrap().index, 29_999);
    assert!(v.reader.rows.len() < 10);
    assert!(v.read_select_all());
    assert_eq!(v.read_selected().unwrap().len(), 30_000 * 14);
}

#[test]
fn exact_json_literals_retain_escape_spelling_large_numbers_and_container_spacing() {
    let raw = r#" { "x":[ {}, [1,2], { "quote.\":": 12345678901234567890123456789, "word":"\u5b57\u4e32", "rate":3.00E+3 } ] } "#;
    let v = viewer(raw, Page::Pretty);
    let d = v.document.as_ref().unwrap();
    assert_eq!(literal::get(d, 0, raw), Some(raw.trim()));
    assert_eq!(literal::get(d, 2, raw), Some("{}"));
    assert_eq!(literal::get(d, 3, raw), Some("[1,2]"));
    assert_eq!(literal::get(d, 5, raw), Some("2"));
    assert_eq!(
        literal::get(d, 8, raw),
        Some("12345678901234567890123456789")
    );
    assert_eq!(literal::get(d, 9, raw), Some(r#""\u5b57\u4e32""#));
    assert_eq!(literal::get(d, 10, raw), Some("3.00E+3"));
    assert_eq!(literal::get(d, 11, raw), None);
    assert_eq!(literal::get(d, 9, "not JSON"), None);
    assert_eq!(literal::get(d, 9, "{}"), None);
    let raw = format!(r#"{{"{}":[null,1.2500],"other":0}}"#, "key".repeat(500));
    let v = viewer(&raw, Page::Pretty);
    let d = v.document.as_ref().unwrap();
    assert!(d.field(3).is_none());
    assert_eq!(literal::get(d, 3, &raw), Some("1.2500"));
    assert_eq!(literal::get(d, 5, &raw), Some("0"));
}

#[test]
fn inline_copy_shortcuts_yield_to_text_on_narrow_layouts() {
    let mut v = viewer(r#"{"id": 42}"#, Page::Pretty);
    let copy = action(Action::CopyValue(1));
    let path = A::Copy("$.id".into());
    paint(&mut v, 420., 120., 1., (88., 39.), "field");
    let end = v.reader.origin.0 + v.reader.rows[1].stops.last().unwrap().1;
    for (room, buttons) in [(260., 2), (94., 2), (62., 1), (24., 0)] {
        let io = paint(&mut v, (end + room).ceil(), 120., 1., (88., 39.), "");
        assert_eq!(io.hits.rect_of(&copy).is_some(), buttons >= 1);
        assert_eq!(io.hits.rect_of(&path).is_some(), buttons >= 2);
        if let Some(rect) = io.hits.rect_of(&copy) {
            let row = &v.reader.rows[1];
            assert!(rect.x > v.reader.origin.0 + row.stops.last().unwrap().1);
        }
    }
}
