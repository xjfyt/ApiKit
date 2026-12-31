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
    let run = rt.block_on(execute(p, suite, CancellationToken::new(), Mode::Scheduled));
    assert_eq!(run.len(), 2);
    assert_eq!(run[0].suite_id, suite.id);
    assert_eq!(run[0].scene_id, suite.scene_ids[0]);
    assert_eq!(run[1].scene_id, suite.scene_ids[1]);
    assert!(!run[0].run_id.is_empty());
    assert_eq!(run[0].run_id, run[1].run_id);
    assert!(run.iter().all(|report| report.suite_parallelism == Some(1)));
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
    let failed = rt.block_on(execute(
        p,
        &suite,
        CancellationToken::new(),
        Mode::Manual(1),
    ));
    assert_eq!(failed.len(), 1);
    assert!(!failed[0].passed);
    suite.stop_on_fail = false;
    let continued = rt.block_on(execute(
        p,
        &suite,
        CancellationToken::new(),
        Mode::Manual(1),
    ));
    assert!(continued[1].passed);
    assert_ne!(continued[0].run_id, failed[0].run_id);
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(
        rt.block_on(execute(p, &suite, cancellation, Mode::Manual(1)))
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
fn model_edits_invalidate_a_pending_or_active_timer() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    w.review_suite(0, Some(2)).unwrap();
    w.projects[0]
        .models
        .insert("商品".into(), serde_json::json!(false));
    assert!(w.confirm_suite().is_err());
    w.review_suite(0, Some(2)).unwrap();
    w.confirm_suite().unwrap();
    w.dismiss();
    assert!(w.schedule.is_some());
    w.projects[0].models.clear();
    w.check_schedule();
    assert!(w.schedule.is_none());
}

#[test]
fn suite_budget_counts_disabled_positions_alongside_repeats_in_other_scenes() {
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    for scene in &mut w.projects[0].scenarios[..2] {
        scene.data.clear();
        scene.dataset_id.clear();
        scene.steps = vec![scene.steps[0].clone(); 2];
        scene.options = vec![
            StepOptions {
                loop_steps: 2,
                loop_count: 50,
                repeat: 100,
                ..Default::default()
            },
            StepOptions {
                disabled: true,
                ..Default::default()
            },
        ];
    }
    assert!(
        w.review_suite(0, None)
            .unwrap_err()
            .contains("每次套件运行最多 10,000")
    );
    assert!(w.pending_suite.is_none());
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
    suites::open(w);
    suites::apply(w, suites::Action::Parallelism(2)).unwrap();
    for scene in &mut w.projects[0].scenarios[..2] {
        scene.data.clear();
        scene.dataset_id.clear();
        scene.steps = vec![scene.steps[0].clone(); 60];
        scene.options = vec![
            StepOptions {
                repeat: 100,
                ..Default::default()
            };
            60
        ];
    }
    assert!(
        w.review_suite(0, None)
            .unwrap_err()
            .contains("每次套件运行最多 10,000")
    );
    assert!(w.pending_suite.is_none());
    assert!(w.running.is_none());
}

#[test]
fn manual_concurrency_is_reviewed_once_and_round_trips_with_the_batch() {
    let (rt, mut app) = fixture();
    app.work.projects[0].environments[0].vars[0].value = crate::demo::start(rt.handle()).unwrap();
    app.act(A::OpenSuites);
    let pick = |n| A::Suites(suites::Action::Parallelism(n));
    let suite = app.work.p().suites[0].clone();
    assert_eq!(app.work.suites.parallelism(&suite), 1);
    app.act(pick(2));
    assert!(!app.work.scene_dirty);
    assert_eq!(app.work.p().suites[0], suite);
    assert_eq!(app.work.suites.parallelism(&suite), 2);
    let mut g = Renderer::offscreen(1350., 822., 1., WHITE, None, None).unwrap();
    snap(&mut g, &mut app, "suite-parallel");
    assert!(app.io.hits.rect_of(&pick(2)).is_some());
    assert!(app.io.hits.rect_of(&pick(3)).is_none());
    app.act(A::RunSuite(0));
    assert!(app.work.extra.contains("并发"));
    assert!(app.work.extra.contains("写入"));
    assert_eq!(
        app.work.pending_suite.as_ref().unwrap().mode,
        Mode::Manual(2)
    );
    snap(&mut g, &mut app, "suite-parallel-confirm");
    app.act(A::Dismiss);
    app.work.suites.started(&suite, 2);
    let run = rt.block_on(execute(
        app.work.p(),
        &suite,
        CancellationToken::new(),
        Mode::Manual(2),
    ));
    assert_eq!(run.len(), 2);
    assert!(run.iter().all(|r| r.passed), "{run:?}");
    for (index, report) in run.iter().enumerate() {
        assert_eq!(report.scene_id, suite.scene_ids[index]);
        assert_eq!(report.suite_parallelism, Some(2));
        assert_eq!(report.created, run[0].created);
        assert_eq!(report.suite_duration_us, run[0].suite_duration_us);
        assert!(report.suite_duration_us.unwrap() >= report.duration_us.unwrap());
    }
    app.work.suites.finished();
    assert_eq!(app.work.suites.parallelism(&suite), 1);
    let encoded = serde_json::to_string(&run).unwrap();
    app.work.projects[0].reports = serde_json::from_str(&encoded).unwrap();
    app.work.restore();
    app.act(A::OpenSuites);
    assert_eq!(app.work.p().reports, run);
    snap(&mut g, &mut app, "suite-parallel-report");
    app.act(A::Theme(crate::theme::Mode::Dark));
    let mut compact = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
    app.act(pick(2));
    snap(&mut compact, &mut app, "suite-parallel-dark");
    app.act(A::ScheduleSuite(0, 1));
    assert!(app.work.extra.contains("串行"));
    assert_eq!(
        app.work.pending_suite.as_ref().unwrap().mode,
        Mode::Scheduled
    );
}

// Isolate SQLite in a child process without changing other tests' APIKIT_HOME.
#[test]
fn saved_batches_preserve_legacy_reports_and_order_across_projects() {
    const MARKER: &str = "APIKIT_TEST_BATCH_CHILD";
    let Some(nonce) = std::env::var_os(MARKER) else {
        let nonce = apikit_core::id();
        let dir = std::env::temp_dir().join(format!("apikit-batch-{nonce}"));
        std::fs::create_dir(&dir).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "scheduler::tests::saved_batches_preserve_legacy_reports_and_order_across_projects",
                "--nocapture",
            ])
            .env("APIKIT_HOME", &dir)
            .env(MARKER, nonce)
            .output();
        std::fs::remove_dir_all(&dir).unwrap();
        let child = child.unwrap();
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        return;
    };
    let dir = std::env::temp_dir().join(format!("apikit-batch-{}", nonce.to_string_lossy()));
    assert_eq!(std::env::var_os("APIKIT_HOME").unwrap(), dir.as_os_str());
    let (_rt, mut app) = fixture();
    let w = &mut app.work;
    let old: Report = serde_json::from_str(r#"{"id":"old","created":10,"passed":true}"#).unwrap();
    w.projects[0].reports.push(old.clone());
    let suite = w.p().suites[0].clone();
    let new = suite
        .scene_ids
        .iter()
        .map(|key| Report {
            id: apikit_core::id(),
            suite_id: suite.id.clone(),
            run_id: "run".into(),
            scene_id: key.clone(),
            created: 20,
            suite_duration_us: Some(180),
            suite_parallelism: Some(2),
            duration_us: Some(110),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    w.finish_suite(w.p().id.clone(), new.clone(), false)
        .unwrap();
    w.projects = apikit_core::store::load().unwrap();
    w.projects.push(Project {
        id: apikit_core::id(),
        ..Default::default()
    });
    w.project = 1;
    w.restore();
    assert!(w.p().reports.is_empty());
    w.project = 0;
    w.restore();
    assert_eq!(&w.p().reports[..2], new);
    assert_eq!(w.p().reports[2], old);
    assert_eq!(w.suites.parallelism(&suite), 1);
}
