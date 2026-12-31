use super::*;
use crate::{
    tests::{fixture, snap},
    theme,
};
use apikit_core::{Report, Scenario, StepResult};
use folio_render::Renderer;

fn pair(w: &mut Work) -> [String; 2] {
    let project = &mut w.projects[w.project];
    project.suites.clear();
    let first = project.scenarios[0].id.clone();
    let second = id();
    project.scenarios.push(Scenario {
        id: second.clone(),
        name: "库存检查".into(),
        folder: "商品目录".into(),
        steps: vec![project.requests[0].id.clone()],
        ..Default::default()
    });
    open(w);
    apply(w, Action::New).unwrap();
    [first, second]
}

#[test]
fn editor_keeps_references_through_reorder_and_rejects_invalid_targets() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let [a, b] = pair(w);
    assert!(w.scene_dirty);
    assert!(validate_save(w.p()).is_ok());
    apply(w, Action::Pick).unwrap();
    apply(w, Action::Append(a.clone())).unwrap();
    assert!(apply(w, Action::Append(a.clone())).is_err());
    assert!(apply(w, Action::Append("missing".into())).is_err());
    apply(w, Action::Append(b.clone())).unwrap();
    apply(w, Action::Done).unwrap();
    apply(w, Action::Move(1, 0)).unwrap();
    apply(w, Action::TogglePolicy).unwrap();
    assert_eq!(w.p().suites[0].scene_ids, [b.clone(), a.clone()]);
    assert!(w.p().suites[0].stop_on_fail);
    assert!(apply(w, Action::Move(1, 2)).is_err());
    apply(w, Action::Remove(1)).unwrap();
    assert_eq!(w.p().suites[0].scene_ids, [b]);
    assert!(w.p().scenarios.iter().any(|s| s.id == a));
    let draft = &mut w.projects[w.project].suites[0];
    draft.scene_ids.push(draft.scene_ids[0].clone());
    assert!(validate_save(w.p()).is_err());
    w.projects[w.project].suites[0].scene_ids[1] = "missing".into();
    assert!(validate_save(w.p()).is_err());
    apply(w, Action::Remove(1)).unwrap();
    assert!(validate_save(w.p()).is_ok());
}

#[test]
fn stale_name_field_and_old_delete_confirmation_never_target_other_suite() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    pair(w);
    let name = Field::Name(w.p().suites[0].id.clone());
    change(w, &name, " ".into());
    assert!(validate_save(w.p()).is_err());
    change(w, &name, "订单集成".into());
    apply(w, Action::New).unwrap();
    let other = Field::Name(w.p().suites[1].id.clone());
    change(w, &other, "订单集成 ".into());
    assert!(validate_save(w.p()).is_err());
    change(w, &other, "商品回归".into());
    change(w, &name, "stale".into());
    assert_eq!(w.p().suites[1].name, "商品回归");
    assert!(validate_save(w.p()).is_ok());
    let cases = w.p().scenarios.clone();
    apply(w, Action::AskDelete).unwrap();
    apply(w, Action::Select(0)).unwrap();
    assert!(apply(w, Action::Delete).is_err());
    apply(w, Action::AskDelete).unwrap();
    apply(w, Action::Delete).unwrap();
    assert_eq!(w.p().suites.len(), 1);
    assert_eq!(w.p().suites[0].name, "商品回归");
    assert_eq!(w.p().scenarios, cases);
}

#[test]
fn latest_results_never_mix_suites_or_repeat_earlier_runs() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let [a, b] = pair(w);
    let p = &mut w.projects[w.project];
    let suite = &p.suites[0];
    let item = |suite: &str, run: &str, scene: &str| Report {
        suite_id: suite.into(),
        run_id: run.into(),
        scene_id: scene.into(),
        ..Default::default()
    };
    p.reports = vec![
        item("", "", &a),
        item("other", "last", &b),
        item(&suite.id, "last", &a),
        item(&suite.id, "before", &b),
    ];
    let reports = controls::last_run(p, suite);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].0, 2);
    assert_eq!(reports[0].1.scene_id, a);
}

#[test]
fn max_size_suite_stops_picker_without_dropping_existing_references() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    pair(w);
    apply(w, Action::Pick).unwrap();
    for i in 0..=MAX_SCENES {
        let key = id();
        w.projects[w.project].scenarios.push(Scenario {
            id: key.clone(),
            name: format!("场景 {i}"),
            ..Default::default()
        });
        assert_eq!(apply(w, Action::Append(key)).is_ok(), i < MAX_SCENES);
    }
    assert_eq!(w.p().suites[0].scene_ids.len(), MAX_SCENES);
    assert!(validate_save(w.p()).is_ok());
    apply(w, Action::Done).unwrap();
    assert!(apply(w, Action::Pick).is_err());
}

#[test]
fn compact_workspace_routes_picker_and_requires_an_explicit_schedule() {
    let (_rt, mut app) = fixture();
    let [a, b] = pair(&mut app.work);
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.act(A::OpenSuites);
    app.act(A::Theme(theme::Mode::Light));
    app.act(act(Action::Pick));
    assert!(!app.work.suites.can_run());
    app.work.change(&F::Suites(Field::Query), "库存".into());
    snap(&mut g, &mut app, "suite-picker");
    assert!(
        app.io
            .hits
            .rect_of(&act(Action::Append(a.clone())))
            .is_none()
    );
    assert!(
        app.io
            .hits
            .rect_of(&act(Action::Append(b.clone())))
            .is_some()
    );
    app.act(act(Action::Append(b)));
    app.work.change(&F::Suites(Field::Query), String::new());
    app.act(act(Action::Append(a.clone())));
    app.act(act(Action::Done));
    assert!(app.work.suites.can_run());
    let p = &mut app.work.projects[0];
    p.suites[0].name = "商品回归测试".into();
    let run_id = id();
    p.reports = p.suites[0]
        .scene_ids
        .iter()
        .map(|key| {
            let scene = p.scenarios.iter().find(|s| s.id == *key).unwrap();
            Report {
                id: id(),
                name: scene.name.clone(),
                scene_id: key.clone(),
                suite_id: p.suites[0].id.clone(),
                run_id: run_id.clone(),
                created: apikit_core::now(),
                duration_us: None,
                suite_duration_us: None,
                suite_parallelism: None,
                passed: true,
                steps: scene
                    .steps
                    .iter()
                    .enumerate()
                    .map(|(step, req)| StepResult {
                        step,
                        request_id: req.clone(),
                        state: "pass".into(),
                        status: 200,
                        elapsed_ms: 8,
                        ..Default::default()
                    })
                    .collect(),
            }
        })
        .collect();
    snap(&mut g, &mut app, "suite-editor");
    for action in [
        act(Action::Move(1, 0)),
        A::RunSuite(0),
        act(Action::Schedule),
        A::Report(0),
        A::Report(1),
    ] {
        assert!(app.io.hits.rect_of(&action).is_some(), "{action:?}");
    }
    app.act(act(Action::Schedule));
    assert!(!app.work.suites.can_run());
    for bad in ["0", "1.5", "1441", "1e2", ""] {
        app.work.change(&F::Suites(Field::Interval), bad.into());
        assert_eq!(app.work.suites.interval(), None);
    }
    app.work.change(&F::Suites(Field::Interval), "1440".into());
    app.act(A::Theme(theme::Mode::Dark));
    snap(&mut g, &mut app, "suite-schedule-dark");
    assert!(app.io.hits.rect_of(&A::ScheduleSuite(0, 1440)).is_some());
    assert!(app.io.hits.rect_of(&A::RunSuite(0)).is_none());
    assert!(app.work.schedule.is_none());
    app.act(act(Action::Done));
    app.act(A::Report(0));
    assert!(!app.work.suites.open);
}

#[test]
fn parallel_choice_stays_local_and_only_valid_slot_counts_can_be_armed() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    open(w);
    let suite = w.p().suites[0].clone();
    for invalid in [0, 3, 4, 5] {
        assert!(apply(w, Action::Parallelism(invalid)).is_err());
    }
    apply(w, Action::Parallelism(2)).unwrap();
    assert_eq!(w.suites.parallelism(&suite), 2);
    assert!(!w.scene_dirty);
    apply(w, Action::Schedule).unwrap();
    assert!(apply(w, Action::Parallelism(2)).is_err());
    apply(w, Action::Done).unwrap();
    assert_eq!(w.suites.parallelism(&suite), 1);
    apply(w, Action::Parallelism(2)).unwrap();
    w.restore();
    open(w);
    assert_eq!(w.suites.parallelism(&suite), 1);
    assert_eq!(w.p().suites[0], suite);
    apply(w, Action::Parallelism(2)).unwrap();
    w.running = Some(tokio_util::sync::CancellationToken::new());
    assert!(apply(w, Action::Parallelism(1)).is_err());
    w.running = None;
    apply(w, Action::Remove(1)).unwrap();
    assert_eq!(w.suites.parallelism(&suite), 1);
}
