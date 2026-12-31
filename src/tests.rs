use super::*;
use apikit_core::{Vars, http, runner};
use tokio_util::sync::CancellationToken;
pub(crate) fn fixture() -> (tokio::runtime::Runtime, App) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let w = Work::new(rt.handle().clone(), None, true).unwrap();
    (rt, App::new(w))
}
pub(crate) fn snap(g: &mut Renderer, app: &mut App, name: &str) {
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
    for i in 0..6 {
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
        Box::new((t.request.clone(), Vars::new(), Default::default())),
        Default::default(),
    );
    a.work.event(ev).unwrap();
    assert!(a.work.tab().response.is_none());
    assert!(a.work.p().history.is_empty());
}

#[test]
fn draft_code_preserves_public_order_fields_when_the_request_model_is_linked() {
    let (_rt, mut app) = fixture();
    app.act(A::Open(3));
    let t = app.work.t();
    t.request.body = r#"{"itemId":42,"qty":2,"memo":"internal-only"}"#.into();
    app.work.projects[0].models.get_mut("下单参数").unwrap()["properties"]["memo"] =
        serde_json::json!({"type":"string", "writeOnly":true});
    app.act(A::CodeDraft);
    let text = app.work.tab().draft.as_ref().unwrap().preview_text();
    assert!(text.contains("itemId") && text.contains("qty"), "{text}");
    assert!(!text.contains("internal-only"));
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

#[test]
fn streaming_workspace_renders_models_timings_and_keeps_the_selected_view() {
    use response::{Action, Page, Section};
    use std::sync::Mutex;
    let (rt, mut app) = fixture();
    let base = demo::start(rt.handle()).unwrap();
    app.work.projects[0].environments[0].vars[0].value = base;
    let index = app
        .work
        .p()
        .requests
        .iter()
        .position(|req| req.id == "apikit-demo-model-Responses-true")
        .unwrap();
    app.act(A::Open(index));
    app.act(A::Page(1));
    let t = app.work.t();
    t.view.begin(None, false);
    t.running = Some(("live".into(), CancellationToken::new()));
    let uid = t.uid.clone();
    let mut g = Renderer::offscreen(1350., 850., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "model-wait");
    let frames = Mutex::new(None);
    let response = rt.block_on(http::execute_live(
        &app.work.tab().request,
        &app.work.p().values(),
        CancellationToken::new(),
        Default::default(),
        |frame| {
            if frame
                .llm
                .as_ref()
                .is_some_and(|m| m.text.contains("45.80") && !m.text.contains("下单前"))
            {
                *frames.lock().unwrap() = Some(response::Received::prepare(frame, None));
            }
        },
    ));
    let slot = Arc::new(frames);
    assert!(slot.lock().unwrap().is_some());
    app.work
        .event(Event::Progress(
            uid.clone(),
            "obsolete".into(),
            slot.clone(),
        ))
        .unwrap();
    assert!(app.work.tab().response.is_none());
    app.work
        .event(Event::Progress(uid.clone(), "live".into(), slot.clone()))
        .unwrap();
    assert!(slot.lock().unwrap().is_none());
    assert!(app.work.p().history.is_empty());
    assert_eq!(app.work.tab().view.page, Page::Model);
    snap(&mut g, &mut app, "model-stream");
    assert!(app.io.hits.rect_of(&A::Resp(Action::Follow)).is_some());
    app.act(A::Resp(Action::Tab(Page::Raw)));
    let t = app.work.t();
    t.view.receive(&response, true);
    assert_eq!(t.view.page, Page::Raw);
    assert!(response.llm.as_ref().unwrap().first_token_ms.is_some());
    t.running = None;
    t.sent = Some(workbench::Tab::sent_snapshot(&t.request, Vars::new()));
    t.response = Some(response);
    app.act(A::Resp(Action::Tab(Page::Model)));
    snap(&mut g, &mut app, "model");
    let grip = app.io.hits.rect_of(&A::ResizeEvents).unwrap();
    let right = grip.x + 48.;
    app.io.cursor = (right, grip.y + 75.);
    app.wheel(0., 35.);
    assert_eq!(app.work.tab().view.offset, 0.);
    app.drag = Some(A::ResizeEvents);
    app.moved(grip.x - 60., grip.y + 90.);
    app.drag = None;
    snap(&mut g, &mut app, "model-resized");
    assert!(app.io.hits.rect_of(&A::ResizeEvents).unwrap().x < grip.x - 40.);
    app.act(A::Resp(Action::Split));
    snap(&mut g, &mut app, "model-full");
    assert!(app.io.hits.rect_of(&A::ResizeEvents).is_none());
    app.act(A::Resp(Action::Split));
    for page in [
        Page::Model,
        Page::Events,
        Page::Timing,
        Page::Actual,
        Page::Raw,
    ] {
        let action = A::Resp(Action::Tab(page));
        let b = app.io.hits.rect_of(&action).unwrap();
        assert_eq!(
            app.io.hits.at(b.x + b.w / 2., b.y + b.h / 2.),
            Some(&action)
        );
    }
    app.act(A::Expand);
    snap(&mut g, &mut app, "model-expanded");
    app.act(A::Theme(theme::Mode::Dark));
    snap(&mut g, &mut app, "model-dark");
    app.act(A::Expand);
    app.act(A::Resp(Action::Tab(Page::Timing)));
    snap(&mut g, &mut app, "time-dark");
    app.act(A::Theme(theme::Mode::Light));
    snap(&mut g, &mut app, "time");
    app.act(A::Resp(Action::Tab(Page::Model)));
    app.act(A::Resp(Action::Section(Section::Source)));
    snap(&mut g, &mut app, "model-markdown");
    g.resize_offscreen(980., 660., 1.);
    app.act(A::Resp(Action::Section(Section::Answer)));
    snap(&mut g, &mut app, "model-small");
    app.act(A::Resp(Action::Tab(Page::Timing)));
    snap(&mut g, &mut app, "time-small");
    app.act(A::Network(network::Action::Open));
    app.act(A::Network(network::Action::Mode(
        apikit_core::network::Mode::Custom,
    )));
    snap(&mut g, &mut app, "network-small");
    g.resize_offscreen(1350., 810., 1.);
    snap(&mut g, &mut app, "network");
}

#[test]
fn completed_responses_create_one_comparison_per_tab() {
    use response::{Action, Page};
    let (_rt, mut app) = fixture();
    let t = app.work.t();
    let sample = |text: &str| apikit_core::Response {
        status: 200,
        body: text.into(),
        size: text.len(),
        ..Default::default()
    };
    let old = sample(r#"{"item":{"title":"笔记本","stock":80,"price":19.9,"old":true}}"#);
    t.view.begin(Some(&old), false);
    let new = sample(r#"{"item":{"title":"笔记本","stock":71,"price":16.5,"discount":true}}"#);
    t.view.receive(&new, true);
    t.response = Some(new);
    let mut g = Renderer::offscreen(1350., 810., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "has-compare");
    let action = A::Resp(Action::Tab(Page::Compare));
    assert!(app.io.hits.rect_of(&action).is_some());
    app.act(action.clone());
    snap(&mut g, &mut app, "compare");
    app.act(A::New);
    snap(&mut g, &mut app, "blank");
    assert!(app.io.hits.rect_of(&action).is_none());
}

#[test]
fn visual_response_workflow_and_media_drafts() {
    use response::{Action, MediaAction, Page};
    let (rt, mut app) = fixture();
    let base = demo::start(rt.handle()).unwrap();
    app.work.projects[0].environments[0].vars[0].value = base;
    let mut g = Renderer::offscreen(1350., 850., 1., WHITE, None, None).unwrap();
    for (id, page) in [
        ("agent", Page::Model),
        ("systemone", Page::Decision),
        ("decision", Page::Decision),
        ("images", Page::Media),
        ("video", Page::Media),
        ("video-status", Page::Media),
        ("video-content", Page::Media),
        ("events", Page::Events),
    ] {
        let index = app
            .work
            .p()
            .requests
            .iter()
            .position(|v| v.id == format!("apikit-demo-visual-{id}"))
            .unwrap();
        app.act(A::Open(index));
        app.act(A::Page(1));
        let t = app.work.t();
        t.view.begin(None, false);
        t.running = Some(("sent".into(), CancellationToken::new()));
        let req = t.request.clone();
        let vars = app.work.p().values();
        let res = rt.block_on(http::execute(&req, &vars, CancellationToken::new()));
        assert_eq!(res.status, 200);
        let frame = response::Received::prepare(res, None);
        // Drive the desktop completion path without persisting demo history.
        app.work.t().finish(&req, vars, frame);
        assert_eq!(app.work.tab().view.page, page, "{id}");
        if id == "agent" {
            snap(&mut g, &mut app, "agent-stream");
            app.act(A::Resp(Action::Tab(Page::Agent)));
        }
        snap(&mut g, &mut app, id);
        assert!(app.io.hits.rect_of(&A::Open(index)).is_some(), "{id}");
        for action in [
            Action::Tab(page),
            Action::Tab(Page::Raw),
            Action::Tab(Page::Timing),
            Action::Search,
        ] {
            let button = A::Resp(action);
            let b = app.io.hits.rect_of(&button).unwrap();
            assert_eq!(
                app.io.hits.at(b.x + b.w * 0.5, b.y + b.h * 0.5),
                Some(&button),
                "{id}"
            );
        }
        match id {
            "agent" => {
                let r = app.work.tab().response.as_ref().unwrap();
                let seq = r.insight.as_ref().unwrap().steps[0].event_seq.unwrap();
                let origin = r.stream.events.iter().find(|e| e.seq == seq).unwrap();
                assert_eq!(origin.name, "response.output_item.added");
                let jump = A::Resp(Action::Locate(seq));
                let b = app.io.hits.rect_of(&jump).unwrap();
                assert_eq!(
                    app.io.hits.at(b.x + 0.5 * b.w, b.y + 0.5 * b.h),
                    Some(&jump)
                );
                app.act(jump);
                assert_eq!(app.work.tab().view.page, Page::Events);
                snap(&mut g, &mut app, "agent-origin");
                app.act(A::Resp(Action::Events(response::EventAction::Close)));
                assert_eq!(app.work.tab().view.page, Page::Agent);
                snap(&mut g, &mut app, "agent-return");
                let action = A::Resp(Action::Insight(response::InsightAction::Toggle(0)));
                assert!(app.io.hits.rect_of(&action).is_some());
                app.act(action);
                snap(&mut g, &mut app, "agent-toggle");
            }
            "video" | "video-status" => {
                let res = app.work.tab().response.as_ref().unwrap();
                let data: serde_json::Value = serde_json::from_str(&res.body).unwrap();
                let next = if id == "video" {
                    format!("{}/{}", res.final_url, data["id"].as_str().unwrap())
                } else {
                    format!("{}/content", res.final_url)
                };
                let action = A::Resp(Action::OpenUrl(next.clone()));
                assert!(app.io.hits.rect_of(&action).is_some(), "{id}");
                let n = app.work.tabs.len();
                app.act(action);
                assert_eq!(app.work.tabs.len(), n + 1);
                let t = app.work.tab();
                assert!(t.media_link && t.running.is_none() && t.response.is_none());
                assert_eq!(t.request.url, next);
                assert_eq!(t.request.method, "GET");
                assert!(t.request.headers.is_empty() && t.request.auth_value.is_empty());
                continue;
            }
            "video-content" => assert!(
                app.io
                    .hits
                    .rect_of(&A::Resp(Action::Media(MediaAction::Play)))
                    .is_some()
            ),
            "images" => {
                let action = A::Resp(Action::Media(MediaAction::Select(1)));
                assert!(app.io.hits.rect_of(&action).is_some());
                app.act(action);
                snap(&mut g, &mut app, "images-second");
            }
            "events" => {
                let e = app.work.tab().response.as_ref().unwrap().stream.events[1].clone();
                let open = A::Resp(Action::Events(response::EventAction::Open(e)));
                assert!(app.io.hits.rect_of(&open).is_some());
                app.act(open);
                snap(&mut g, &mut app, "events-expanded");
            }
            _ => {}
        }
        g.resize_offscreen(980., 660., 1.);
        app.act(A::Theme(theme::Mode::Dark));
        snap(&mut g, &mut app, &format!("{id}-small"));
        app.act(A::Theme(theme::Mode::Light));
        g.resize_offscreen(1350., 850., 1.);
    }
    for link in [
        "file:///tmp/test",
        "https://user@example.test/video",
        "https://{{host}}/",
    ] {
        assert!(
            app.work
                .command(A::Resp(Action::OpenUrl(link.into())), Rect::default())
                .is_err()
        );
    }
}

#[test]
fn reorder_drag_and_keyboard_keep_the_request_and_pending_result_together() {
    let (_rt, mut app) = fixture();
    let mut g = Renderer::offscreen(1350., 810., 1., WHITE, None, None).unwrap();
    app.act(A::New);
    let draft = app.work.tab().uid.clone();
    app.work
        .change(&F::Url, "https://example.invalid/草稿".into());
    app.act(A::New);
    let current = app.work.tab().uid.clone();
    let token = CancellationToken::new();
    app.work.t().running = Some(("local".into(), token.clone()));
    snap(&mut g, &mut app, "tabs");
    let first = app.io.hits.rect_of(&A::Tab(0)).unwrap();
    let last = app.io.hits.rect_of(&A::Tab(2)).unwrap();
    let y = first.y + 16.;
    app.moved(last.x + 36., y);
    app.pointer_down(last.x + 36., y);
    app.moved(first.x + 20., y);
    snap(&mut g, &mut app, "tabs-dragging");
    app.pointer_up(first.x + 20., y);
    assert_eq!(app.work.active, 0);
    assert_eq!(app.work.tab().uid, current);
    assert!(!token.is_cancelled());
    assert_eq!(app.work.tabs[2].uid, draft);
    assert!(app.work.tabs[2].dirty);
    app.modifiers = ModifiersState::CONTROL | ModifiersState::SHIFT;
    app.key(Key::Named(NamedKey::Tab), None, false);
    assert_eq!(app.work.tab().uid, draft);
    app.modifiers = ModifiersState::CONTROL;
    app.key(Key::Named(NamedKey::Tab), None, false);
    assert_eq!(app.work.tab().uid, current);
    snap(&mut g, &mut app, "tabs-sorted");
    app.context_menu();
    assert!(
        app.work
            .popup
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(_, a)| *a == A::Reorder(0, 2))
    );
    app.act(A::Dismiss);
    app.act(A::Close(0));
    assert!(token.is_cancelled());
    assert_eq!(app.work.tabs[1].uid, draft);
    app.act(A::Close(1));
    assert_eq!(app.work.modal, Some(Modal::Close(1)));
    app.act(A::Dismiss);
    assert!(app.work.tabs[1].dirty);
}

#[test]
fn response_pointer_selection_context_menu_fold_and_select_all() {
    use response::{Action, ReadAction};
    let (_rt, mut app) = fixture();
    let mut g = Renderer::offscreen(1350., 810., 1., WHITE, None, None).unwrap();
    let body = r#"{"data":{"inventory":[{"id":"A17","name":"雾蓝方格笔记本","price":19.90},{"id":"B12","name":"浅灰帆布笔袋","price":25.90}],"total":45.80},"status":"ok"}"#;
    app.work.t().response = Some(apikit_core::Response {
        status: 200,
        size: body.len(),
        body: body.into(),
        ..Default::default()
    });
    app.act(A::Expand);
    snap(&mut g, &mut app, "reader-start");
    let row = app.io.hits.rect_of(&A::Resp(Action::Hover(5))).unwrap();
    let x = row.x + 78.;
    let y = row.y + 8.;
    app.moved(x, y);
    app.pointer_down(x, y);
    app.moved(x + 260., y);
    app.pointer_up(x + 260., y);
    assert!(
        app.work
            .tab()
            .view
            .read_selected()
            .unwrap()
            .contains("笔记本")
    );
    app.moved(x + 110., y);
    app.context_menu();
    let menu = app.work.popup.as_ref().unwrap();
    assert!(
        menu.items
            .iter()
            .any(|(label, _)| label == "复制 JSON 路径")
    );
    assert!(menu.items.iter().any(|(label, _)| label == "复制选中文本"));
    snap(&mut g, &mut app, "reader");
    app.act(A::Dismiss);
    let btn = A::Resp(Action::Read(ReadAction::Fold(2)));
    app.act(btn);
    snap(&mut g, &mut app, "reader-folded");
    assert!(app.io.hits.rect_of(&A::Resp(Action::Hover(5))).is_none());
    app.modifiers = if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    };
    app.key(Key::Character("a".into()), None, false);
    assert!(
        app.work
            .tab()
            .view
            .read_selected()
            .unwrap()
            .contains("笔袋")
    );
}

#[test]
fn compare_finished_models_seek_locally_and_release_inactive_results() {
    use response::{Action, Page, ReplayAction};
    let (rt, mut app) = fixture();
    app.work.projects[0].environments[0].vars[0].value = demo::start(rt.handle()).unwrap();
    let mut g = Renderer::offscreen(1350., 850., 1., WHITE, None, None).unwrap();
    for id in ["Anthropic-false", "Responses-true"] {
        let index = app
            .work
            .p()
            .requests
            .iter()
            .position(|r| r.id == format!("apikit-demo-model-{id}"))
            .unwrap();
        app.act(A::Open(index));
        app.act(A::Page(1));
        let req = app.work.tab().request.clone();
        let vars = app.work.p().values();
        let res = rt.block_on(http::execute(&req, &vars, CancellationToken::new()));
        assert_eq!(res.status, 200);
        app.work
            .t()
            .finish(&req, vars, response::Received::prepare(res, None));
    }
    let uid = app.work.tab().uid.clone();
    let duel = A::Resp(Action::Tab(Page::Duel));
    let replay = A::Resp(Action::Tab(Page::Replay));
    snap(&mut g, &mut app, "two-models");
    assert!(app.io.hits.rect_of(&duel).is_some());
    assert!(app.io.hits.rect_of(&replay).is_some());
    app.act(replay);
    app.act(A::Expand);
    snap(&mut g, &mut app, "replay-end");
    let rail = app
        .io
        .hits
        .rect_of(&A::Resp(Action::Replay(ReplayAction::Seek)))
        .unwrap();
    let y = rail.y + 6.;
    app.moved(rail.x + 10., y);
    app.pointer_down(rail.x + 10., y);
    let x = rail.x + rail.w * 0.66;
    app.moved(x, y);
    app.pointer_up(x, y);
    app.moved(-1., -1.);
    snap(&mut g, &mut app, "replay");
    assert!(
        app.io
            .hits
            .rect_of(&A::Resp(Action::Replay(ReplayAction::Step(true))))
            .is_some()
    );
    app.act(duel.clone());
    snap(&mut g, &mut app, "duel");
    let (t, peers) = app.work.active_response();
    assert_eq!(peers.len(), 1);
    assert!(
        t.view
            .duel_text(t.response.as_ref().unwrap(), &peers)
            .contains("Anthropic")
    );
    app.act(A::Theme(theme::Mode::Dark));
    snap(&mut g, &mut app, "duel-dark");
    g.resize_offscreen(980., 660., 1.);
    app.act(A::Expand);
    snap(&mut g, &mut app, "duel-small");
    assert!(app.io.hits.rect_of(&A::Close(app.work.active)).is_some());
    app.act(A::Resp(Action::Tab(Page::Replay)));
    snap(&mut g, &mut app, "replay-small");
    app.act(duel.clone());
    app.act(A::ReleaseResponses);
    assert_eq!(app.work.modal, Some(Modal::ReleaseResponses));
    app.act(A::Dismiss);
    assert!(app.work.tabs[1].response.is_some());
    app.act(A::ReleaseResponses);
    app.act(A::Confirm);
    snap(&mut g, &mut app, "released");
    assert!(app.io.hits.rect_of(&duel).is_none());
    assert_eq!(app.work.tab().view.page, Page::Model);
    assert_eq!(app.work.tab().uid, uid);
    assert!(app.work.tabs[1].response.is_none());
    assert!(app.work.tabs[1].sent.is_none());
    assert!(app.work.p().history.is_empty());
    assert!(app.work.tabs.iter().all(|t| t.running.is_none()));
}

#[test]
fn nested_folders_and_command_palette_in_primary_window() {
    let (_rt, mut app) = fixture();
    let mut g = Renderer::offscreen(1350., 810., 1., WHITE, None, None).unwrap();
    app.work.projects[0].requests[0].folder = "本地开发/商品服务".into();
    app.work.projects[0].requests[1].folder = "本地开发/商品服务".into();
    app.act(A::Library(library::Action::Batch));
    app.act(A::Library(library::Action::Pick(0, false)));
    app.act(A::Library(library::Action::Pick(1, false)));
    snap(&mut g, &mut app, "tree");
    app.modifiers = if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    };
    app.key(Key::Character("k".into()), None, false);
    assert_eq!(app.work.modal, Some(Modal::Palette));
    snap(&mut g, &mut app, "search-start");
    app.modifiers = ModifiersState::empty();
    app.key(Key::Character("P".into()), Some("POST"), false);
    snap(&mut g, &mut app, "global-search");
    app.key(Key::Named(NamedKey::Escape), None, false);
    assert!(app.work.modal.is_none());
    assert!(app.work.p().history.is_empty());
}
