use super::*;

fn stream(model: &str, ms: u64) -> Response {
    Response {
        status: 200,
        elapsed_ms: ms,
        llm: Some(Output {
            model: model.into(),
            protocol: "Responses".into(),
            streaming: true,
            complete: true,
            text: format!(
                "## {model}\n\n{}",
                "**示例** · 返回 `200 OK`。\n\n".repeat(20)
            ),
            first_token_ms: Some(ms / 4),
            input_tokens: Some(40),
            output_tokens: Some(ms / 10),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn paint(panel: &mut Panel, res: &Response, peers: &[Peer<'_>], w: f32) -> Interact {
    let mut g =
        folio_render::Renderer::offscreen(w, 230., 1., crate::theme::surface(WHITE), None, None)
            .unwrap();
    let mut io = Interact::default();
    assert!(g.draw(|f| {
        let clip = f.bounds();
        let mut ui = Ui {
            f,
            clip,
            io: &mut io,
            mouse: (-1., -1.),
        };
        panel.draw(&mut ui, clip, res, peers);
        assert_eq!(ui.clip, clip);
    }));
    if let Some(path) = std::env::var_os("APIKIT_SNAPSHOTS")
        .filter(|_| peers.len() == 1 && panel.offsets == [0.; 2])
    {
        let img = g.image().unwrap();
        let mut rgba = Vec::new();
        img.write_rgba(&mut rgba);
        image::save_buffer(
            std::path::Path::new(&path).join(format!("duel-{w}.png")),
            &rgba,
            img.width,
            img.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    io
}

#[test]
fn independent_and_linked_scrolling_survive_layout_rebuilds() {
    let a = stream("model-alpha", 1200);
    let b = stream("model-beta", 780);
    let peers = [Peer {
        uid: "b",
        name: "摘要",
        res: &b,
    }];
    for (dark, w) in [(0., 960.), (1., 680.), (1., 420.)] {
        let _scope = crate::theme::enter(dark);
        let mut p = Panel::default();
        let io = paint(&mut p, &a, &peers, w);
        assert!(io.hits.rect_of(&action(Action::ToggleLink)).is_some());
        assert!(matches!(io.hits.at(w - 27., 18.), Some(A::Select(_))));
        assert!(!p.wheel(32., 50., 0., 30.));
        assert!(p.wheel(32., 150., 0., 31.));
        assert!(p.wheel(w - 32., 150., 0., 48.));
        assert_eq!(p.offsets, [31., 48.]);
        p.apply(Action::ToggleLink);
        assert!(p.wheel(w - 32., 150., 0., 19.));
        assert_eq!(p.offsets, [50., 50.]);
        p.release_layout();
        assert!(!p.wheel(32., 150., 0., 10.));
        paint(&mut p, &a, &peers, w);
        assert_eq!(p.offsets, [50., 50.]);
        assert!(p.wheel(32., 150., 0., -20.));
        assert_eq!(p.offsets, [30., 30.]);
    }
}

#[test]
fn linked_wheel_keeps_progress_when_the_shorter_side_hits_its_end() {
    let a = stream("long", 900);
    let b = Response {
        status: 200,
        elapsed_ms: 600,
        llm: Some(Output {
            text: "短答复".into(),
            complete: true,
            total_tokens: Some(20),
            ..Default::default()
        }),
        ..Default::default()
    };
    let other = Response::default();
    let peers = [
        Peer {
            uid: "ignored",
            name: "HTTP",
            res: &other,
        },
        Peer {
            uid: "short",
            name: "短答",
            res: &b,
        },
    ];
    let mut p = Panel::default();
    p.apply(Action::ToggleLink);
    paint(&mut p, &a, &peers, 660.);
    assert_eq!(p.selected.as_deref(), Some("short"));
    assert!(p.wheel(580., 150., 0., 75.));
    paint(&mut p, &a, &peers, 660.);
    assert_eq!(p.offsets, [75., 0.]);
    assert!(p.wheel(580., 150., 0., -25.));
    paint(&mut p, &a, &peers, 660.);
    assert_eq!(p.offsets, [50., 0.]);
}

#[test]
fn same_model_and_name_follow_tab_identity_until_closed() {
    let res = stream("model", 960);
    let [a, b, c] = ["a", "b", "c"].map(|uid| Peer {
        uid,
        name: "同名",
        res: &res,
    });
    let mut p = Panel::default();
    let io = paint(&mut p, &res, &[a, b, c], 740.);
    let Some(A::Select(items)) = io.hits.at(713., 18.) else {
        panic!("missing tab picker")
    };
    assert_eq!(items[1].1, action(Action::Select("b".into())));
    assert!(p.wheel(40., 150., 0., 11.));
    assert!(p.wheel(700., 150., 0., 35.));
    p.apply(Action::Select("b".into()));
    assert_eq!(p.offsets, [11., 0.]);
    p.release_layout();
    paint(&mut p, &res, &[c, a, b], 740.);
    assert_eq!(p.selected.as_deref(), Some("b"));
    paint(&mut p, &res, &[c, a], 740.);
    assert_eq!(p.selected.as_deref(), Some("c"));
    paint(&mut p, &res, &[], 740.);
    assert!(p.selected.is_none());
    assert!(!p.wheel(700., 150., 0., 35.));
}

#[test]
fn metrics_preserve_missing_values_and_only_compare_completed_answers() {
    let a = stream("baseline", 400);
    let mut b = stream("other", 160);
    let baseline = Answer::new(&a).unwrap();
    let diff = |m: Metric, res: &Response| m.difference(baseline, Answer::new(res).unwrap());
    assert_eq!(diff(First, &b), Some(-60));
    assert_eq!(diff(Elapsed, &b), Some(-240));
    assert_eq!(diff(Total, &b), None);
    b.llm.as_mut().unwrap().streaming = false;
    assert_eq!(diff(First, &b), None);
    b.elapsed_ms = 0;
    assert_eq!(diff(Elapsed, &b), None);
    let m = b.llm.as_mut().unwrap();
    m.output_tokens = Some(u64::MAX);
    assert_eq!(diff(Generated, &b), Some(i128::from(u64::MAX) - 40));
    b.llm.as_mut().unwrap().complete = false;
    assert_eq!(diff(Generated, &b), None);
    b.llm.as_mut().unwrap().complete = true;
    b.error = "cancelled".into();
    assert_eq!(diff(Generated, &b), None);
}

#[test]
fn report_uses_the_chosen_answer_and_excludes_nonvisible_payloads() {
    let a = stream("alpha", 1000);
    let mut b = stream("beta", 1200);
    let secret = "private_fixture";
    b.body = secret.into();
    b.actual = secret.into();
    let m = b.llm.as_mut().unwrap();
    m.reasoning = secret.into();
    m.tools = secret.into();
    m.text = "**第二个回答**".into();
    let peers = [
        Peer {
            uid: "1",
            name: "未选择",
            res: &a,
        },
        Peer {
            uid: "2",
            name: "https://invalid.test/?q=private_fixture",
            res: &b,
        },
    ];
    let mut p = Panel::default();
    assert!(p.text(&a, &[]).is_empty());
    assert!(p.text(&Response::default(), &peers).is_empty());
    p.apply(Action::Select("2".into()));
    let report = p.text(&a, &peers);
    for s in [
        "alpha",
        "beta",
        "## alpha",
        "**第二个回答**",
        "总耗时\t1000 ms\t1200 ms\t+200 ms",
    ] {
        assert!(report.contains(s));
    }
    for s in ["未选择", "invalid.test", secret] {
        assert!(!report.contains(s));
    }
    assert_eq!(label("第一行\n私有内容", "fallback"), "第一行");
    assert!(label(&"💬".repeat(80), "fallback").len() <= 256);
}
