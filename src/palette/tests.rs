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
