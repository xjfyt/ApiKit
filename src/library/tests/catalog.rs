use super::*;
use crate::resources::Action as Resource;
use apikit_core::{Module, ProjectDoc};

fn populate(p: &mut Project) {
    p.modules = vec![Module {
        id: "catalog".into(),
        name: "商品中心".into(),
        folders: vec!["商品".into(), "库存".into()],
        ..Default::default()
    }];
    p.documents = vec![
        ProjectDoc {
            id: "local".into(),
            name: "服务总览".into(),
            ..Default::default()
        },
        ProjectDoc {
            id: "manual".into(),
            module_id: "catalog".into(),
            name: "接入说明".into(),
            body: "参数约定".into(),
        },
    ];
    p.models
        .insert("Product".into(), serde_json::json!({"type":"object"}));
    p.models
        .insert("Order".into(), serde_json::json!({"type":"object"}));
    p.model_modules.insert("Product".into(), "catalog".into());
    for (name, method, folder, quick) in [
        ("获取商品详情", "GET", "商品", false),
        ("创建商品", "POST", "商品", false),
        ("查询库存", "GET", "库存", false),
        ("调试库存同步", "POST", "", true),
    ] {
        p.requests.push(Request {
            name: name.into(),
            method: method.into(),
            folder: folder.into(),
            quick,
            module_id: "catalog".into(),
            ..Request::new()
        });
    }
}

#[test]
fn scope_tracks_ids_through_search_and_module_filtering() {
    let mut project = Project::default();
    populate(&mut project);
    let mut tree = Tree::default();
    let mut folded = HashSet::new();
    tree.update(&project, "", &folded, "", &Scope::All);
    assert_eq!(tree.models, ["Order"]);
    assert_eq!(tree.docs, [0]);
    assert!(tree.order.is_empty());
    tree.update(&project, "", &folded, "catalog", &Scope::All);
    assert_eq!(tree.models, ["Product"]);
    assert_eq!(tree.docs, [1]);
    assert_eq!(tree.order, [0, 1, 2, 3]);
    assert_eq!(tree.count(Section::Interfaces), 3);
    assert_eq!(tree.count(Section::Quick), 1);
    assert_eq!(tree.folders["库存"].range, 2..3);
    assert!(tree.rows.iter().any(|row| row.kind == Kind::Document(1)));
    folded.insert(Section::Interfaces.key().into());
    tree.update(&project, "", &folded, "catalog", &Scope::All);
    assert_eq!(tree.order, [3]);
    tree.update(
        &project,
        "",
        &folded,
        "catalog",
        &Scope::Method("POST".into()),
    );
    assert_eq!(tree.order, [1, 3]);
    assert!(tree.docs.is_empty() && tree.models.is_empty());
    tree.update(
        &project,
        "库存",
        &folded,
        "catalog",
        &Scope::Section(Section::Quick),
    );
    assert_eq!(tree.results, [3]);
    assert_eq!(tree.rows.len(), 2);
    tree.update(&project, "接入", &folded, "catalog", &Scope::All);
    assert_eq!(tree.rows.len(), 2);
    assert_eq!(tree.docs, [1]);
    tree.update(&project, "参数约定", &folded, "catalog", &Scope::All);
    assert!(
        tree.rows.is_empty(),
        "document bodies should not be indexed"
    );
    tree.update(&project, "", &folded, "catalog", &Scope::All);
    assert_eq!(tree.order, [3]);
}

#[test]
fn module_selection_clears_batch_and_routes_create_actions() {
    let (_rt, mut w) = fixture();
    populate(&mut w.projects[w.project]);
    picked(&mut w, 0, false).unwrap();
    w.filter = "商品".into();
    select_module(&mut w, "catalog");
    assert!(w.filter.is_empty() && w.library.checked.is_empty() && !w.library.batch);
    w.reveal_tab = true;
    super::super::catalog::follow_tab(&mut w);
    assert_eq!(w.library.module_id, "catalog");
    w.command(act(Action::Create), Rect::default()).unwrap();
    assert_eq!(w.modal, Some(Modal::Create));
    w.command(act(Action::NewRequest("商品".into())), Rect::default())
        .unwrap();
    assert!(w.modal.is_none());
    assert_eq!(w.tab().request.module_id, "catalog");
    assert_eq!(w.tab().request.folder, "商品");
    assert!(!w.tab().request.quick);
    w.command(act(Action::Quick), Rect::default()).unwrap();
    assert!(w.tab().request.quick);
    assert_eq!(w.tab().request.module_id, "catalog");
    w.command(A::Tab(0), Rect::default()).unwrap();
    super::super::catalog::follow_tab(&mut w);
    assert!(w.library.module_id.is_empty());
    w.command(act(Action::Create), Rect::default()).unwrap();
    w.command(act(Action::Add(Create::Markdown)), Rect::default())
        .unwrap();
    assert_eq!(w.modal, Some(Modal::Resource));
    w.command(A::Dismiss, Rect::default()).unwrap();
    w.command(act(Action::Create), Rect::default()).unwrap();
    w.command(act(Action::Add(Create::Curl)), Rect::default())
        .unwrap();
    assert_eq!(w.modal, Some(Modal::Curl));
}

#[test]
fn sidebar_and_creation_sheet_route_only_visible_controls() {
    use crate::{
        tests::{fixture, snap},
        theme,
    };
    use folio_render::Renderer;
    let (_rt, mut app) = fixture();
    populate(&mut app.work.projects[0]);
    let index = app.work.p().requests.len() - 4;
    let request = &mut app.work.projects[0].requests[index];
    request.url = "{{baseUrl}}/items/42?lang=zh&stock=1".into();
    request.example = serde_json::to_string_pretty(&serde_json::json!({
        "id":42,"name":"雾蓝方格笔记本","stock":18,
        "priceCents":1290,"active":true,
    }))
    .unwrap();
    app.act(A::Open(index));
    for (width, height, mode, name) in [
        (1350., 830., theme::Mode::Light, "catalog"),
        (980., 660., theme::Mode::Dark, "catalog-dark"),
    ] {
        app.work.theme = mode;
        let mut g = Renderer::offscreen(width, height, 1., WHITE, None, None).unwrap();
        snap(&mut g, &mut app, name);
        let hit = &app.io.hits;
        assert!(hit.rect_of(&act(Action::Modules)).is_some());
        assert!(hit.rect_of(&act(Action::Filters)).is_some());
        assert!(
            hit.rect_of(&A::Resource(Resource::EditDoc("manual".into())))
                .is_some()
        );
        assert!(
            hit.rect_of(&A::Resource(Resource::EditModel("Product".into())))
                .is_some()
        );
        assert!(
            hit.rect_of(&A::Resource(Resource::EditModel("Order".into())))
                .is_none()
        );
        app.act(act(Action::Create));
        snap(&mut g, &mut app, &format!("{name}-create"));
        let hit = &app.io.hits;
        let pos = hit.rect_of(&act(Action::Create)).unwrap();
        assert_eq!(hit.at(pos.x + 3., pos.y + 3.), Some(&A::Dismiss));
        for a in [
            Action::Quick,
            Action::NewRequest(String::new()),
            Action::Add(Create::Folder),
            Action::Add(Create::Model),
            Action::Add(Create::Markdown),
            Action::Add(Create::Module),
            Action::Add(Create::Import),
            Action::Add(Create::Curl),
        ] {
            let button = act(a);
            let pos = hit.rect_of(&button).unwrap();
            assert_eq!(hit.at(pos.x + 5., pos.y + 5.), Some(&button));
            assert!(pos.right() <= width && pos.bottom() <= height);
        }
        for button in [
            A::OpenRealtime(false),
            A::OpenRealtime(true),
            A::OpenProtocol(false),
            A::OpenProtocol(true),
        ] {
            let pos = hit.rect_of(&button).unwrap();
            assert!(
                pos.w >= 140. && pos.h >= 34. && pos.right() <= width && pos.bottom() <= height
            );
            assert_eq!(hit.at(pos.x + 2., pos.y + 2.), Some(&button));
            assert_eq!(hit.at(pos.right() - 2., pos.bottom() - 2.), Some(&button));
        }
        app.act(A::Dismiss);
    }
}

#[test]
fn compact_context_menu_keeps_saved_targets_visible_and_distinct_from_active_tab() {
    use crate::{
        tabs,
        tests::{fixture, snap},
    };
    use folio_render::Renderer;
    let (_rt, mut app) = fixture();
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    let first = app.work.tab().request.id.clone();
    app.act(A::Open(1));
    let other = app.work.tab().uid.clone();
    let single = act(Action::SingleCase(first.clone()));
    let docs = act(Action::Read(Page::Endpoint(first.clone())));
    let A::Select(actions) = tabs::menu(&app.work, 0).unwrap() else {
        panic!()
    };
    assert!(
        !actions
            .iter()
            .any(|(_, a)| matches!(a, A::CopyCurl | A::CodeDraft | A::SaveAs))
    );
    let A::Select(active) = tabs::menu(&app.work, 1).unwrap() else {
        panic!()
    };
    assert!(active.iter().any(|(_, a)| *a == A::CopyCurl));
    assert!(active.iter().any(|(_, a)| *a == A::CodeDraft));
    app.dispatch(A::Select(actions), r(967., 650., 1., 1.));
    snap(&mut g, &mut app, "catalog-tab-context");
    for action in [&single, &docs] {
        let b = app.io.hits.rect_of(action).unwrap();
        assert!(b.right() < 980. && b.bottom() < 660.);
        assert_eq!(app.io.hits.at(b.x + 6., b.y + 5.), Some(action));
    }
    app.act(docs);
    assert_eq!(app.work.nav, 4);
    assert_eq!(app.work.tab().uid, other);
    app.act(A::Nav(0));
    app.act(single);
    assert_eq!(app.work.nav, 1);
    assert_eq!(app.work.p().scenarios[app.work.auto.scene].steps, [first]);
    assert!(app.work.running.is_none() && app.work.scene_dirty);
}

#[test]
fn context_subcommands_validate_ids_before_changing_views() {
    let (_rt, mut w) = fixture();
    let id = w.p().requests[0].id.clone();
    let actions = menu(&w, Source::One(id.clone()));
    let doc = act(Action::Read(Page::Endpoint(id.clone())));
    let case = act(Action::SingleCase(id));
    assert!(actions.iter().any(|(_, a)| a == &doc));
    assert!(actions.iter().any(|(_, a)| a == &case));
    w.projects[w.project].requests[0].quick = true;
    for action in [doc, case] {
        assert!(w.command(action, Rect::default()).is_err());
        assert_eq!(w.nav, 0);
    }
}

#[test]
fn landing_keeps_the_selected_module_and_separate_collapse_state() {
    let (_rt, mut w) = fixture();
    populate(&mut w.projects[w.project]);
    w.folded.insert("订单".into());
    w.folded.insert("\0test-false-automation-场景用例".into());
    w.landing = true;
    w.reveal_tab = true;
    select_module(&mut w, "catalog");
    assert!(!w.folded.contains("订单"));
    assert!(w.folded.contains("\0test-false-automation-场景用例"));
    w.folded.insert("商品".into());
    let scope = Scope::Section(Section::Models);
    apply(&mut w, Action::Filter(scope.clone()), Rect::default()).unwrap();
    super::super::catalog::follow_tab(&mut w);
    assert_eq!(w.library.scope, scope);
    select_module(&mut w, "");
    assert!(w.folded.contains("订单"));
    assert!(!w.folded.contains("商品"));
    select_module(&mut w, "catalog");
    assert!(w.folded.contains("商品"));
    apply(&mut w, Action::NewRequest(String::new()), Rect::default()).unwrap();
    assert!(!w.landing && !w.tab().request.quick);
    assert_eq!(w.tabs.len(), 1);
    assert_eq!(w.tab().request.module_id, "catalog");
}

#[test]
fn method_and_path_filters_compose_without_exposing_other_modules() {
    let (_rt, mut w) = fixture();
    let p = &mut w.projects[w.project];
    let first = p.requests.len();
    populate(p);
    p.requests[first].folder = "客户/华东".into();
    p.requests[first + 1].folder = "客户/华南".into();
    p.requests[0].folder = "客户/华东".into();
    p.requests[0].method = "GET".into();
    select_module(&mut w, "catalog");
    w.filter = "客户".into();
    w.library.scope = Scope::Method("GET".into());
    let io = render(&mut w, 240., 280., false, "combined-filter");
    assert_eq!(w.library.tree.results, [first]);
    assert!(io.hits.rect_of(&A::Open(first)).is_some());
    assert!(io.hits.rect_of(&A::Open(first + 1)).is_none());
    assert!(picked(&mut w, 0, false).is_err());
    assert!(!w.library.batch);
}
