use super::*;
use apikit_core::{Vars, http, runner};
use tokio_util::sync::CancellationToken;
fn fixture() -> (tokio::runtime::Runtime, App) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let w = Work::new(rt.handle().clone(), None, true).unwrap();
    (rt, App::new(w))
}
fn snap(g: &mut Renderer, app: &mut App, name: &str) {
    g.invalidate();
    assert!(g.draw(|f| view::paint(f, &mut app.io, &mut app.work)));
    if let Some(folder) = std::env::var_os("APIKIT_SNAPSHOTS") {
        let i = g.image().unwrap();
        let mut rgba = vec![];
        i.write_rgba(&mut rgba);
        let path = std::path::Path::new(&folder).join(format!("{name}.png"));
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
}
#[test]
fn workspace_at_desktop_and_minimum_sizes() {
    let (rt, mut app) = fixture();
    let base = demo::start(rt.handle()).unwrap();
    app.work.projects[0].environments[0].vars[0].value = base;
    let project = &app.work.projects[0];
    let res = rt.block_on(http::execute(
        &app.work.tab().request,
        &project.values(),
        CancellationToken::new(),
    ));
    assert_eq!(res.status, 200);
    let report = rt.block_on(runner::run(
        project,
        &project.scenarios[0],
        &Vars::new(),
        CancellationToken::new(),
    ));
    assert!(report.passed);
    app.work.projects[0].reports.push(report);
    let mut g = Renderer::offscreen(1350., 810., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "start");
    assert!(app.io.hits.rect_of(&A::Send).is_some());
    app.work.t().response = Some(res);
    app.work.t().view = Default::default();
    snap(&mut g, &mut app, "main");
    app.act(A::Curl);
    app.work.entry="curl 'https://example.test/api/items?lang=zh' \\\n  -H 'Content-Type: application/json' \\\n  --data-raw '{\"sku\":\"A17\",\"qty\":2}'".into();
    snap(&mut g, &mut app, "curl");
    app.act(A::Dismiss);
    app.act(A::Environments);
    snap(&mut g, &mut app, "environment");
    app.act(A::Dismiss);
    app.act(A::Nav(1));
    snap(&mut g, &mut app, "scenario");
    app.act(A::Report(0));
    snap(&mut g, &mut app, "report");
    app.act(A::Nav(3));
    snap(&mut g, &mut app, "settings");
    app.act(A::Nav(0));
    g.resize_offscreen(980., 660., 1.);
    snap(&mut g, &mut app, "compact");
    assert!(app.io.hits.rect_of(&A::Send).is_some());
    for n in 0..10 {
        app.act(A::Page(n));
        snap(&mut g, &mut app, &format!("pane{n}"));
    }
}
#[test]
fn command_import_is_a_new_draft_and_ime_enter_does_not_send() {
    let (_, mut a) = fixture();
    a.act(A::Curl);
    a.work.entry = "curl 'https://example.test/a?x=a&x=b'".into();
    a.act(A::Confirm);
    assert_eq!(a.work.tabs.len(), 2);
    assert!(a.work.tab().dirty);
    assert_eq!(a.work.tab().query.len(), 2);
    // Import itself confirms the new draft with a toast. Isolate the keystroke.
    a.work.toast = None;
    a.io.focus = Some(Focus {
        field: F::Url,
        editor: editor::Editor::new("".into()),
        multi: false,
        secret: false,
        caret: (0., 0.),
    });
    a.io.focus.as_mut().unwrap().editor.preedit = "你好".into();
    a.modifiers = ModifiersState::SUPER | ModifiersState::CONTROL;
    a.key(Key::Named(NamedKey::Enter), None, false);
    assert!(a.work.toast.is_none());
    assert!(a.work.tab().running.is_none());
    a.act(A::Close(1));
    assert_eq!(a.work.modal, Some(Modal::Close(1)));
}
#[test]
fn late_response_does_not_replace_current_tab() {
    let (_, mut a) = fixture();
    a.work.t().running = Some(("new".into(), CancellationToken::new()));
    let t = a.work.tab();
    let ev = Event::Response(
        a.work.p().id.clone(),
        t.uid.clone(),
        "old".into(),
        Box::new(t.request.clone()),
        Default::default(),
    );
    a.work.event(ev).unwrap();
    assert!(a.work.tab().response.is_none());
    assert!(a.work.p().history.is_empty());
}
