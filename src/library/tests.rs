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
    w.tabs[w.active].request = p.requests[0].clone();
    w.reveal_tab = false;
    w.folded.clear();
    w.tree_area = r(0., 0., 250., 480.);
    ensure(&mut w);
    w.library.view = w.tree_area;
    w.library.tree.update(&w.projects[w.project], "", &w.folded);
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
    tree.update(&p, "", &HashSet::new());
    assert_eq!(
        tree.folders.keys().map(String::as_str).collect::<Vec<_>>(),
        ["库存", "订单", "空", "新增 B", "新增 A"]
    );
    assert_eq!(tree.folders["订单"].range.len(), 1250);
    tree.update(&p, "sku-4999", &HashSet::new());
    assert_eq!(tree.results, [4999]);
    assert_eq!(tree.at(tree::ROW + 1.), Some(Kind::Request(4999)));
    assert!(!tree.update(&p, "sku-4999", &HashSet::new()));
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
    tree.update(p, "", &w.folded);
    assert_eq!(tree.order, [1, 4]);
    tree.update(p, "put", &w.folded);
    assert_eq!(tree.order, [2]);
    assert_eq!(tree.rows.len(), 4);
    tree.filtered_closed.insert("库存/现货".into());
    tree.update(p, "put", &w.folded);
    assert_eq!(tree.rows.len(), 2);
    assert!(tree.order.is_empty());
    tree.update(p, "现货", &w.folded);
    assert_eq!(tree.order, [0, 2]);
    tree.update(p, "2025", &w.folded);
    assert!(tree.results.is_empty());
    assert_eq!(tree.rows.len(), 2);
    tree.update(p, "", &w.folded);
    assert_eq!(tree.order, [1, 4]);
    p.requests[2].folder = "订单".into();
    p.revision += 1;
    assert!(tree.update(p, "", &w.folded));
    assert_eq!(tree.order, [1, 2, 4]);
}

#[test]
fn empty_projects_and_extreme_imported_paths_remain_addressable() {
    let mut p = Project::default();
    let mut tree = Tree::default();
    tree.update(&p, "", &HashSet::new());
    assert_eq!(tree.name(0), "根目录");
    let very_deep = format!("{}尾", "层/".repeat(3000));
    p.folders.push(very_deep.clone());
    tree.update(&p, "", &HashSet::new());
    assert_eq!(tree.folders.len(), 32);
    assert_eq!(tree.path(31), very_deep);
    assert!(tree.name(31).ends_with("/尾"));
    assert!(check_folder(&p, &very_deep).is_err());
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
        assert!(check_folder(w.p(), invalid).is_err(), "{invalid}");
    }
    assert!(check_folder(w.p(), "库存/现货/阶梯价").is_ok());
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
