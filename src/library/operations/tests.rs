use super::*;
use crate::workbench::Tab;
use apikit_core::Scenario;
use tokio_util::sync::CancellationToken;

fn commit(
    w: &mut Work,
    ids: &[String],
    folder: Option<&str>,
    target: &str,
    copy: bool,
    save: impl FnOnce(&mut Work) -> Result<(), String>,
) -> Result<(usize, String), String> {
    commit_to(w, ids, folder, Target::Folder { target, copy }, save)
}

fn example() -> Work {
    let mut w = Work::new(tokio::runtime::Handle::current(), None, true).unwrap();
    let mut p = Project {
        revision: 7,
        folders: ["订单/北/空", "订单/北区", "仓库/分部", "中央"]
            .map(String::from)
            .to_vec(),
        scenarios: vec![Scenario {
            steps: vec!["1".into(), "2".into()],
            ..Default::default()
        }],
        ..Default::default()
    };
    for (key, name, path) in [
        ("1", "列表", "订单/北"),
        ("2", "列表", "订单/北/明细"),
        ("3", "列表", "订单/北区"),
        ("4", "列表 副本", "仓库"),
        ("5", "列表 副本 3", "仓库"),
    ] {
        let mut r = Request::new();
        r.id = key.into();
        r.name = name.into();
        r.folder = path.into();
        r.body = "已保存".into();
        p.requests.push(r);
    }
    let mut draft = Tab::new(p.requests[0].clone());
    draft.pinned = true;
    draft.dirty = true;
    draft.request.body = "未保存".into();
    let mut new = Tab::new(Request::new());
    new.request.folder = "订单/北/明细".into();
    new.dirty = true;
    w.tabs = vec![draft, new];
    w.projects = vec![p];
    w
}

fn scoped() -> Work {
    let mut w = example();
    let p = &mut w.projects[0];
    p.modules.push(apikit_core::Module {
        id: "m".into(),
        name: "发货".into(),
        folders: vec!["订单/北/空".into(), "仓库".into()],
        ..Default::default()
    });
    let mut item = p.requests[0].clone();
    item.module_id = "m".into();
    item.id = "6".into();
    w.tabs.push(Tab::new(item.clone()));
    p.requests.push(item.clone());
    item.quick = true;
    item.id = "7".into();
    let mut draft = Tab::new(item.clone());
    draft.request.body = "草稿".into();
    draft.dirty = true;
    w.tabs.push(draft);
    p.requests.push(item);
    w.library.module_id = "m".into();
    w
}

#[tokio::test]
async fn folder_move_touches_only_this_module_and_ignores_quick_requests() {
    let mut w = scoped();
    let original = w.p().clone();
    let reject = |_: &mut Work| -> Result<(), String> { panic!("不可跨模块拖放") };
    assert!(commit(&mut w, &["1".into()], None, "仓库", false, reject).is_err());
    assert!(commit(&mut w, &["6".into()], None, "中央", false, reject).is_err());
    assert!(
        commit(&mut w, &[], Some("订单"), "仓库", false, |_| Err(
            "冲突".into()
        ))
        .is_err()
    );
    assert_eq!(w.p(), &original);
    let (moved, path) = commit(&mut w, &[], Some("订单"), "仓库", false, |_| Ok(())).unwrap();
    assert_eq!((moved, path.as_str()), (1, "仓库/订单"));
    assert_eq!(w.p().folders, original.folders);
    assert_eq!(w.p().requests[..5], original.requests[..5]);
    assert_eq!(w.p().requests[5].folder, "仓库/订单/北");
    assert_eq!(w.p().requests[6], original.requests[6]);
    assert_eq!(w.tabs[0].request.folder, "订单/北");
    assert_eq!(w.tabs[2].request.folder, "仓库/订单/北");
    assert_eq!(w.tabs[3].request.folder, "订单/北");
    assert!(
        w.p().modules[0]
            .folders
            .contains(&"仓库/订单/北/空".to_owned())
    );
}

#[tokio::test]
async fn filing_quick_request_converts_only_the_destination_copy_or_move() {
    let mut w = scoped();
    let ids = ["7".into()];
    // Moving from the quick list to the root is meaningful even with no path.
    w.tabs[3].request.folder.clear();
    w.projects[0].requests[6].folder.clear();
    let original = w.p().clone();
    assert!(commit(&mut w, &ids, None, "", false, |_| Err("冲突".into())).is_err());
    assert_eq!(w.p(), &original);
    assert!(w.tabs[3].request.quick);
    commit(&mut w, &ids, None, "仓库", true, |_| Ok(())).unwrap();
    let copy = w.p().requests.last().unwrap();
    assert!(!copy.quick);
    assert_eq!(copy.module_id, "m");
    assert_eq!(copy.folder, "仓库");
    assert_eq!(copy.name, "列表 副本");
    assert_eq!(copy.body, "已保存");
    assert_ne!(copy.id, "7");
    assert_eq!(w.p().requests[6], original.requests[6]);
    assert!(w.tabs[3].request.quick);
    commit(&mut w, &ids, None, "", false, |_| Ok(())).unwrap();
    assert!(!w.p().requests[6].quick && !w.tabs[3].request.quick);
    assert_eq!(w.p().requests[6].id, "7");
    assert_eq!(w.p().requests[6].body, "已保存");
    assert!(w.tabs[3].dirty);
    assert_eq!(w.tabs[3].request.body, "草稿");
}

#[tokio::test]
async fn switching_modules_preserves_kind_and_ids_and_rejects_stale_targets() {
    let mut w = scoped();
    let original = w.p().clone();
    let ids = ["7".into()];
    for id in ["m", "missing"] {
        assert!(
            commit_to(&mut w, &ids, None, Target::Module(id), |_| panic!(
                "不能写入失效目标"
            ))
            .is_err()
        );
    }
    assert!(
        commit_to(&mut w, &ids, None, Target::Module(""), |_| Err(
            "冲突".into()
        ))
        .is_err()
    );
    assert_eq!(w.p(), &original);
    assert_eq!(w.tabs[3].request.module_id, "m");
    commit_to(&mut w, &ids, None, Target::Module(""), |_| Ok(())).unwrap();
    let quick = &w.p().requests[6];
    assert!(quick.quick && quick.module_id.is_empty() && quick.folder.is_empty());
    assert!(w.tabs[3].request.quick && w.tabs[3].request.module_id.is_empty());
    assert_eq!(w.tabs[3].request.body, "草稿");
    w.library.module_id.clear();
    commit_to(&mut w, &["1".into()], None, Target::Module("m"), |_| Ok(())).unwrap();
    let request = &w.p().requests[0];
    assert!(!request.quick && request.folder.is_empty());
    assert_eq!(request.module_id, "m");
    assert_eq!(request.id, w.p().scenarios[0].steps[0]);
    assert_eq!(w.tabs[0].request.module_id, "m");
    assert_eq!(w.tabs[0].request.body, "未保存");
    assert!(w.p().folders.contains(&"订单/北".to_owned()));
}

#[tokio::test]
async fn moving_an_implicit_branch_updates_only_paths_in_open_and_saved_data() {
    let mut w = example();
    let result = commit(&mut w, &[], Some("订单/北"), "仓库", false, |w| {
        let p = &mut w.projects[w.project];
        p.revision += 1;
        assert_eq!(p.requests[0].body, "已保存");
        Ok(())
    })
    .unwrap();
    assert_eq!(result, (2, "仓库/北".into()));
    assert_eq!(w.p().revision, 8);
    assert_eq!(w.p().requests[0].folder, "仓库/北");
    assert_eq!(w.p().requests[1].folder, "仓库/北/明细");
    assert_eq!(w.p().requests[2].folder, "订单/北区");
    assert_eq!(w.p().scenarios[0].steps, ["1", "2"]);
    assert!(w.p().folders.contains(&"仓库/北/空".to_string()));
    assert!(w.tabs[0].dirty && w.tabs[0].pinned);
    assert_eq!(w.tabs[0].request.body, "未保存");
    assert_eq!(w.tabs[0].request.folder, "仓库/北");
    assert_eq!(w.tabs[1].request.folder, "仓库/北/明细");
    assert_eq!(
        commit(&mut w, &[], Some("仓库/北/空"), "", false, |_| Ok(())).unwrap(),
        (0, "空".into())
    );
}

#[tokio::test]
async fn copy_names_are_unique_even_for_duplicate_requests_and_existing_numbered_copies() {
    let mut w = example();
    let ids = ["1".into(), "2".into(), "1".into(), "3".into()];
    let result = commit(&mut w, &ids, None, "仓库", true, |_| Ok(())).unwrap();
    assert_eq!(result, (3, "仓库".into()));
    let p = w.p();
    assert_eq!(p.requests[5].name, "列表 副本 2");
    assert_eq!(p.requests[6].name, "列表 副本 4");
    assert_eq!(p.requests[7].name, "列表 副本 5");
    assert_eq!(
        p.requests
            .iter()
            .map(|r| &r.id)
            .collect::<HashSet<_>>()
            .len(),
        8
    );
    assert_eq!(p.requests[5].body, "已保存");
    assert_eq!(p.scenarios[0].steps, ["1", "2"]);
    assert_eq!(w.tabs[0].request.folder, "订单/北");
    assert_eq!(w.tabs[0].request.body, "未保存");
    let branch = commit(&mut w, &[], Some("订单/北"), "订单", true, |_| Ok(())).unwrap();
    assert_eq!(branch, (2, "订单/北 副本".into()));
    assert_eq!(w.p().requests[9].folder, "订单/北 副本/明细");
    let again = commit(&mut w, &[], Some("订单/北"), "订单", true, |_| Ok(())).unwrap();
    assert_eq!(again, (2, "订单/北 副本 2".into()));
}

#[tokio::test]
async fn version_conflicts_roll_back_every_edit_including_empty_directories() {
    let mut w = example();
    let before = w.p().clone();
    for copy in [true, false] {
        for (ids, source) in [
            (vec!["1".into(), "2".into()], None),
            (vec![], Some("订单")),
            (vec![], Some("订单/北/空")),
        ] {
            let error = commit(&mut w, &ids, source, "仓库", copy, |w| {
                w.projects[w.project].revision += 1;
                Err("冲突".into())
            });
            assert_eq!(error.unwrap_err(), "冲突");
            assert_eq!(w.p(), &before);
            assert_eq!(w.tabs[0].request.folder, "订单/北");
            assert_eq!(w.tabs[1].request.folder, "订单/北/明细");
        }
    }
}

#[tokio::test]
async fn moving_a_mixed_selection_does_not_overwrite_an_unrelated_draft_path() {
    let mut w = example();
    w.tabs[0].request.folder = "仓库/北/新页".into();
    assert!(commit(&mut w, &[], Some("订单/北"), "仓库", false, |_| Ok(())).is_err());
    let result = commit(
        &mut w,
        &["1".into(), "3".into()],
        None,
        "订单/北",
        false,
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(result, (1, "订单/北".into()));
    assert_eq!(w.p().requests[2].folder, "订单/北");
    assert_eq!(w.tabs[0].request.folder, "仓库/北/新页");
}

#[tokio::test]
async fn moving_the_last_child_keeps_implicit_source_folders() {
    let mut w = example();
    commit(&mut w, &["2".into()], None, "中央", false, |_| Ok(())).unwrap();
    assert!(w.p().folders.iter().any(|p| p == "订单/北/明细"));
    commit(&mut w, &[], Some("订单/北"), "", false, |_| Ok(())).unwrap();
    assert!(w.p().folders.iter().any(|p| p == "订单"));
    assert!(w.p().folders.iter().any(|p| p == "北/明细"));
}

#[tokio::test]
async fn legacy_paths_accept_requests_without_merging_or_flattening_subtrees() {
    let mut w = example();
    let deep = ["层"; 32].join("/");
    let leaf = format!("{deep}/旧接口");
    w.projects[0]
        .folders
        .extend([deep.clone(), leaf.clone(), "订单//旧版".into()]);
    let reject = |_: &mut Work| -> Result<(), String> { panic!("不可保存无效操作") };
    assert!(commit(&mut w, &[], Some("订单"), &leaf, false, reject).is_err());
    assert!(
        commit(
            &mut w,
            &[],
            Some("订单"),
            &["层"; 31].join("/"),
            true,
            reject
        )
        .is_err()
    );
    assert!(commit(&mut w, &[], Some("订单//旧版"), "", false, reject).is_err());
    commit(&mut w, &["1".into()], None, &leaf, false, |_| Ok(())).unwrap();
    assert_eq!(w.p().requests[0].folder, leaf);
    commit(&mut w, &[], Some(&deep), "仓库", false, |_| Ok(())).unwrap();
    assert_eq!(w.p().requests[0].folder, leaf);
    assert!(w.p().folders.contains(&leaf));
}

#[tokio::test]
async fn stale_selections_cycles_collisions_and_active_runs_are_rejected_before_save() {
    let mut w = example();
    w.projects[0].folders.push("仓库/北/空".into());
    let before = w.p().clone();
    let reject = |_: &mut Work| -> Result<(), String> { panic!("不可保存无效操作") };
    for (source, target) in [
        ("订单", "订单"),
        ("订单", "订单/北/明细"),
        ("订单/北", "仓库"),
        ("订单/北", "订单"),
        ("订单/北", "不存在"),
        ("", "订单"),
        ("不存在", "仓库"),
    ] {
        assert!(commit(&mut w, &[], Some(source), target, false, reject).is_err());
    }
    let ids = ["1".into(), "不存在".into()];
    assert!(commit(&mut w, &ids, None, "仓库", false, reject).is_err());
    w.running = Some(CancellationToken::new());
    assert!(commit(&mut w, &ids[..1], None, "仓库", false, reject).is_err());
    w.running = None;
    w.tabs[0].running = Some(("发送中".into(), CancellationToken::new()));
    assert!(commit(&mut w, &ids[..1], None, "仓库", false, reject).is_err());
    assert_eq!(w.p(), &before);
    w.tabs[0].running = None;
    assert_eq!(
        commit(&mut w, &ids[..1], None, "", false, |_| Ok(())).unwrap(),
        (1, String::new())
    );
    assert!(w.tabs[0].request.folder.is_empty());
    assert!(w.p().requests[0].folder.is_empty());
}
