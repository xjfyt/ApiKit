use super::*;
use crate::{
    Renderer,
    tests::{fixture, snap},
    theme,
    workbench::Tab,
};
use apikit_core::{Request, Row};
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

#[test]
fn navigate_project_structure_without_executing_a_request_or_scenario() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let jump = |w: &mut Work, scope, text: &str| {
        apply(w, Action::Open).unwrap();
        apply(w, Action::Filter(scope)).unwrap();
        w.entry = text.into();
        apply(w, Action::Accept).unwrap();
        assert!(w.modal.is_none());
    };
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
    jump(w, Scope::Scenarios, "下单");
    assert_eq!((w.nav, w.auto.scene), (1, 0));
    assert!(w.running.is_none());
    jump(w, Scope::Requests, "获取物流状态");
    assert_eq!(w.nav, 0);
    assert_eq!(w.tab().request.id, saved.id);
    assert!(w.tab().running.is_none());
    assert!(catalog::COMMANDS.iter().all(|entry| matches!(
        entry.action,
        A::New
            | A::Curl
            | A::Environments
            | A::Nav(1 | 2)
            | A::NewFolder
            | A::Panel
            | A::NewProject
    )));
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
