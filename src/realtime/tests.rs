use super::*;
use crate::{
    tests::{fixture, snap},
    theme::Mode,
    ui::{A, F, WHITE},
};
use folio_render::Renderer;
use history::Choice;
use std::time::{Duration, Instant};

fn wait_for(state: &mut Realtime, ready: impl Fn(&Realtime) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !ready(state) {
        assert!(Instant::now() < deadline, "local echo timed out");
        state.poll();
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn drafts_are_protocol_scoped_and_discarded_on_close() {
    let (_rt, mut app) = fixture();
    let inspector = &mut app.work.realtime;
    inspector.start(false);
    inspector.edit(&Field::Url, "ws://example.invalid/".into());
    inspector.apply(Action::Headers(true)).unwrap();
    inspector.edit(&Field::Headers, "X-Local: sample".into());
    inspector.apply(Action::Protocol(true)).unwrap();
    assert!(inspector.draft().url.is_empty());
    assert!(inspector.draft().headers.is_empty());
    assert_eq!(inspector.draft().event, "message");
    inspector.edit(&Field::Message, "hello".into());
    inspector.apply(Action::Sample).unwrap();
    assert_eq!(inspector.draft().message, "hello");
    inspector.apply(Action::Protocol(false)).unwrap();
    assert_eq!(inspector.draft().headers, "X-Local: sample");
    inspector.apply(Action::Close).unwrap();
    assert!(!inspector.open && !inspector.active());
    assert!(inspector.apply(Action::Send).is_err());
    inspector.start(false);
    assert!(inspector.draft().headers.is_empty());
    inspector.start(true);
    assert!(inspector.draft().message.is_empty());
}

#[test]
fn socket_io_echo_ignores_custom_connection_fields_and_disconnect_preserves_draft() {
    let (_rt, mut app) = fixture();
    let inspector = &mut app.work.realtime;
    inspector.start(true);
    inspector.edit(&Field::Url, "invalid".into());
    inspector.apply(Action::Headers(true)).unwrap();
    inspector.edit(&Field::Headers, "invalid".into());
    assert!(inspector.apply(Action::Connect).is_err());
    assert!(!inspector.active());
    inspector.apply(Action::Echo).unwrap();
    assert!(inspector.apply(Action::Protocol(false)).is_err());
    assert!(inspector.apply(Action::Echo).is_err());
    assert!(!inspector.headers);
    wait_for(inspector, |s| s.phase == Phase::Online);
    inspector.edit(&Field::Event, "stock".into());
    inspector.edit(&Field::Message, r#"{"qty":12}"#.into());
    inspector.apply(Action::Headers(true)).unwrap();
    assert!(inspector.apply(Action::Send).is_err());
    inspector.apply(Action::Headers(false)).unwrap();
    inspector.apply(Action::Send).unwrap();
    wait_for(inspector, |s| s.draft().history.len() >= 4);
    inspector.edit(&Field::Search, "stock".into());
    inspector
        .apply(Action::History(Choice::Filter(Some(Kind::Incoming))))
        .unwrap();
    inspector.apply(Action::History(Choice::Detail(4))).unwrap();
    inspector.apply(Action::Disconnect).unwrap();
    assert!(inspector.apply(Action::Send).is_err());
    wait_for(inspector, |s| !s.active());
    assert!(inspector.sandbox.is_none());
    assert_eq!(inspector.draft().url, "invalid");
    assert_eq!(inspector.draft().headers, "invalid");
    assert_eq!(inspector.draft().event, "stock");
    assert_eq!(inspector.phase, Phase::Closed);
}

#[test]
fn native_workspace_handles_live_echo_at_small_and_regular_sizes() {
    let (_rt, mut app) = fixture();
    let http = app.work.tab().request.clone();
    let project = app.work.p().clone();
    let mut g = Renderer::offscreen(1350., 810., 1., WHITE, None, None).unwrap();
    let action = A::Realtime;
    let field = F::Realtime;
    app.act(A::OpenRealtime(false));
    app.act(action(Action::Echo));
    wait_for(&mut app.work.realtime, |s| s.phase == Phase::Online);
    app.act(action(Action::Sample));
    app.act(action(Action::Send));
    wait_for(&mut app.work.realtime, |s| s.draft().history.len() >= 4);
    app.act(action(Action::History(Choice::Detail(4))));
    snap(&mut g, &mut app, "realtime-echo");
    assert!(!app.io.fields.contains(&field(Field::Url)));
    assert!(app.io.fields.contains(&field(Field::Search)));
    for a in [
        Action::Send,
        Action::Ping,
        Action::Disconnect,
        Action::History(Choice::Collapse),
    ] {
        assert!(app.io.hits.rect_of(&action(a)).is_some());
    }
    app.act(action(Action::Disconnect));
    wait_for(&mut app.work.realtime, |s| !s.active());
    app.act(action(Action::Protocol(true)));
    app.act(A::Theme(Mode::Dark));
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.work
        .change(&field(Field::Url), "https://example.test/socket.io/".into());
    app.work.change(&field(Field::Event), "inventory".into());
    app.act(action(Action::Sample));
    snap(&mut g, &mut app, "realtime-compact-dark");
    for f in [Field::Url, Field::Event, Field::Message, Field::Search] {
        assert!(app.io.fields.contains(&field(f)));
    }
    for a in [
        Action::Connect,
        Action::Close,
        Action::Echo,
        Action::History(Choice::Clear),
    ] {
        let target = action(a);
        let b = app.io.hits.rect_of(&target).unwrap();
        assert_eq!(
            app.io.hits.at(b.x + b.w * 0.5, b.y + b.h * 0.5),
            Some(&target)
        );
    }
    app.act(action(Action::Headers(true)));
    app.work
        .change(&field(Field::Headers), "X-Client: desktop".into());
    snap(&mut g, &mut app, "realtime-headers");
    assert!(app.io.fields.contains(&field(Field::Headers)));
    assert!(!app.io.fields.contains(&field(Field::Message)));
    app.act(action(Action::Close));
    assert!(!app.work.realtime.open);
    assert_eq!(app.work.tab().request, http);
    assert_eq!(app.work.p(), &project);
}
