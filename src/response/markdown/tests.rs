use super::*;
use folio_render::Renderer;
use unicode_segmentation::UnicodeSegmentation;

#[test]
fn rich_text_and_markers_are_retained_without_link_or_image_destinations() {
    let tree = blocks(
        "## 响应\n\n**通过** *ok* ~~old~~ [文档](https://example.invalid/path) ![图](file:///image.png)\n\n> `GET`\n\n3. A\n4. B\n   - C\n\n---\n\n<script>alert('x')</script>",
    );
    assert!(matches!(tree[0].kind, Kind::Title(2)));
    let body = &tree[1].cells[0];
    assert!(body.spans.iter().any(|(_, style)| style.bold));
    assert!(body.spans.iter().any(|(_, style)| style.italic));
    assert!(body.spans.iter().any(|(_, style)| style.strike));
    assert!(body.spans.iter().any(|(_, style)| style.link));
    assert!(body.text.contains("图") && !body.text.contains("://"));
    assert!(tree[2].quote && tree[2].cells[0].spans[0].1.code);
    assert_eq!(tree[3].marker, "3.");
    assert_eq!(tree[4].marker, "4.");
    assert_eq!(tree[5].indent, 2);
    assert!(matches!(tree[6].kind, Kind::Rule));
    assert!(tree[7].cells[0].text.contains("<script>"));
}

#[test]
fn preview_limits_leave_a_notice_without_splitting_unicode() {
    for input in ["测".repeat(MAX_BYTES / 3 + 1), "a\n\n".repeat(12_000)] {
        let tree = blocks(&input);
        assert!(tree.last().unwrap().cells[0].text.contains("原文"));
    }
}

#[test]
fn wrapping_preserves_emoji_accents_and_table_alignment() {
    let mut renderer = Renderer::offscreen(400., 200., 1., WHITE, None, None).unwrap();
    let mut doc = Markdown::default();
    renderer.draw(|f| {
        let clusters = "🌐👩‍💻中文e\u{301}📚";
        doc.update(f, 27., clusters);
        let first = &doc.tiles[0];
        let lines: Vec<_> = first.cells[0]
            .lines
            .iter()
            .map(|line| &clusters[line.span.clone()])
            .collect();
        assert_eq!(lines, clusters.graphemes(true).collect::<Vec<_>>());
        doc.update(f, 290., "| 响应 | 延时 |\n|:--|--:|\n|有效数据|42 ms|");
        assert_eq!(doc.tiles.len(), 2);
        assert!(matches!(
            doc.tiles[0].block.kind,
            Kind::Row { header: true, .. }
        ));
        assert_eq!(doc.tiles[1].cells[1].align, Alignment::Right);
        assert!(doc.tiles[0].next_y() <= doc.tiles[1].y);
    });
}

#[test]
fn streaming_fence_reflows_follows_and_copies_original_code() {
    let mut renderer = Renderer::offscreen(400., 200., 1., WHITE, None, None).unwrap();
    let mut io = Interact::default();
    let mut doc = Markdown::default();
    let mut offset = 0.;
    renderer.draw(|f| {
        let bounds = r(0., 0., 400., 200.);
        let mut ui = Ui {
            f,
            mouse: (-1., -1.),
            clip: bounds,
            io: &mut io,
        };
        let partial = "## ApiKit\n\n```rust\nfn main() {";
        doc.draw(&mut ui, bounds, partial, &mut offset, false);
        let title = doc.tiles[0].cells.as_ptr();
        let source = "fn main() {\n\tprintln!(\"Hello 接口\");\n}\n";
        let complete = format!(
            "## ApiKit\n\n```rust\n{source}```\n\n{}",
            "下一行\n".repeat(20)
        );
        doc.draw(&mut ui, bounds, &complete, &mut offset, false);
        assert_eq!(title, doc.tiles[0].cells.as_ptr());
        assert!(ui.io.hits.rect_of(&A::Copy(source.to_owned())).is_some());
        assert_eq!(offset, 0.);
        doc.draw(&mut ui, bounds, &complete, &mut offset, true);
        assert!(offset > 100.);
        doc.draw(
            &mut ui,
            r(0., 0., 115., 195.),
            &complete,
            &mut offset,
            false,
        );
        assert!(doc.tiles[1].cells[0].lines.len() > 3);
        doc.draw(&mut ui, bounds, "结束", &mut offset, false);
        assert_eq!(offset, 0.);
        assert_eq!(ui.clip, bounds);
    });
}
