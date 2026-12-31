use super::*;
use crate::{
    Renderer,
    tests::{fixture, snap},
    theme,
    workbench::Tab,
};
use apikit_core::{Dataset, Module, ProjectDoc, Report, Request, Row};
use winit::keyboard::{Key, ModifiersState};

#[test]
fn imported_url_titles_and_large_pastes_are_bounded() {
    for text in [
        "GET https://user:private@host/v1?key=private",
        "/api/download?file=private",
        "API sk-private",
        "Authorization: Basic private",
        "Bearer private",
        "foo?private",
    ] {
        assert!(!catalog::label(text).contains("private"));
    }
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    apply(w, Action::Open).unwrap();
    w.entry = format!("curl {}", " ".repeat(3000));
    apply(w, Action::Accept).unwrap();
    assert_eq!(w.modal, Some(Modal::Palette));
    assert!(w.palette.query.is_none());
    apply(w, Action::Clear).unwrap();
    assert!(navigate(w, NamedKey::ArrowUp));
    assert_eq!(w.palette.selected + 1, w.palette.results.len());
    assert!(navigate(w, NamedKey::ArrowDown));
    assert_eq!(w.palette.selected, 0);
    w.entry = "curl".into();
    w.palette.update(&w.entry);
    apply(w, Action::Pick(0)).unwrap();
    assert_eq!(w.modal, Some(Modal::Curl));
}

#[test]
fn includes_current_drafts_once_without_indexing_payloads_or_credentials() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let req = Request {
        name: "库存明细".into(),
        method: "POST".into(),
        folder: "商品/数据".into(),
        url: "https://user:private@example.org/v1/detail?key=private#private".into(),
        headers: vec![Row::new("Authorization", "Bearer private")],
        body: "private".into(),
        description: "private".into(),
        auth_value: "private".into(),
        ..Request::new()
    };
    w.projects[0].requests.push(req.clone());
    let mut tab = Tab::new(req);
    tab.dirty = true;
    tab.request.name.push_str("草稿");
    w.tabs.push(tab);
    let mut media = Tab::new(Request::new());
    media.request.url = "https://example.org/private".into();
    media.media_link = true;
    w.tabs.push(media);
    let mut other = w.p().clone();
    other.requests[0].name = "private".into();
    w.projects.push(other);

    apply(w, Action::Open).unwrap();
    w.palette.update("private");
    assert!(w.palette.results.is_empty());
    apply(w, Action::Filter(Scope::Requests)).unwrap();
    w.palette.update("库存明细");
    assert_eq!(w.palette.results.len(), 1);
    w.entry = "post 商品 草稿 /V1/detail".into();
    apply(w, Action::Pick(0)).unwrap(); // A stale click cannot replace a draft.
    assert_eq!(w.modal, Some(Modal::Palette));
    let count = w.tabs.len();
    apply(w, Action::Accept).unwrap();
    assert_eq!(w.tabs.len(), count);
    assert_eq!(w.tab().request.name, "库存明细草稿");
    assert!(w.tab().dirty);
    assert!(w.tab().running.is_none());
    assert!(w.palette.catalog.is_empty());
}

fn jump(w: &mut Work, scope: Scope, text: &str) {
    apply(w, Action::Open).unwrap();
    apply(w, Action::Filter(scope)).unwrap();
    w.entry = text.into();
    apply(w, Action::Accept).unwrap();
    assert!(w.modal.is_none());
}

#[test]
fn navigate_project_structure_without_executing_a_request_or_scenario() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let mut saved = Request::new();
    saved.name = "获取物流状态".into();
    saved.folder = "订单/交付/在途".into();
    w.projects[0].requests.push(saved.clone());
    w.hidden = true;
    w.folded.insert("订单".into());
    w.filter = "unrelated".into();
    jump(w, Scope::Folders, "交付");
    assert!(!w.hidden && w.filter.is_empty() && !w.folded.contains("订单"));
    jump(w, Scope::Settings, "主题");
    assert_eq!((w.nav, w.settings_page), (3, 3));
    w.projects[0].scenarios[0].name = "完整下单流程".into();
    jump(w, Scope::Tests, "下单");
    assert_eq!((w.nav, w.auto.scene), (1, 0));
    assert!(w.running.is_none());
    jump(w, Scope::Requests, "获取物流状态");
    assert_eq!(w.nav, 0);
    assert_eq!(w.tab().request.id, saved.id);
    assert!(w.tab().running.is_none());
    assert!(commands::COMMANDS.iter().all(|entry| matches!(
        entry.action,
        A::Library(library::Action::Quick | library::Action::NewRequest(_))
            | A::Resource(Resource::NewModule | Resource::NewDoc | Resource::NewModel)
            | A::OpenRealtime(_)
            | A::OpenProtocol(_)
            | A::OpenSuites
            | A::NewScene
            | A::Curl
            | A::Environments
            | A::Nav(1..=5)
            | A::SettingsPage(3)
            | A::NewFolder
            | A::Panel
            | A::NewProject
    )));
}

#[test]
fn search_uses_module_and_folder_together_and_separates_quick_requests() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let p = &mut w.projects[0];
    p.modules.push(Module {
        id: "north".into(),
        name: "北仓".into(),
        folders: vec!["盘点/明细".into()],
        ..Default::default()
    });
    p.folders.push("盘点/明细".into());
    p.requests.push(Request {
        module_id: "north".into(),
        folder: "盘点/明细".into(),
        name: "抽样".into(),
        ..Request::new()
    });
    let quick = Request {
        module_id: "north".into(),
        quick: true,
        name: "抽样".into(),
        ..Request::new()
    };
    p.requests.push(quick.clone());
    w.hidden = true;
    jump(w, Scope::Folders, "北仓 明细");
    assert!(!w.hidden);
    assert_eq!(w.library.module_id, "north");
    jump(w, Scope::Modules, "默认");
    assert!(w.library.module_id.is_empty());
    jump(w, Scope::Requests, "北仓 抽样");
    assert!(!w.tab().request.quick);
    assert_eq!(w.library.module_id, "north");
    jump(w, Scope::Modules, "默认");
    jump(w, Scope::Tabs, "北仓 抽样");
    assert_eq!(w.library.module_id, "north");
    jump(w, Scope::Quick, "北仓 抽样");
    assert_eq!(w.tab().request.id, quick.id);
    assert!(w.tab().running.is_none());
    jump(w, Scope::Commands, "新建 HTTP 接口");
    assert!(!w.tab().request.quick);
    jump(w, Scope::Commands, "新建快捷请求");
    assert!(w.tab().request.quick);
}

#[test]
fn resource_search_opens_previews_and_never_indexes_payloads_or_sibling_resources() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let p = &mut w.projects[0];
    p.modules.push(Module {
        id: "north".into(),
        name: "北仓".into(),
        description: "hidden-value".into(),
        ..Default::default()
    });
    p.documents.push(ProjectDoc {
        id: "doc".into(),
        name: "交接手册".into(),
        module_id: "north".into(),
        body: "hidden-value".into(),
    });
    p.models.insert(
        "Shipment".into(),
        serde_json::json!({"description":"hidden-value"}),
    );
    p.model_modules.insert("Shipment".into(), "north".into());
    p.datasets.push(Dataset {
        id: "parcel".into(),
        name: "发货清单".into(),
        rows: vec![[("id".into(), "hidden-value".into())].into()],
    });
    let dataset = p.datasets.len() - 1;
    let mut other = p.clone();
    other.name = "南仓联调".into();
    other.id = "other".into();
    other.documents[0].name = "hidden-value".into();
    w.projects.push(other);
    apply(w, Action::Open).unwrap();
    w.palette.update("hidden-value");
    assert!(w.palette.results.is_empty());
    w.palette.update("南仓联调");
    assert_eq!(w.palette.results.len(), 1);
    let hit = w.palette.results[0].1;
    assert!(matches!(&w.palette.catalog[hit].target,Target::Project(id) if id=="other"));
    w.dismiss();
    jump(w, Scope::Documents, "北仓 交接");
    assert_eq!(w.nav, 4);
    assert_eq!(w.library.module_id, "north");
    jump(w, Scope::Modules, "默认");
    jump(w, Scope::Models, "北仓 shipment");
    assert_eq!(w.nav, 4);
    assert_eq!(w.library.module_id, "north");
    jump(w, Scope::Tests, "发货清单");
    assert_eq!((w.nav, w.auto.page, w.auto.dataset), (1, 3, dataset));
    assert!(!w.scene_dirty && w.running.is_none());
    jump(w, Scope::Commands, "主窗口");
    assert_eq!(w.nav, 5);
    jump(w, Scope::Settings, "cloud");
    assert_eq!((w.nav, w.settings_page), (3, 6));
}

#[test]
fn endpoint_documentation_uses_the_saved_version_and_does_not_duplicate_regular_results() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let original = w.tab().request.id.clone();
    let saved = w.projects[0]
        .requests
        .iter_mut()
        .find(|r| r.id == original)
        .unwrap();
    saved.name = "已存货单".into();
    saved.quick = false;
    w.t().request.name = "草稿货单".into();
    w.t().dirty = true;
    w.projects[0].requests.push(Request {
        name: "快捷货单".into(),
        quick: true,
        ..Request::new()
    });
    apply(w, Action::Open).unwrap();
    for expected in [1, 2, 1] {
        let filter = if expected == 1 {
            Scope::Documents
        } else {
            Scope::All
        };
        apply(w, Action::Filter(filter)).unwrap();
        w.palette.update("货单");
        assert_eq!(w.palette.results.len(), expected);
    }
    w.entry = "已存货单".into();
    apply(w, Action::Accept).unwrap();
    assert_eq!(w.nav, 4);
    assert_eq!(w.tab().request.name, "草稿货单");
    assert!(w.tab().dirty && w.tab().running.is_none());
}

#[test]
fn report_search_keeps_its_target_when_a_run_finishes() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let report = |id: &str| Report {
        id: id.into(),
        name: "结算校验".into(),
        ..Default::default()
    };
    w.projects[0].reports = vec![report("previous")];
    apply(w, Action::Open).unwrap();
    w.projects[0].reports.insert(0, report("latest"));
    w.entry = "结算校验 报告".into();
    apply(w, Action::Accept).unwrap();
    assert_eq!((w.nav, w.auto.page, w.auto.report), (1, 2, 1));
    assert!(w.running.is_none());
}

#[test]
fn keyboard_pointer_and_ime_share_a_visible_selection() {
    let (_rt, mut app) = fixture();
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.modifiers = ModifiersState::SUPER | ModifiersState::CONTROL;
    app.key(Key::Character("k".into()), Some("k"), false);
    app.modifiers = ModifiersState::empty();
    snap(&mut g, &mut app, "palette");
    assert_eq!(app.io.focus.as_ref().unwrap().field, F::Dialog);
    assert_eq!(app.io.hits.at(6., 6.), Some(&A::Dismiss));
    let row = app.io.hits.rect_of(&A::Palette(Action::Pick(2))).unwrap();
    app.moved(row.x + 20., row.y + 15.);
    snap(&mut g, &mut app, "palette-hover");
    assert_eq!(app.work.palette.selected, 2);
    app.key(Key::Named(NamedKey::ArrowDown), None, false);
    snap(&mut g, &mut app, "palette-key");
    assert_eq!(app.work.palette.selected, 3);
    app.wheel(0., 427.);
    snap(&mut g, &mut app, "palette-scroll");
    assert!(app.work.palette.selected > 3);
    app.key(Key::Named(NamedKey::PageUp), None, false);
    assert!(app.work.palette.selected <= 3);
    app.key(Key::Character("不存在".into()), Some("不存在"), false);
    app.key(Key::Named(NamedKey::Enter), None, false);
    assert_eq!(app.work.modal, Some(Modal::Palette));
    snap(&mut g, &mut app, "palette-empty");
    assert!(app.io.hits.rect_of(&A::Palette(Action::Pick(0))).is_none());
    app.act(A::Palette(Action::Clear));
    app.act(A::Palette(Action::Filter(Scope::Commands)));
    app.work.theme = theme::Mode::Dark;
    g.resize_offscreen(980., 660., 2.);
    snap(&mut g, &mut app, "palette-dark");
    app.key(Key::Character("curl".into()), Some("curl"), false);
    app.io.focus.as_mut().unwrap().editor.preedit = "中".into();
    app.key(Key::Named(NamedKey::Enter), None, false);
    assert_eq!(app.work.modal, Some(Modal::Palette));
    app.io.focus.as_mut().unwrap().editor.preedit.clear();
    app.key(Key::Named(NamedKey::Enter), None, false);
    assert_eq!(app.work.modal, Some(Modal::Curl));
    assert!(matches!(app.io.pending, Some((F::Dialog, _))));
    assert!(app.work.entry.is_empty());
    app.key(Key::Named(NamedKey::Escape), None, false);
    app.act(A::Palette(Action::Open));
    app.key(Key::Named(NamedKey::Escape), None, false);
    assert!(app.work.modal.is_none() && app.work.palette.catalog.is_empty());
}

#[test]
fn protocol_and_suite_search_open_editors_without_executing_or_mutating_tabs() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let active = w.tab().uid.clone();
    let count = w.tabs.len();
    for name in ["WebSocket", "Socket.IO", "GraphQL", "MCP"] {
        jump(w, Scope::Commands, name);
        let realtime = name.contains("Socket");
        assert_eq!(w.realtime.open, realtime);
        assert_eq!(w.protocol.open, !realtime);
        assert!(!w.realtime.active());
        assert_eq!(w.tab().uid, active);
        assert_eq!(w.tabs.len(), count);
    }
    jump(w, Scope::Commands, "测试套件");
    assert_eq!(w.nav, 1);
    assert!(w.suites.open);
    let suite = apikit_core::Suite {
        id: "orders".into(),
        name: "跨仓订单回归".into(),
        ..Default::default()
    };
    w.projects[w.project].suites.push(suite);
    let index = w.p().suites.len() - 1;
    jump(w, Scope::Tests, "跨仓订单");
    assert_eq!(w.suites.selected, index);
    assert!(w.suites.open);
    assert!(w.running.is_none() && w.schedule.is_none() && !w.scene_dirty);
}
