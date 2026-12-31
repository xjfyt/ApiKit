use super::*;

fn sample(i: usize, state: &str, duration_us: Option<u64>) -> Report {
    Report {
        id: format!("run-{i}"),
        scene_id: "quote".into(),
        name: "报价校验".into(),
        created: 1_798_700_000 - i as u64 * 1800,
        passed: state == "pass",
        duration_us,
        steps: vec![StepResult {
            state: state.into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn history_uses_only_stable_scene_ids_even_after_renames() {
    let mut reports = vec![sample(0, "pass", None), sample(1, "fail", None)];
    reports[1].scene_id = "other".into();
    assert!(History::from(&reports, "quote").is_none());
    reports[1].scene_id.clear();
    reports.push(reports[1].clone());
    assert!(History::from(&reports, "").is_none());
    assert!(History::from(&reports, "quote").is_none());
    reports[2].scene_id = "quote".into();
    reports[2].name = "场景旧名称".into();
    let history = History::from(&reports, "quote").unwrap();
    assert_eq!(history.rate(), "50%");
    assert_eq!(history.runs[0].report.name, "场景旧名称");
    assert_eq!(history.runs[1].report.id, "run-0");
}

#[test]
fn newest_runs_are_shown_from_left_to_right_with_same_second_ties() {
    let mut reports: Vec<_> = (0..LIMIT + 3).map(|i| sample(i, "pass", None)).collect();
    reports[1].created = reports[0].created;
    reports.swap(3, LIMIT + 2);
    let history = History::from(&reports, "quote").unwrap();
    let ids: Vec<_> = history.runs.iter().map(|r| r.report.id.clone()).collect();
    let expected: Vec<_> = (0..LIMIT).rev().map(|i| format!("run-{i}")).collect();
    assert_eq!(ids, expected);
    assert_eq!(history.rate(), "100%");
    assert!(history.visible(true).is_empty());
}

#[test]
fn incomplete_runs_and_missing_durations_have_separate_denominators() {
    let mut reports = vec![
        sample(0, "cancelled", Some(88)),
        sample(1, "skip", Some(99)),
    ];
    let no_results = History::from(&reports, "quote").unwrap();
    assert_eq!(no_results.rate(), "—");
    assert!(no_results.visible(true).is_empty());
    assert_eq!(mean(&no_results.visible(false)), None);

    let mut legacy = sample(2, "pass", None);
    legacy.steps[0].elapsed_ms = 95_000;
    reports.extend([
        legacy,
        sample(3, "error", Some(1800)),
        sample(4, "pass", Some(700)),
    ]);
    let history = History::from(&reports, "quote").unwrap();
    assert_eq!((history.passed, history.failed), (2, 1));
    assert_eq!(history.rate(), "66.7%");
    assert_eq!(mean(&history.visible(false)), Some((1250, 2)));
    assert_eq!(mean(&history.visible(true)), Some((1800, 1)));
}

#[test]
fn opening_a_point_rechecks_the_report_id_and_keeps_the_filter() {
    let mut auto = Automation::default();
    auto.open_report(0);
    auto.trend_failures = true;
    let mut project = Project {
        reports: vec![sample(0, "pass", None), sample(1, "fail", None)],
        ..Default::default()
    };
    let mut unrelated = sample(2, "fail", None);
    unrelated.scene_id = "other".into();
    project.reports.insert(0, unrelated);
    auto.report += 1;
    assert!(select_related(&mut auto, &project, "run-2").is_err());
    assert!(select_related(&mut auto, &project, "missing").is_err());
    assert_eq!(auto.report, 1);
    select_related(&mut auto, &project, "run-1").unwrap();
    assert_eq!(auto.report, 2);
    assert!(auto.trend_failures);
    project.reports.push(project.reports[1].clone());
    assert!(select_related(&mut auto, &project, "run-0").is_err());
    auto.open_scene(0);
    assert!(!auto.trend_failures);
    assert!(select_related(&mut auto, &project, "run-1").is_err());
}

#[test]
fn trend_filter_and_report_drilldown_work_in_compact_dark_mode() {
    use crate::tests::{fixture, snap};
    use folio_render::Renderer;
    let (_rt, mut app) = fixture();
    let p = &mut app.work.projects[0];
    let scene = &p.scenarios[0];
    p.reports.clear();
    for (i, ms) in [186, 272, 164, 253, 518, 388, 270, 206, 371, 294, 221, 336]
        .into_iter()
        .enumerate()
    {
        let state = if matches!(i, 1 | 4 | 8) {
            "fail"
        } else {
            "pass"
        };
        let mut report = sample(i, state, (i != 7).then_some(ms * 1000));
        report.scene_id = scene.id.clone();
        report.name = scene.name.clone();
        report.steps.clear();
        for (step, id) in scene.steps.iter().take(3).enumerate() {
            let request = p.requests.iter().find(|r| r.id == *id).unwrap();
            let passed = report.passed || step != 1;
            let status = if passed { 200 } else { 503 };
            report.steps.push(StepResult {
                step,
                state: if passed { "pass" } else { "fail" }.into(),
                request_id: id.clone(),
                name: request.name.clone(),
                status,
                elapsed_ms: ms / 4,
                checks: vec![apikit_core::Check {
                    label: "HTTP 状态码".into(),
                    expected: "200".into(),
                    actual: status.to_string(),
                    passed,
                }],
                ..Default::default()
            });
        }
        p.reports.push(report);
    }
    app.act(A::Nav(1));
    app.act(A::Report(0));
    let mut renderer = Renderer::offscreen(1350., 820., 1., WHITE, None, None).unwrap();
    snap(&mut renderer, &mut app, "report-trend");
    let point = |i: usize| view(Action::TrendReport(format!("run-{i}")));
    assert!(app.io.hits.rect_of(&point(0)).is_some());
    assert!(app.io.hits.rect_of(&point(7)).is_some());
    assert!(app.io.hits.rect_of(&view(Action::TrendFailures)).is_some());
    app.act(view(Action::TrendFailures));
    app.act(A::Theme(crate::theme::Mode::Dark));
    renderer.resize_offscreen(980., 660., 1.);
    snap(&mut renderer, &mut app, "report-trend-filter");
    assert!(app.io.hits.rect_of(&point(0)).is_none());
    assert!(app.io.hits.rect_of(&point(4)).is_some());
    assert!(app.io.hits.rect_of(&view(Action::Inspect(0))).is_some());
    app.act(view(Action::OnlyFailed));
    app.act(point(4));
    snap(&mut renderer, &mut app, "report-trend-failures-dark");
    assert_eq!(app.work.auto.report, 4);
    assert_eq!(app.work.auto.selected, Some(1));
    assert!(app.work.auto.trend_failures);
    assert!(!app.work.auto.only_failed);
    assert!(app.io.hits.rect_of(&view(Action::Inspect(1))).is_some());
}
