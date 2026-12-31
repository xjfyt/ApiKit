use super::*;
use crate::{
    tests::{fixture, snap},
    theme::Mode,
};
use folio_render::Renderer;

fn apply(w: &mut Work, a: Action) -> Result<(), String> {
    super::apply(w, a, Rect::default())
}

#[test]
fn desktop_mock_round_trip_uses_a_clean_local_draft_and_stops_on_restore() {
    let (rt, mut app) = fixture();
    let mut g = Renderer::offscreen(1350., 822., 1., WHITE, None, None).unwrap();
    app.work.motion = false;
    app.act(A::Nav(PAGE));
    let index = |label: &str| {
        app.work
            .mock
            .sources
            .iter()
            .position(|s| s.name == label)
            .unwrap()
    };
    let product = index("商品详情");
    let order = index("创建订单");
    assert!(!app.work.mock.active());
    app.act(A::Mock(Action::Include(product)));
    app.act(A::Mock(Action::Include(order)));
    app.act(A::Mock(Action::Code(201)));
    app.act(A::Mock(Action::Delay(100)));
    assert_eq!(app.work.mock.selected.len(), 2);
    snap(&mut g, &mut app, "mock-setup");
    assert!(app.io.hits.rect_of(&A::Mock(Action::Start)).is_some());
    app.work.filter = "商品".into();
    app.act(A::Mock(Action::Start));
    let origin = app.work.mock.service.as_ref().unwrap().origin().to_owned();
    assert!(app.work.filter.is_empty());
    assert!(app.work.mock.serves(&format!("{origin}/orders")));
    assert!(!app.work.mock.serves(&format!("{origin}0/orders")));
    assert!(apply(&mut app.work, Action::Code(500)).is_err());
    app.act(A::Mock(Action::Draft));
    assert_eq!(app.work.nav, 0);
    let draft = &app.work.tab().request;
    assert!(draft.quick && app.work.tab().dirty && !draft.follow);
    assert_eq!(draft.auth_kind, "none");
    assert!(draft.headers.is_empty() && draft.body.is_empty());
    assert_eq!(draft.method, "POST");
    assert_eq!(draft.url, format!("{origin}/orders"));
    assert_eq!(app.work.mock.service.as_ref().unwrap().total(), 0);
    let expected = &app.work.mock.current().unwrap().route.body;
    let response = rt.block_on(apikit_core::http::execute(
        draft,
        &Default::default(),
        tokio_util::sync::CancellationToken::new(),
    ));
    assert_eq!(response.status, 201);
    assert_eq!(&response.body, expected);
    rt.block_on(async {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for (path, code) in [
            ("/items/42?filter=private", 200),
            ("/unlisted", 404),
            ("/orders", 405),
        ] {
            let r = client.get(format!("{origin}{path}")).send().await.unwrap();
            assert_eq!(r.status(), code);
        }
    });
    app.work.toast = None;
    app.act(A::Nav(PAGE));
    snap(&mut g, &mut app, "mock-running");
    app.act(A::Mock(Action::Activity(true)));
    let service = app.work.mock.service.as_ref().unwrap();
    assert_eq!(service.total(), 4);
    assert_eq!(service.recent()[2].path, "/items/42");
    assert_eq!(service.recent()[1].path, "");
    let id = service.recent()[2].id.clone();
    app.act(A::Theme(Mode::Dark));
    app.work.toast = None;
    snap(&mut g, &mut app, "mock-activity");
    assert!(
        app.io
            .hits
            .rect_of(&A::Mock(Action::Inspect(id.clone())))
            .is_some()
    );
    app.act(A::Mock(Action::Inspect(id)));
    assert_eq!(app.work.mock.current, product);
    g.resize_offscreen(980., 660., 1.);
    snap(&mut g, &mut app, "mock-compact-dark");
    app.act(A::Mock(Action::Clear));
    let service = app.work.mock.service.as_ref().unwrap();
    assert_eq!(service.total(), 4);
    assert!(service.recent().is_empty());
    app.work.restore();
    assert!(!app.work.mock.active());
    assert!(app.work.mock.selected.is_empty());
}

#[test]
fn filtered_view_rechecks_saved_examples_and_never_restarts_a_service() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let index = w
        .p()
        .requests
        .iter()
        .position(|r| r.name == "商品详情")
        .unwrap();
    w.command(A::Open(index), Rect::default()).unwrap();
    w.t().dirty = true;
    assert!(apply(w, Action::FromTab).is_err());
    w.t().dirty = false;
    apply(w, Action::FromTab).unwrap();
    assert_eq!(w.nav, PAGE);
    let product = w.mock.current;
    let id = w.mock.source().unwrap().id.clone();
    apply(w, Action::Include(product)).unwrap();
    apply(w, Action::SelectedOnly).unwrap();
    w.mock.search("gEt");
    assert_eq!(w.mock.results, [product]);
    w.mock.search("POST");
    assert!(w.mock.results.is_empty());
    apply(w, Action::Start).unwrap();
    let old = w.mock.current().unwrap().route.body.clone();
    w.projects[w.project].requests[index].example = "{}".into();
    enter(w);
    assert_eq!(w.mock.current().unwrap().route.body, old);
    apply(w, Action::Stop).unwrap();
    assert!(!w.mock.active());
    assert!(!w.mock.selected.contains_key(&id));
    assert_eq!(w.mock.current().unwrap().route.body, "{}");
    apply(w, Action::Design).unwrap();
    assert_eq!(w.tab().request.id, id);
    assert_eq!(w.tab().page, 8);
}

#[test]
fn changing_delay_selects_the_route_and_removing_the_last_item_restores_all_rows() {
    let (_rt, mut app) = fixture();
    app.act(A::Nav(PAGE));
    app.act(A::Mock(Action::ChooseDelay));
    let w = &mut app.work;
    assert!(
        w.popup
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(_, a)| *a == A::Mock(Action::Delay(250)))
    );
    apply(w, Action::Delay(250)).unwrap();
    apply(w, Action::SelectedOnly).unwrap();
    w.mock.search("");
    assert_eq!(w.mock.results.len(), 1);
    let i = w.mock.current;
    apply(w, Action::Include(i)).unwrap();
    w.mock.search("");
    assert!(!w.mock.selected_only);
    assert_eq!(w.mock.results.len(), w.mock.sources.len());
    assert_eq!(w.mock.current().unwrap().route.delay_ms, 250);
    assert!(!w.mock.active());
}
