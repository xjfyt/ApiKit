use super::*;
use crate::{
    tests::{fixture, snap},
    ui::*,
};
use apikit_core::StepOptions;
use folio_render::Renderer;

#[test]
fn local_suite_runs_in_order_and_keeps_ids_per_batch() {
    let (rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    p.environments[0].vars[0].value = crate::demo::start(rt.handle()).unwrap();
    let suite = &p.suites[0];
    let run = rt.block_on(execute(p, suite, CancellationToken::new(), true));
    assert_eq!(run.len(), 2);
    assert_eq!(run[0].suite_id, suite.id);
    assert_eq!(run[0].scene_id, suite.scene_ids[0]);
    assert_eq!(run[1].scene_id, suite.scene_ids[1]);
    assert!(!run[0].run_id.is_empty());
    assert_eq!(run[0].run_id, run[1].run_id);
    assert!(run.iter().all(|r| r.passed), "{run:?}");
    assert_eq!(run[0].steps.len(), 3);
    let timing = &run[1];
    let mut requests = 0;
    for step in &timing.steps {
        if step.state == "skip" {
            assert!(step.elapsed_us.is_none());
            continue;
        }
        let us = step.elapsed_us.unwrap();
        assert_eq!(step.elapsed_ms, us / 1000);
        requests += us;
    }
    assert!(timing.duration_us.unwrap() >= requests + 200_000);
    assert_eq!(run[1].steps.iter().filter(|s| s.state == "pass").count(), 4);
    assert_eq!(run[1].steps[1].state, "skip");
    assert_eq!(run[1].steps.last().unwrap().iteration, 1);
    p.reports = run;
    app.act(A::OpenSuites);
    let mut g = Renderer::offscreen(1350., 822., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "demo-suite");
    app.act(A::Report(1));
    assert!(!app.work.suites.open);
    snap(&mut g, &mut app, "demo-recheck");
}

#[test]
fn cancellation_or_suite_failure_prevents_the_next_scene() {
    let (rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    p.environments[0].vars[0].value = crate::demo::start(rt.handle()).unwrap();
    p.scenarios[0].data[0].insert("expectedTotal".into(), "0".into());
    let mut suite = p.suites[0].clone();
    let failed = rt.block_on(execute(p, &suite, CancellationToken::new(), false));
    assert_eq!(failed.len(), 1);
    assert!(!failed[0].passed);
    suite.stop_on_fail = false;
    let continued = rt.block_on(execute(p, &suite, CancellationToken::new(), false));
    assert!(continued[1].passed);
    assert_ne!(continued[0].run_id, failed[0].run_id);
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(
        rt.block_on(execute(p, &suite, cancellation, false))
            .is_empty()
    );
}

#[test]
fn timer_requires_confirmation_and_never_resumes_after_restore() {
    let (_rt, mut app) = fixture();
    app.act(A::OpenSuites);
    app.act(A::ScheduleSuite(0, 1));
    assert_eq!(app.work.modal, Some(Modal::Run));
    assert!(app.work.extra.contains("127.0.0.1"));
    assert!(!app.work.extra.contains("sku"));
    assert!(app.work.schedule.is_none());
    let mut g = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "timer-confirm");
    app.act(A::Dismiss);
    assert!(app.work.pending_suite.is_none());
    app.act(A::ScheduleSuite(0, 3));
    app.act(A::Confirm);
    assert_eq!(app.work.schedule.as_ref().unwrap().minutes, 3);
    assert!(app.work.running.is_none());
    app.act(A::Nav(0));
    snap(&mut g, &mut app, "timer-badge");
    assert!(app.io.hits.rect_of(&A::OpenSuites).is_some());
    app.work.restore();
    assert!(app.work.schedule.is_none());
}

#[test]
fn timer_skips_busy_or_missed_ticks_and_disarms_for_changed_inputs() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    w.review_suite(0, Some(2)).unwrap();
    w.confirm_suite().unwrap();
    w.dismiss();
    let next = w.schedule.as_ref().unwrap().due;
    assert!(w.scheduler_tick(next + Duration::from_secs(310)));
    assert!(w.running.is_none());
    let next = w.schedule.as_ref().unwrap().due;
    let token = CancellationToken::new();
    w.running = Some(token.clone());
    assert!(w.scheduler_tick(next));
    assert!(w.schedule.as_ref().unwrap().due > next);
    assert!(!token.is_cancelled());
    w.running = None;
    w.projects[0].reports.push(Report::default());
    w.check_schedule();
    assert!(w.schedule.is_some());
    w.projects[0].requests[0].url = "https://example.invalid/".into();
    w.check_schedule();
    assert!(w.schedule.is_none());
    w.review_suite(0, Some(5)).unwrap();
    w.projects[0].active_env.clear();
    assert!(w.confirm_suite().is_err());
    assert!(w.schedule.is_none());
}

#[test]
fn reject_unsafe_or_over_budget_schedules_before_the_first_step() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    assert!(w.review_suite(0, Some(1441)).is_err());
    assert!(w.review_suite(0, Some(0)).is_err());
    w.projects[0].environments.clear();
    assert!(w.review_suite(0, Some(1)).is_err());
    assert!(w.review_suite(0, None).is_ok());
    w.dismiss();
    let scene = &mut w.projects[0].scenarios[0];
    let id = scene.steps[0].clone();
    scene.steps = vec![id; 100];
    scene.options = vec![
        StepOptions {
            repeat: 100,
            ..Default::default()
        };
        100
    ];
    assert!(w.review_suite(0, None).unwrap_err().contains("10,000"));
    assert!(w.pending_suite.is_none());
    assert!(w.running.is_none());
}
