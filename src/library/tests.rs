mod catalog;
use super::storage::check_folder;
use super::*;
use apikit_core::{Project, Request};

fn fixture() -> (tokio::runtime::Runtime, Work) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut w = Work::new(rt.handle().clone(), None, true).unwrap();
    let p = &mut w.projects[w.project];
    p.folders = vec!["库存/现货".into(), "订单".into(), "归档/2025".into()];
    p.requests = [
        ("a", "库存/现货", "PATCH", "修改商品"),
        ("b", "订单", "GET", "查看订单"),
        ("c", "库存/现货/价格", "PUT", "修改价格"),
        ("d", "库存", "POST", "创建商品"),
        ("e", "订单", "DELETE", "删除订单"),
    ]
    .into_iter()
    .map(|(id, folder, method, name)| Request {
        id: id.into(),
        folder: folder.into(),
        method: method.into(),
        name: name.into(),
        url: format!("https://example.com/{id}"),
        ..Default::default()
    })
    .collect();
    p.models.clear();
    p.modules.clear();
    p.documents.clear();
    p.model_modules.clear();
    w.tabs[w.active].request = p.requests[0].clone();
    w.reveal_tab = false;
    w.folded.clear();
    w.tree_area = r(0., 0., 250., 480.);
    ensure(&mut w);
    w.library.view = w.tree_area;
    w.library
        .tree
        .update(&w.projects[w.project], "", &w.folded, "", &Scope::All);
    (rt, w)
}

#[test]
fn search_keeps_the_original_index_and_implicit_folders_in_first_seen_order() {
    let p = Project {
        folders: vec!["库存".into(), "订单".into(), "空".into()],
        requests: (0..5000)
            .map(|i| Request {
                folder: ["订单", "新增 B", "库存", "新增 A"][i % 4].into(),
                name: format!("SKU-{i:04}"),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let mut tree = Tree::default();
    tree.update(&p, "", &HashSet::new(), "", &Scope::All);
    assert_eq!(
        tree.folders.keys().map(String::as_str).collect::<Vec<_>>(),
        ["库存", "订单", "空", "新增 B", "新增 A"]
    );
    assert_eq!(tree.folders["订单"].range.len(), 1250);
    tree.update(&p, "sku-4999", &HashSet::new(), "", &Scope::All);
    assert_eq!(tree.results, [4999]);
    assert_eq!(tree.at(2. * tree::ROW + 1.), Some(Kind::Request(4999)));
    assert!(!tree.update(&p, "sku-4999", &HashSet::new(), "", &Scope::All));
}

#[test]
fn nested_tree_respects_collapsed_parents_and_expands_search_results_temporarily() {
    let (_rt, mut w) = fixture();
    let tree = &mut w.library.tree;
    assert_eq!(tree.order, [3, 0, 2, 1, 4]);
    assert_eq!(tree.folders["库存"].range, 0..3);
    assert_eq!(tree.folders["库存/现货"].range, 1..3);
    assert_eq!(tree.folders["库存/现货/价格"].range, 2..3);
    w.folded.insert("库存".into());
    let p = &mut w.projects[w.project];
    tree.update(p, "", &w.folded, "", &Scope::All);
    assert_eq!(tree.order, [1, 4]);
    tree.update(p, "put", &w.folded, "", &Scope::All);
    assert_eq!(tree.order, [2]);
    assert_eq!(tree.rows.len(), 5);
    tree.filtered_closed.insert("库存/现货".into());
    tree.update(p, "put", &w.folded, "", &Scope::All);
    assert_eq!(tree.rows.len(), 3);
    assert!(tree.order.is_empty());
    tree.update(p, "现货", &w.folded, "", &Scope::All);
    assert_eq!(tree.order, [0, 2]);
    tree.update(p, "2025", &w.folded, "", &Scope::All);
    assert!(tree.results.is_empty());
    assert_eq!(tree.rows.len(), 3);
    tree.update(p, "", &w.folded, "", &Scope::All);
    assert_eq!(tree.order, [1, 4]);
    p.requests[2].folder = "订单".into();
    p.revision += 1;
    assert!(tree.update(p, "", &w.folded, "", &Scope::All));
    assert_eq!(tree.order, [1, 2, 4]);
}

#[test]
fn empty_projects_and_extreme_imported_paths_remain_addressable() {
    let mut p = Project::default();
    let mut tree = Tree::default();
    tree.update(&p, "", &HashSet::new(), "", &Scope::All);
    assert_eq!(tree.name(0), "根目录");
    let very_deep = format!("{}尾", "层/".repeat(3000));
    p.folders.push(very_deep.clone());
    tree.update(&p, "", &HashSet::new(), "", &Scope::All);
    assert_eq!(tree.folders.len(), 32);
    assert_eq!(tree.path(31), very_deep);
    assert!(tree.name(31).ends_with("/尾"));
    assert!(check_folder(&p, "", &very_deep).is_err());
}

#[test]
fn implicit_directories_reject_duplicates_bad_input_and_recursive_drops() {
    let (_rt, w) = fixture();
    for invalid in [
        "库存",
        "库存/现货/价格",
        "",
        "/",
        "a/",
        "/a",
        "a/  /b",
        "a//b",
    ] {
        assert!(check_folder(w.p(), "", invalid).is_err(), "{invalid}");
    }
    assert!(check_folder(w.p(), "", "库存/现货/阶梯价").is_ok());
    let choices = targets(&w, &Source::Folder("库存".into()), false);
    assert_eq!(
        choices.into_iter().map(|c| c.1).collect::<Vec<_>>(),
        ["", "订单", "归档", "归档/2025"].map(|to| act(Action::Transfer(
            Source::Folder("库存".into()),
            to.into(),
            false
        )))
    );
}

fn point(w: &Work, kind: Kind) -> (f32, f32) {
    let y = w
        .library
        .tree
        .rows
        .iter()
        .find(|row| row.kind == kind)
        .unwrap()
        .y;
    (
        w.library.view.x + 65.,
        w.library.view.y + y - w.tree_y + 12.,
    )
}

#[test]
fn multiselect_follows_visual_order_with_shift_and_can_clear_a_subtree() {
    let (_rt, mut w) = fixture();
    let (x, y) = point(&w, Kind::Request(0));
    press(&mut w, &A::Open(0), x, y, ModifiersState::CONTROL);
    assert!(!moved(&mut w, x + 1., y + 1.));
    assert_eq!(release(&mut w, x, y), Some(act(Action::Pick(0, false))));
    picked(&mut w, 0, false).unwrap();
    picked(&mut w, 1, true).unwrap();
    assert_eq!(
        w.library.checked,
        HashSet::from(["a".into(), "b".into(), "c".into()])
    );
    let i = w.library.tree.folders.get_index_of("库存/现货").unwrap();
    assert_eq!(w.library.selected(&w.library.tree.folders[i].range), 2);
    group(&mut w, Some(i)).unwrap();
    assert_eq!(w.library.checked, HashSet::from(["b".into()]));
    group(&mut w, None).unwrap();
    assert_eq!(w.library.checked.len(), 5);
    assert!(escape(&mut w));
    assert!(!w.library.batch);
    assert!(w.library.checked.is_empty());
}

#[test]
fn drag_dispatches_one_move_or_alt_copy_and_never_drops_on_unrelated_controls() {
    let (_rt, mut w) = fixture();
    let (x, y) = point(&w, Kind::Request(0));
    let (dx, dy) = point(&w, Kind::Request(1));
    let req = Source::One("a".into());
    assert_eq!(context(&w, x, y), Some(act(Action::Menu(req.clone()))));
    press(&mut w, &A::Open(0), x, y, ModifiersState::empty());
    assert!(moved(&mut w, dx, dy));
    assert_eq!(
        release(&mut w, dx, dy),
        Some(act(Action::Transfer(req, "订单".into(), false)))
    );
    picked(&mut w, 0, false).unwrap();
    press(
        &mut w,
        &act(Action::Pick(0, false)),
        x,
        y,
        ModifiersState::ALT,
    );
    assert!(moved(&mut w, x, y + 10.));
    let root = w.library.root_target();
    assert_eq!(
        release(&mut w, root.x + 3., root.y + 4.),
        Some(act(Action::Transfer(Source::Checked, String::new(), true)))
    );
    let row = Kind::Folder(w.library.tree.folders.get_index_of("库存").unwrap());
    let (x, y) = point(&w, row);
    let hit = A::Folder("库存".into());
    press(&mut w, &hit, x, y, ModifiersState::empty());
    assert!(moved(&mut w, dx, dy));
    assert_eq!(
        release(&mut w, dx, dy),
        Some(act(Action::Transfer(
            Source::Folder("库存".into()),
            "订单".into(),
            false
        )))
    );
    press(&mut w, &hit, x, y, ModifiersState::empty());
    assert!(moved(&mut w, 500., dy));
    assert_eq!(release(&mut w, 500., dy), Some(A::Idle));
    press(&mut w, &hit, x, y, ModifiersState::empty());
    assert!(moved(&mut w, dx, dy));
    assert!(escape(&mut w));
    assert!(!w.library.dragging());
    assert!(w.library.batch);
    w.projects[w.project].id = "other".into();
    ensure(&mut w);
    assert!(!w.library.batch);
    assert!(w.library.checked.is_empty());
}

fn render(w: &mut Work, width: f32, height: f32, dark: bool, name: &str) -> Interact {
    let _scope = crate::theme::enter(if dark { 1. } else { 0. });
    let mut g = folio_render::Renderer::offscreen(width, height, 1., WHITE, None, None).unwrap();
    let mut io = Interact::default();
    assert!(g.draw(|f| {
        let clip = f.bounds();
        w.tree_area = clip;
        let mut ui = Ui {
            f,
            io: &mut io,
            clip,
            mouse: (-1., -1.),
        };
        ui.fill(clip, Color::hex(0xf3f5fb), 0.);
        draw(&mut ui, w, clip);
    }));
    if let Some(folder) = std::env::var_os("APIKIT_SNAPSHOTS") {
        let i = g.image().unwrap();
        let mut rgba = Vec::new();
        i.write_rgba(&mut rgba);
        let path = std::path::Path::new(&folder).join(format!("library-{name}.png"));
        let mut encoder =
            png::Encoder::new(std::fs::File::create(path).unwrap(), i.width, i.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }
    io
}

#[test]
fn tree_renders_visible_rows_at_small_widths_preserves_filters_and_reveals_ancestors() {
    let (_rt, mut w) = fixture();
    w.folded.extend(["库存".into(), "库存/现货".into()]);
    w.reveal_tab = true;
    let io = render(&mut w, 159., 520., false, "narrow");
    assert!(io.hits.rect_of(&A::Open(0)).is_some());
    assert!(w.folded.is_empty());
    w.reveal_tab = false;
    picked(&mut w, 0, false).unwrap();
    let io = render(&mut w, 234., 520., true, "batch");
    assert!(io.hits.rect_of(&act(Action::Pick(0, false))).is_some());
    assert!(
        io.hits
            .rect_of(&act(Action::Targets(Source::Checked, true)))
            .is_some()
    );
    w.filter = "订单".into();
    let io = render(&mut w, 320., 520., false, "filtered");
    assert!(io.hits.rect_of(&act(Action::Pick(0, false))).is_none());
    assert!(io.hits.rect_of(&act(Action::Pick(1, false))).is_some());
    group(&mut w, None).unwrap();
    assert_eq!(
        w.library.checked,
        HashSet::from(["a".into(), "b".into(), "e".into()])
    );
    assert_eq!(w.library.counts.last(), Some(&2));
    group(&mut w, None).unwrap();
    assert_eq!(w.library.checked, HashSet::from(["a".into()]));
    w.folded.insert("归档".into());
    reveal_folder(&mut w, "归档/2025");
    assert!(w.filter.is_empty());
    let io = render(&mut w, 234., 185., false, "reveal");
    assert!(io.hits.rect_of(&A::Folder("归档/2025".into())).is_some());
    assert!(w.tree_y > 0.);
}

#[test]
fn hovering_a_folded_target_expands_after_a_delay_during_drag() {
    let (_rt, mut w) = fixture();
    w.folded.insert("库存".into());
    w.library
        .tree
        .update(&w.projects[w.project], "", &w.folded, "", &Scope::All);
    let (x, y) = point(&w, Kind::Request(1));
    let (dx, dy) = point(&w, Kind::Folder(0));
    press(&mut w, &A::Open(1), x, y, ModifiersState::empty());
    assert!(moved(&mut w, dx, dy));
    let now = std::time::Instant::now();
    let deadline = paint::expand_target(&mut w, dx, dy, now).unwrap();
    assert!(deadline > now);
    assert!(w.folded.contains("库存"));
    assert_eq!(paint::expand_target(&mut w, dx, dy, deadline), None);
    assert!(!w.folded.contains("库存"));
    assert_eq!(
        release(&mut w, dx, dy),
        Some(act(Action::Transfer(
            Source::One("b".into()),
            "库存".into(),
            false
        )))
    );
}

#[test]
fn recursive_and_noop_drops_cancel_but_copying_within_a_folder_still_works() {
    let (_rt, mut w) = fixture();
    let source = w.library.tree.folders.get_index_of("库存").unwrap();
    let (x, y) = point(&w, Kind::Folder(source));
    let (dx, dy) = point(&w, Kind::Request(0));
    for keys in [ModifiersState::empty(), ModifiersState::ALT] {
        press(&mut w, &A::Folder("库存".into()), x, y, keys);
        assert!(moved(&mut w, dx, dy));
        assert_eq!(release(&mut w, dx, dy), Some(A::Idle));
    }
    for (keys, action) in [
        (ModifiersState::empty(), A::Idle),
        (
            ModifiersState::ALT,
            act(Action::Transfer(
                Source::One("a".into()),
                "库存/现货".into(),
                true,
            )),
        ),
    ] {
        press(&mut w, &A::Open(0), dx, dy, keys);
        assert!(moved(&mut w, dx + 10., dy));
        assert_eq!(release(&mut w, dx + 10., dy), Some(action));
    }
}
