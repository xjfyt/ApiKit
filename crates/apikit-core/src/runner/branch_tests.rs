use super::*;
use crate::{Response, Rule, StepCondition, StepOptions};
use std::sync::Mutex;

struct Call {
    name: String,
    cursor: Option<String>,
    jar: Arc<http::Jar>,
}

#[derive(Default)]
struct Trace {
    calls: Mutex<Vec<Call>>,
    fail: bool,
    cancel: bool,
    transport_error: bool,
    truncated: bool,
}

impl Transport for Trace {
    async fn execute(
        &self,
        req: &Request,
        vars: &Vars,
        cancel: CancellationToken,
        jar: Arc<http::Jar>,
    ) -> Response {
        self.calls.lock().unwrap().push(Call {
            name: req.id.clone(),
            cursor: vars.get("cursor").cloned(),
            jar,
        });
        if self.cancel {
            cancel.cancel();
        }
        Response {
            status: if self.fail { 500 } else { 200 },
            body: r#"{"next":"captured"}"#.into(),
            truncated: self.truncated,
            error: if self.transport_error {
                "读取中断".into()
            } else {
                String::new()
            },
            ..Default::default()
        }
    }
}

async fn execute(scene: &Scenario, trace: &Trace) -> Report {
    let mut project = Project::default();
    for id in &scene.steps {
        let mut req = Request {
            id: id.clone(),
            ..Request::new()
        };
        if id == "if" {
            req.rules.push(Rule {
                source: "json".into(),
                op: "capture".into(),
                path: "$.next".into(),
                capture: "cursor".into(),
                ..Default::default()
            });
        }
        project.requests.push(req);
    }
    run_with(
        &project,
        scene,
        &Vars::new(),
        CancellationToken::new(),
        trace,
    )
    .await
}

fn branches() -> Scenario {
    Scenario {
        steps: vec!["if".into(), "else".into(), "join".into()],
        options: vec![
            StepOptions {
                variable: "cursor".into(),
                op: "missing".into(),
                loop_steps: 2,
                loop_count: 2,
                ..Default::default()
            },
            StepOptions {
                op: "else".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

#[tokio::test]
async fn else_uses_the_entry_decision_but_next_cycle_sees_new_captures() {
    let mut scene = branches();
    scene.data = vec![Vars::new(); 2];
    scene.options[0].repeat = 2;
    scene.options[0].delay_ms = 1;
    let trace = Trace::default();
    let report = execute(&scene, &trace).await;
    assert!(report.passed, "{report:?}");
    assert!(report.duration_us.unwrap() >= 4_000);
    assert_eq!(report.steps.len(), 12);
    for (row, steps) in report.steps.chunks_exact(6).enumerate() {
        assert!(steps.iter().all(|s| s.row == row));
        assert_eq!(
            steps
                .iter()
                .map(|s| (s.step, s.cycle, s.iteration, s.state.as_str()))
                .collect::<Vec<_>>(),
            [
                (0, 1, 0, "pass"),
                (0, 1, 1, "pass"),
                (1, 1, 0, "skip"),
                (0, 2, 0, "skip"),
                (1, 2, 0, "pass"),
                (2, 0, 0, "pass"),
            ]
        );
    }
    let calls = trace.calls.lock().unwrap();
    assert_eq!(calls.len(), 8);
    assert!(!Arc::ptr_eq(&calls[0].jar, &calls[4].jar));
    for row in calls.chunks_exact(4) {
        assert!(row.iter().all(|c| Arc::ptr_eq(&row[0].jar, &c.jar)));
        assert_eq!(row[0].cursor, None);
        assert!(
            row[1..]
                .iter()
                .all(|c| c.cursor.as_deref() == Some("captured"))
        );
    }
}

#[tokio::test]
async fn group_fallback_repeats_only_for_an_unmatched_row() {
    let mut scene = branches();
    scene.options[0] = StepOptions {
        op: "groups".into(),
        groups: vec![vec![StepCondition {
            variable: "kind".into(),
            op: "eq".into(),
            expected: "lookup".into(),
        }]],
        ..Default::default()
    };
    scene.options[1].repeat = 2;
    scene.data = dataset("kind\nlookup\nfallback").unwrap();
    let trace = Trace::default();
    let report = execute(&scene, &trace).await;
    assert!(report.passed);
    let calls = trace.calls.lock().unwrap();
    assert_eq!(
        calls.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["if", "join", "else", "else", "join"]
    );
}

#[tokio::test]
async fn disabling_if_bypasses_both_branches_without_stopping_the_row() {
    let mut scene = branches();
    scene.options[0].disabled = true;
    scene.data = vec![
        Vars::new(),
        Vars::from([("cursor".into(), "present".into())]),
    ];
    let trace = Trace::default();
    let report = execute(&scene, &trace).await;
    assert!(report.passed);
    let calls = trace.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|c| c.name == "join"));
}

#[tokio::test]
async fn cancellation_and_failure_never_enter_else_or_a_later_cycle() {
    for cancel in [false, true] {
        let trace = Trace {
            fail: !cancel,
            cancel,
            ..Default::default()
        };
        let report = execute(&branches(), &trace).await;
        assert!(!report.passed);
        assert_eq!(
            report.steps[0].state,
            if cancel { "cancelled" } else { "fail" }
        );
        let calls = trace.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "if");
    }
}

#[tokio::test]
async fn masked_if_values_never_authorize_the_fallback() {
    let mut scene = branches();
    scene.data = vec![Vars::from([("cursor".into(), store::PRIVATE.into())])];
    let trace = Trace::default();
    let report = execute(&scene, &trace).await;
    assert!(report.passed);
    assert_eq!(report.steps[1].error, "未进入 ELSE 分支");
    let calls = trace.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "join");
}

#[tokio::test]
async fn invalid_spans_or_split_branches_fail_before_the_first_request() {
    let trace = Trace::default();
    let mut cases = Vec::new();
    for (steps, count) in [
        (0, 2),
        (2, 0),
        (2, 1),
        (2, 101),
        (usize::MAX, 2),
        (4, 2),
        (1, 2),
    ] {
        let mut scene = branches();
        scene.options[0].loop_steps = steps;
        scene.options[0].loop_count = count;
        cases.push(scene);
    }
    let mut overlap = branches();
    overlap.options[1] = StepOptions {
        loop_steps: 2,
        loop_count: 2,
        disabled: true,
        ..Default::default()
    };
    cases.push(overlap);
    let mut single = branches();
    single.options.remove(0);
    cases.push(single);
    let mut stale = branches();
    stale.options[1].expected = "unused".into();
    cases.push(stale);
    let mut chained = branches();
    chained.options[0].loop_steps = 3;
    chained.options.push(chained.options[1].clone());
    cases.push(chained);
    let mut unconditional = branches();
    unconditional.options[0] = StepOptions::default();
    cases.push(unconditional);
    let mut split = branches();
    split.options[0].loop_steps = 0;
    split.options[0].loop_count = 0;
    split.options[1].loop_steps = 1;
    split.options[1].loop_count = 2;
    cases.push(split);
    for scene in cases {
        assert!(validate_options(&scene).is_err(), "{scene:?}");
        let report = execute(&scene, &trace).await;
        assert_eq!(report.steps.len(), 1);
        assert_eq!(report.steps[0].state, "error");
    }
    assert!(trace.calls.lock().unwrap().is_empty());
}

#[test]
fn preflight_budgets_positions_requests_and_waits_for_every_cycle() {
    let mut scene = branches();
    scene.options[0].repeat = 3;
    scene.options[0].delay_ms = 7;
    scene.options[1].delay_ms = 5;
    scene.options.push(StepOptions {
        loop_steps: 1,
        loop_count: 3,
        ..Default::default()
    });
    scene.data = vec![Vars::new(); 2];
    let project = Project {
        requests: scene
            .steps
            .iter()
            .map(|id| Request {
                id: id.clone(),
                wait_ms: 11,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    assert_eq!(planned_positions_for_rows(&scene, 0).unwrap(), 7);
    assert_eq!(planned_positions(&project, &scene).unwrap(), 14);
    assert_eq!(planned_steps(&project, &scene).unwrap(), 22);
    assert_eq!(planned_delay_ms(&project, &scene).unwrap(), 104);
    assert_eq!(planned_wait_ms(&project, &scene).unwrap(), 104 + 22 * 11);
    scene.data = vec![Vars::new(); 1_000];
    assert_eq!(planned_positions(&project, &scene).unwrap(), 7_000);
    assert!(planned_steps(&project, &scene).is_err());
    scene.options.iter_mut().for_each(|o| o.disabled = true);
    assert_eq!(planned_steps(&project, &scene).unwrap(), 0);
    assert!(planned_positions_for_rows(&scene, 1_429).is_err());
    assert!(planned_positions_for_rows(&scene, usize::MAX).is_err());
    scene.data.resize(1_429, Vars::new());
    assert!(planned_steps(&project, &scene).is_err());
}

#[test]
fn mixed_disabled_positions_and_repeats_share_the_report_budget() {
    let mut scene = Scenario {
        steps: vec!["run".into(), "skip".into()],
        options: vec![
            StepOptions {
                loop_steps: 2,
                loop_count: 100,
                repeat: 99,
                ..Default::default()
            },
            StepOptions {
                disabled: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let project = Project::default();
    assert_eq!(planned_positions(&project, &scene).unwrap(), 200);
    assert_eq!(planned_steps(&project, &scene).unwrap(), 9_900);
    scene.options[0].repeat = 100;
    assert!(planned_steps(&project, &scene).is_err());
}

#[test]
fn a_later_capture_can_change_the_next_cycles_origin() {
    let mut scene = branches();
    scene.options[0].loop_steps = 3;
    scene.data = vec![Vars::from([("host".into(), "first.test".into())])];
    let project = Project {
        requests: vec![
            Request {
                id: "if".into(),
                url: "https://{{host}}/".into(),
                ..Default::default()
            },
            Request {
                id: "else".into(),
                url: "https://second.test".into(),
                ..Default::default()
            },
            Request {
                id: "join".into(),
                url: "https://second.test".into(),
                rules: vec![Rule {
                    op: "capture".into(),
                    capture: "host".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    assert_eq!(
        destinations(&project, &scene).unwrap(),
        BTreeSet::from([
            "https://first.test".into(),
            "https://second.test".into(),
            UNRESOLVED_ORIGIN.into(),
        ])
    );
}

#[tokio::test]
async fn incomplete_responses_keep_the_transport_error_without_contract_checks() {
    let project = Project {
        requests: vec![Request {
            id: "if".into(),
            validate_response: true,
            schema: r#"{"type":"string"}"#.into(),
            ..Request::new()
        }],
        ..Default::default()
    };
    for (truncated, expected) in [(true, "响应过大，无法完整校验"), (false, "读取中断")]
    {
        let trace = Trace {
            transport_error: !truncated,
            truncated,
            ..Default::default()
        };
        let report = run_with(
            &project,
            &branches(),
            &Vars::new(),
            CancellationToken::new(),
            &trace,
        )
        .await;
        assert!(!report.passed);
        let first = &report.steps[0];
        assert_eq!(first.state, "error");
        assert_eq!(first.error, expected);
        assert!(first.checks.is_empty());
        assert_eq!(trace.calls.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn failed_model_check_stops_the_row_without_recording_any_payload() {
    let scene = branches();
    let mut project = Project::default();
    for id in &scene.steps {
        project.requests.push(Request {
            id: id.clone(),
            validate_response: true,
            schema: r##"{"$ref":"#/components/schemas/Reply"}"##.into(),
            ..Request::new()
        });
    }
    for (kind, valid) in [("integer", false), ("string", true)] {
        project.models.insert(
            "Reply".into(),
            serde_json::json!({
                "type":"object", "properties":{"next":{"type":kind}}, "required":["next"]
            }),
        );
        let trace = Trace::default();
        let report = run_with(
            &project,
            &scene,
            &Vars::new(),
            CancellationToken::new(),
            &trace,
        )
        .await;
        assert_eq!(report.passed, valid, "{report:?}");
        let checks = &report.steps[0].checks;
        assert_eq!(checks.len(), 2);
        assert!(checks[0].passed);
        assert_eq!(checks[1].passed, valid);
        assert_eq!(trace.calls.lock().unwrap().len(), if valid { 3 } else { 1 });
        assert!(!serde_json::to_string(&report).unwrap().contains("captured"));
    }
}
