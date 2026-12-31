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
    let public = apikit_core::codegen::public_vars(app.work.p());
    app.work.t().sent = Some(workbench::Tab::sent_snapshot(
        &app.work.tab().request,
        public,
    ));
    app.work.t().response = Some(res);
    app.work.t().view = Default::default();
    snap(&mut g, &mut app, "main");
    assert!(app.io.hits.rect_of(&A::CodeSent).is_some());
    assert!(app.io.hits.rect_of(&A::CodeDraft).is_some());
    app.act(A::Theme(theme::Mode::Dark));
    snap(&mut g, &mut app, "dark");
    app.act(A::CodeSent);
    assert!(app.work.modal.is_none());
    assert_eq!(app.work.tab().view.page, response::Page::Actual);
    app.act(A::Snippet(snippets::Action::Select(1)));
    snap(&mut g, &mut app, "code-dark");
    assert!(
        app.io
            .hits
            .rect_of(&A::Snippet(snippets::Action::Select(16)))
            .is_some()
    );
    app.act(A::Resp(response::Action::Details));
    snap(&mut g, &mut app, "actual-details");
    app.act(A::Resp(response::Action::Details));
    assert!(
        app.io
            .hits
            .rect_of(&A::Snippet(snippets::Action::Copy))
            .is_some()
    );
    app.key(Key::Named(NamedKey::Escape), None, false);
    assert!(app.work.modal.is_none());
    app.act(A::Theme(theme::Mode::Light));
    app.act(A::Snippet(snippets::Action::Select(0)));
    snap(&mut g, &mut app, "code-light");
    app.act(A::CodeDraft);
    app.act(A::Snippet(snippets::Action::Select(9)));
    snap(&mut g, &mut app, "code");
    app.act(A::CloseDraft);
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
    app.act(A::SettingsPage(3));
    snap(&mut g, &mut app, "appearance");
    app.act(A::Theme(theme::Mode::Dark));
    snap(&mut g, &mut app, "settings-dark");
    app.act(A::Theme(theme::Mode::System));
    app.act(A::Nav(0));
    g.resize_offscreen(980., 660., 1.);
    snap(&mut g, &mut app, "compact");
    app.act(A::CodeSent);
    snap(&mut g, &mut app, "code-compact");
    app.act(A::Snippet(snippets::Action::Select(11)));
    snap(&mut g, &mut app, "code-compact-ruby");
    assert!(
        app.io
            .hits
            .rect_of(&A::Snippet(snippets::Action::Select(11)))
            .is_some()
    );
    for i in 0..5 {
        app.act(A::Nav(3));
        app.act(A::SettingsPage(i));
        snap(&mut g, &mut app, &format!("settings-compact-{i}"));
    }
    app.act(A::Nav(0));
    app.act(A::Resp(response::Action::Tab(response::Page::Pretty)));
    snap(&mut g, &mut app, "compact-body");
    app.act(A::Dismiss);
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
        Box::new((t.request.clone(), Vars::new())),
        Default::default(),
    );
    a.work.event(ev).unwrap();
    assert!(a.work.tab().response.is_none());
    assert!(a.work.p().history.is_empty());
}

#[test]
fn sent_code_uses_original_environment_and_excludes_private_values() {
    use apikit_core::{Row, codegen};
    let (_rt, mut app) = fixture();
    let mut hidden = Row::new("account", "internal-value");
    hidden.secret = true;
    app.work.projects[0].environments[0].vars.push(hidden);
    app.work
        .t()
        .request
        .headers
        .push(Row::new("X-Account", "{{account}}"));
    let vars = codegen::public_vars(app.work.p());
    app.work.t().sent = Some(workbench::Tab::sent_snapshot(&app.work.tab().request, vars));
    app.work.projects[0].environments[0].vars[0].value = "https://changed.test".into();
    app.work.change(&F::Url, "{{baseUrl}}/new".into());
    app.modifiers = ModifiersState::SUPER | ModifiersState::CONTROL | ModifiersState::SHIFT;
    app.key(Key::Character("G".into()), None, false);
    assert!(app.work.modal.is_none());
    assert_eq!(app.work.tab().view.page, response::Page::Actual);
    for i in 0..codegen::CLIENTS.len() {
        app.act(A::Snippet(snippets::Action::Select(i)));
        let text = app.work.tab().sent.as_ref().unwrap().preview_text();
        assert!(
            text.contains("/items/42"),
            "{}",
            codegen::CLIENTS[i].language
        );
        assert!(!text.contains("changed.test") && !text.contains("internal-value"));
    }
    app.act(A::Dismiss);
    app.act(A::CodeDraft);
    let text = app.work.tab().draft.as_ref().unwrap().preview_text();
    assert!(text.contains("changed.test/new") && !text.contains("internal-value"));
    app.work.change(&F::Url, "{{baseUrl}}/draft/2".into());
    app.work.refresh_preview();
    assert!(
        app.work
            .tab()
            .draft
            .as_ref()
            .unwrap()
            .preview_text()
            .contains("changed.test/draft/2")
    );
    app.act(A::CloseDraft);
    assert!(app.work.tab().draft.is_none());
    assert!(
        app.work
            .tab()
            .sent
            .as_ref()
            .unwrap()
            .preview_text()
            .contains("/items/42")
    );
    assert!(app.work.tab().running.is_none());
}
#[test]
fn dialog_scroll_is_independent_of_settings() {
    let (_rt, mut app) = fixture();
    app.act(A::Nav(3));
    app.work.settings_y = 125.;
    app.act(A::RenameProject);
    app.wheel(0., 80.);
    app.act(A::Dismiss);
    assert_eq!(app.work.settings_y, 125.);
}

#[test]
fn motion_survives_rapid_navigation_and_can_be_disabled() {
    let (_rt, mut app) = fixture();
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.work.motion = true;
    for act in [
        A::Nav(0),
        A::Page(1),
        A::Panel,
        A::Panel,
        A::Nav(3),
        A::SettingsPage(3),
        A::Theme(theme::Mode::Dark),
        A::ToggleMotion,
    ] {
        app.act(act);
        g.invalidate();
        assert!(g.draw(|f| view::paint(f, &mut app.io, &mut app.work)));
    }
    assert!(app.io.motion.next.is_none());
    assert_eq!(app.work.theme, theme::Mode::Dark);
    assert!(
        app.io
            .hits
            .rect_of(&A::Theme(theme::Mode::System))
            .is_some()
    );
}

#[test]
fn actual_request_handles_missing_transport_and_keeps_the_editor_available() {
    let (_rt, mut app) = fixture();
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.work.t().sent = Some(workbench::Tab::sent_snapshot(
        &app.work.tab().request,
        Vars::new(),
    ));
    app.work.t().response = Some(apikit_core::Response {
        error: "请求未发送".into(),
        ..Default::default()
    });
    app.act(A::Resp(response::Action::Tab(response::Page::Actual)));
    app.act(A::Resp(response::Action::Details));
    snap(&mut g, &mut app, "actual-no-transport");
    for action in [
        A::Send,
        A::Resp(response::Action::Details),
        A::Snippet(snippets::Action::Select(0)),
    ] {
        let b = app.io.hits.rect_of(&action).unwrap();
        assert_eq!(
            app.io.hits.at(b.x + b.w / 2., b.y + b.h / 2.),
            Some(&action)
        );
    }
    assert!(
        app.io
            .hits
            .rect_of(&A::Snippet(snippets::Action::Copy))
            .is_none()
    );
    app.act(A::CodeDraft);
    snap(&mut g, &mut app, "inline-draft");
    assert!(app.work.modal.is_none());
    assert!(app.io.hits.rect_of(&A::Send).is_some());
    assert!(
        app.io
            .hits
            .rect_of(&A::Snippet(snippets::Action::Copy))
            .is_some()
    );
    app.key(Key::Named(NamedKey::ArrowRight), None, false);
    assert!(
        app.work
            .tab()
            .draft
            .as_ref()
            .unwrap()
            .preview_text()
            .contains("import requests")
    );
    app.act(A::CodeSent);
    assert!(app.work.tab().draft.is_none());
    assert!(
        app.work
            .tab()
            .sent
            .as_ref()
            .unwrap()
            .preview_text()
            .is_empty()
    );
}
