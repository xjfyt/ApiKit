use super::*;
use apikit_core::llm::Decoder;
use folio_render::Renderer;
use serde_json::json;
use std::sync::Arc;

fn fixture() -> Response {
    let mut decoder = Decoder::default();
    decoder.push(b": ping\n\n", 50);
    for (at, text) in [
        (220, "## 欢迎使用 ApiKit\n\n"),
        (220, "这是一次 **本地回放**。"),
        (425, "已收到 "),
        (700, "一段响应。"),
    ] {
        let doc = json!({"type":"response.output_text.delta","delta":text});
        decoder.push(format!("data: {doc}\n\n").as_bytes(), at);
    }
    let done = json!({"type":"response.completed","response":{
        "status":"completed","usage":{"output_tokens":38},
    }});
    decoder.push(format!("data: {done}\n\n").as_bytes(), 935);
    decoder.finish(1000);
    Response {
        status: 200,
        elapsed_ms: 1000,
        stream: decoder.stream(),
        llm: decoder.snapshot(),
        ..Default::default()
    }
}

#[test]
fn preserves_elapsed_time_on_speed_change_pause_and_resume() {
    let res = fixture();
    let mut c = Clock::new(&res);
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    assert!(c.finished() && !c.playing());
    c.apply(Action::Toggle, now);
    c.apply(Action::Speed(4), at(200));
    assert_eq!((c.position, c.speed(), c.count), (200, 2., 1));
    c.apply(Action::Toggle, at(250));
    c.advance(at(1800));
    assert_eq!((c.position, c.count), (300, 3));
    c.apply(Action::Toggle, at(2000));
    c.advance(at(2200));
    assert_eq!((c.position, c.count), (700, 5));
    c.advance(at(2350));
    assert!(c.finished() && !c.playing());
    c.apply(Action::Toggle, at(2400));
    assert_eq!((c.position, c.count), (0, 0));
}

#[test]
fn stepping_can_inspect_coalesced_events_and_skip_a_missing_prefix() {
    let mut res = fixture();
    let mut c = Clock::new(&res);
    let now = Instant::now();
    c.seek(0.22);
    assert_eq!((c.position, c.count), (220, 3));
    c.apply(Action::Step(false), now);
    assert_eq!((c.position, c.count), (220, 2));
    c.apply(Action::Step(true), now);
    assert_eq!((c.position, c.count), (220, 3));
    c.apply(Action::Start, now);
    c.apply(Action::Step(false), now);
    assert_eq!((c.position, c.count), (0, 0));
    c.seek(2.);
    assert!(c.finished() && !c.playing());

    res.stream.events.drain(..3);
    res.stream.dropped = 3;
    c = Clock::new(&res);
    c.apply(Action::Toggle, now);
    assert_eq!((c.position, c.count), (425, 1));
}

#[test]
fn zero_duration_does_not_fabricate_timestamps_or_rates() {
    let mut res = fixture();
    res.elapsed_ms = 0;
    for event in &mut res.stream.events {
        let event = Arc::make_mut(event);
        event.elapsed_ms = 0;
        event.delta_ms = 0;
    }
    let mut c = Clock::new(&res);
    let now = Instant::now();
    c.apply(Action::Start, now);
    assert_eq!(c.count, 0);
    c.apply(Action::Step(true), now);
    assert_eq!((c.position, c.count), (0, 1));
    c.apply(Action::Toggle, now);
    c.advance(now);
    assert!(c.finished() && !c.playing());
    assert_eq!(Chart::new(&res).label(), "暂无速率");
}

#[test]
fn a_single_prefix_decoder_handles_rewinds_and_authoritative_last_frame() {
    let mut res = fixture();
    let mut transcript = Transcript::default();
    assert!(transcript.update(&res, 3));
    let first = transcript.current(&res, 3).unwrap();
    assert_eq!(first.text, "## 欢迎使用 ApiKit\n\n这是一次 **本地回放**。");
    assert_eq!(first.first_token_ms, Some(220));
    assert!(transcript.update(&res, 2));
    assert_eq!(
        transcript.current(&res, 2).unwrap().text,
        "## 欢迎使用 ApiKit\n\n"
    );
    assert!(transcript.update(&res, 0));
    assert!(transcript.current(&res, 0).is_none());
    Arc::make_mut(&mut res.stream.events[1]).truncated = true;
    assert!(transcript.update(&res, 3));
    assert!(transcript.clipped);
    assert_eq!(
        transcript.current(&res, 3).unwrap().text,
        "这是一次 **本地回放**。"
    );
    let count = res.stream.events.len();
    assert!(transcript.update(&res, count));
    assert_eq!(transcript.current(&res, count), res.llm.as_ref());
}

#[test]
fn large_seeks_are_budgeted_and_can_change_direction_mid_rebuild() {
    let mut res = fixture();
    res.stream.events = vec![res.stream.events[3].clone(); 2048];
    let mut transcript = Transcript::default();
    assert!(!transcript.update(&res, 2047));
    let done = transcript.cursor;
    assert!((1..=128).contains(&done));
    assert!(transcript.current(&res, 2047).is_none());
    assert!(transcript.update(&res, done));
    assert_eq!(
        transcript.current(&res, done).unwrap().text,
        "已收到 ".repeat(done)
    );
    while !transcript.update(&res, 2047) {}
    assert_eq!(
        transcript.current(&res, 2047).unwrap().text,
        "已收到 ".repeat(2047)
    );
    assert!(transcript.update(&res, 1));
    assert_eq!(transcript.current(&res, 1).unwrap().text, "已收到 ");
}

fn paint(panel: &mut Replay, res: &Response, w: f32, h: f32, dark: bool) -> Interact {
    let _scope = crate::theme::enter(if dark { 1. } else { 0. });
    let mut io = Interact::default();
    io.motion.begin(false);
    let mut g = Renderer::offscreen(w, h, 1., crate::theme::surface(WHITE), None, None).unwrap();
    assert!(g.draw(|f| {
        let clip = f.bounds();
        let mut ui = Ui {
            f,
            mouse: (-1., -1.),
            clip,
            io: &mut io,
        };
        panel.draw(&mut ui, clip, res, &mut 0.);
        assert_eq!(ui.clip, clip);
    }));
    if let Some(folder) = std::env::var_os("APIKIT_SNAPSHOTS") {
        let img = g.image().unwrap();
        let mut rgba = vec![];
        img.write_rgba(&mut rgba);
        let path = std::path::Path::new(&folder).join(format!("replay-{w}-{dark}.png"));
        let mut encoder =
            png::Encoder::new(std::fs::File::create(path).unwrap(), img.width, img.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }
    io
}

#[test]
fn compact_and_full_playback_restore_cursor_and_update_with_motion_off() {
    let mut res = fixture();
    // Keep the real-time check insensitive to slow debug rendering.
    res.elapsed_ms = 60_000;
    let mut panel = Replay::default();
    panel.apply(Action::Toggle, &res);
    assert!(
        paint(&mut panel, &res, 710., 260., false)
            .motion
            .next
            .is_some()
    );
    res.elapsed_ms = 1000;
    for (w, h, dark) in [(960., 310., false), (680., 243., true), (420., 184., false)] {
        let mut panel = Replay::default();
        let io = paint(&mut panel, &res, w, h, dark);
        assert!(io.motion.next.is_none());
        for a in [
            Action::Toggle,
            Action::Start,
            Action::Step(false),
            Action::Seek,
        ] {
            let target = action(a);
            let b = io.hits.rect_of(&target).unwrap();
            assert_eq!(io.hits.at(b.x + b.w * 0.5, b.y + b.h * 0.5), Some(&target));
        }
        let rail = io.hits.rect_of(&action(Action::Seek)).unwrap();
        panel.seek(rail.x + rail.w * 0.5);
        panel.apply(Action::Speed(4), &res);
        panel.release_layout();
        assert!(panel.layout.is_none());
        let c = panel.clock.as_ref().unwrap();
        assert_eq!((c.position, c.count, c.speed()), (500, 4, 2.));
        let io = paint(&mut panel, &res, w, h, dark);
        assert!(io.hits.rect_of(&action(Action::Step(true))).is_some());
        assert!(panel.wheel(w - 37., h - 20., 0., 15.));
        assert!(!panel.wheel(27., h - 20., 0., -15.));
        let text = panel.text(&res);
        assert!(text.contains("500 ms"));
        assert!(text.contains("这是一次 **本地回放**。已收到 "));
        assert!(!text.contains("一段响应"));
        assert!(text.contains("#4  425 ms"));
    }
}

#[test]
fn plain_sse_only_needs_the_event_pane() {
    let mut d = Decoder::default();
    d.push(b"event: warehouse\ndata: packed\n\n", 2);
    let res = Response {
        stream: d.stream(),
        elapsed_ms: 5,
        ..Default::default()
    };
    let mut panel = Replay::default();
    paint(&mut panel, &res, 600., 188., true);
    assert!(panel.text(&res).contains("warehouse\npacked"));
    assert!(panel.wheel(46., 157., 0., 15.));
}
