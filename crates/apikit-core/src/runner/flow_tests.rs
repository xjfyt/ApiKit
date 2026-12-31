use super::*;
use crate::{Dataset, StepCondition, StepOptions};
use std::sync::Mutex;

// A transport which never touches a socket. Return the call number as a
// sensitive capture so each iteration can inspect the previous one.
#[derive(Default)]
struct Trace {
    calls: Mutex<Vec<Vars>>,
    fail_at: Option<usize>,
}

impl Transport for Trace {
    async fn execute(
        &self,
        _: &Request,
        vars: &Vars,
        _: CancellationToken,
        _: Arc<http::Jar>,
    ) -> Response {
        let mut calls = self.calls.lock().unwrap();
        calls.push(vars.clone());
        Response {
            status: if self.fail_at == Some(calls.len()) {
                500
            } else {
                200
            },
            body: serde_json::json!({"token": format!("secret-{}", calls.len())}).to_string(),
            ..Response::default()
        }
    }
}

async fn trace(project: &Project, scene: &Scenario, network: &Trace) -> Report {
    run_with(
        project,
        scene,
        &Vars::new(),
        CancellationToken::new(),
        network,
    )
    .await
}

fn when(key: &str, op: &str, expected: &str) -> StepOptions {
    StepOptions {
        variable: key.into(),
        op: op.into(),
        expected: expected.into(),
        ..Default::default()
    }
}

fn condition(variable: &str, op: &str, expected: &str) -> StepCondition {
    StepCondition {
        variable: variable.into(),
        op: op.into(),
        expected: expected.into(),
    }
}

fn grouped(groups: Vec<Vec<StepCondition>>) -> StepOptions {
    StepOptions {
        op: "groups".into(),
        groups,
        ..Default::default()
    }
}

#[test]
fn group_preflight_bounds_both_levels_and_rejects_mixed_modes() {
    let c = condition("qty", "eq", "2");
    let max = grouped(vec![vec![c.clone(); 8]; 8]);
    assert!(validate_step(&max).is_ok());
    let mut mixed = when("sku", "exists", "");
    mixed.groups = vec![vec![c.clone()]];
    let mut stale = max.clone();
    stale.expected = "leftover".into();
    for mut option in [
        grouped(vec![]),
        grouped(vec![vec![]]),
        grouped(vec![vec![c.clone(); 9]]),
        grouped(vec![vec![c.clone()]; 9]),
        grouped(vec![vec![condition("sku", "", "")]]),
        grouped(vec![vec![condition("sku", "groups", "")]]),
        grouped(vec![vec![condition("{{sku}}", "ne", "")]]),
        mixed,
        stale,
    ] {
        assert!(validate_step(&option).is_err());
        option.disabled = true;
        assert!(validate_step(&option).is_err());
    }
    let old = when("sku", "exists", "");
    assert!(serde_json::to_value(old).unwrap().get("groups").is_none());
}

#[tokio::test]
async fn any_complete_group_matches_once_per_row_before_repeating() {
    let lookup = request("https://example.test", vec![capture("$.token", "alias")]);
    let price = request("https://example.test", vec![]);
    let rows = dataset("sku,qty\nA17,1\nB32,3\nA17,2\nB32,1").unwrap();
    let (project, mut scene) = scenario(vec![lookup, price], rows);
    let options = grouped(vec![
        vec![condition("sku", "eq", "A17"), condition("qty", "eq", "2")],
        vec![
            condition("alias", "contains", "secret-"),
            condition("sku", "eq", "B32"),
            condition("qty", "ne", "1"),
            condition("limit", "missing", ""),
        ],
        vec![condition("absent", "ne", "x")],
    ]);
    scene.options = vec![
        StepOptions::default(),
        StepOptions {
            repeat: 2,
            ..options
        },
    ];
    assert_eq!(planned_steps(&project, &scene).unwrap(), 12);
    let network = Trace::default();
    let report = trace(&project, &scene, &network).await;
    assert_eq!(
        states(&report),
        [
            "pass", "skip", "pass", "pass", "pass", "pass", "pass", "pass", "pass", "skip"
        ]
    );
    assert!(report.passed);
    assert_eq!(network.calls.lock().unwrap().len(), 8);
    assert!(!serde_json::to_string(&report).unwrap().contains("secret-"));
}

#[tokio::test]
async fn preflight_inspects_masked_operands_even_in_an_unused_alternative() {
    let (project, mut scene) = scenario(vec![request("https://example.test", vec![])], vec![]);
    let mut options = grouped(vec![
        vec![condition("unused", "missing", "")],
        vec![
            condition("q", "exists", ""),
            condition("alias", "ne", store::PRIVATE),
        ],
    ]);
    assert!(validate_step(&options).is_ok());
    scene.options.push(options.clone());
    let network = Trace::default();
    assert!(planned_steps(&project, &scene).is_err());
    assert!(!trace(&project, &scene, &network).await.passed);
    assert!(network.calls.lock().unwrap().is_empty());
    options.groups[1][1].expected = "other".into();
    options.groups[0][0] = condition("masked", "ne", "x");
    assert!(!options.matches(&Vars::from([("masked".into(), store::PRIVATE.into())])));
}

#[test]
fn conditions_use_raw_values_and_distinguish_empty_from_missing() {
    let vars = Vars::from([
        ("name".into(), "hello world".into()),
        ("blank".into(), String::new()),
        ("alias".into(), "{{name}}".into()),
        ("masked".into(), store::PRIVATE.into()),
    ]);
    let matched = |key, op, expected| when(key, op, expected).matches(&vars);
    assert!(matched("", "", ""));
    assert!(matched(" name ", "eq", "hello world"));
    assert!(matched("name", "ne", "HELLO WORLD"));
    assert!(matched("name", "contains", "lo w"));
    assert!(matched("blank", "exists", ""));
    assert!(matched("absent", "missing", ""));
    assert!(!matched("blank", "missing", ""));
    assert!(matched("alias", "eq", "{{name}}"));
    assert!(!matched("alias", "eq", "hello world"));
    for op in ["ne", "eq", "contains", "exists"] {
        assert!(!matched("absent", op, ""), "{op}");
        assert!(!matched("masked", op, ""), "{op}");
    }
}

#[test]
fn options_accept_legacy_defaults_but_reject_invalid_disabled_steps_and_dangling_entries() {
    let mut scene = Scenario {
        steps: vec!["a".into()],
        ..Default::default()
    };
    let p = Project::default();
    assert_eq!(planned_steps(&p, &scene).unwrap(), 1);
    let valid = StepOptions {
        disabled: true,
        delay_ms: 60_000,
        repeat: 100,
        ..when(&"a".repeat(256), "ne", "")
    };
    scene.options.push(valid.clone());
    assert!(validate_options(&scene).is_ok());
    assert_eq!(planned_steps(&p, &scene).unwrap(), 0);
    scene.options.push(valid.clone());
    assert!(validate_options(&scene).is_err());
    for invalid in [
        StepOptions {
            repeat: 101,
            ..valid.clone()
        },
        StepOptions {
            delay_ms: 60_001,
            ..valid
        },
        when("key", "unsupported", ""),
        when("   ", "exists", ""),
        when("{{key}}", "eq", ""),
        when("key\nname", "contains", ""),
        when(&"字".repeat(86), "missing", ""),
    ] {
        assert!(validate_step(&invalid).is_err());
    }
}

#[test]
fn preview_counts_linked_rows_and_repeated_waits_without_disabled_steps() {
    let mut probe = request("https://{{host}}/items", vec![capture("$.next", "host")]);
    probe.wait_ms = 11;
    let (mut p, mut s) = scenario(vec![probe], vec![]);
    p.datasets.push(Dataset {
        id: "shared".into(),
        rows: dataset("host\nwest.example.test\neast.example.test").unwrap(),
        ..Dataset::default()
    });
    s.dataset_id = "shared".into();
    s.steps.push("removed-disabled".into());
    s.options = vec![
        StepOptions {
            repeat: 3,
            delay_ms: 5,
            ..when("host", "contains", "west")
        },
        StepOptions {
            disabled: true,
            repeat: 100,
            delay_ms: 60_000,
            ..Default::default()
        },
    ];
    assert_eq!(planned_steps(&p, &s).unwrap(), 6);
    assert_eq!(planned_delay_ms(&p, &s).unwrap(), 30);
    assert_eq!(planned_wait_ms(&p, &s).unwrap(), 96);
    assert_eq!(
        destinations(&p, &s).unwrap(),
        BTreeSet::from([
            "https://west.example.test".into(),
            "https://east.example.test".into(),
            "动态或未解析地址".into(),
        ])
    );
    p.requests[0].wait_ms = u64::MAX;
    assert!(planned_wait_ms(&p, &s).is_err());
}

#[tokio::test]
async fn preflight_rejects_oversized_plans_and_masked_comparisons_before_sending() {
    let req = request("https://example.test", vec![]);
    let (project, mut scene) = scenario(vec![req], vec![Vars::new(); 100]);
    let network = Trace::default();
    scene.options = vec![StepOptions {
        repeat: 100,
        ..Default::default()
    }];
    assert_eq!(planned_steps(&project, &scene).unwrap(), 10_000);
    scene.data.push(Vars::new());
    assert!(planned_steps(&project, &scene).is_err());
    assert!(destinations(&project, &scene).is_err());
    assert_eq!(states(&trace(&project, &scene, &network).await), ["error"]);
    scene.steps.push(scene.steps[0].clone());
    scene.options = vec![StepOptions::default(), when("token", "ne", store::PRIVATE)];
    assert!(validate_options(&scene).is_ok());
    assert!(planned_steps(&project, &scene).is_err());
    assert!(planned_delay_ms(&project, &scene).is_err());
    assert!(planned_wait_ms(&project, &scene).is_err());
    let report = trace(&project, &scene, &network).await;
    assert_eq!(states(&report), ["error"]);
    assert!(!report.steps[0].error.contains(store::PRIVATE));
    assert!(network.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn repeated_steps_enter_once_refresh_local_assignments_and_isolate_captures_by_row() {
    let mut probe = request("https://example.test", vec![capture("$.token", "cursor")]);
    probe.pre.push(Row::new("local", "{{cursor}}"));
    let check = request("https://example.test", vec![]);
    let data = dataset("cursor\nstart\nother").unwrap();
    let (project, mut scene) = scenario(vec![probe, check], data);
    scene.options = vec![
        StepOptions {
            repeat: 2,
            delay_ms: 5,
            ..when("cursor", "eq", "start")
        },
        when("cursor", "eq", "secret-2"),
    ];
    let network = Trace::default();
    let start = tokio::time::Instant::now();
    let report = trace(&project, &scene, &network).await;
    assert!(start.elapsed() >= Duration::from_millis(10));
    assert!(report.duration_us.unwrap() >= 10_000);
    assert_eq!(states(&report), ["pass", "pass", "pass", "skip", "skip"]);
    assert!(report.passed);
    assert_eq!(report.steps[1].iteration, 1);
    assert_eq!((report.steps[2].iteration, report.steps[2].step), (0, 1));
    assert_eq!((report.steps[3].row, report.steps[3].step), (1, 0));
    let summary = serde_json::to_string(&report).unwrap();
    assert!(!summary.contains("secret-") && !summary.contains("other"));
    let seen = network.calls.lock().unwrap();
    assert_eq!(seen[0]["local"], "start");
    assert_eq!(seen[1]["local"], "secret-1");
    assert_eq!(seen[2]["cursor"], "secret-2");
    assert!(!seen[2].contains_key("local"));
}

#[tokio::test]
async fn entirely_bypassed_runs_never_pass_or_wait() {
    let (project, mut scene) = scenario(vec![request("", vec![])], vec![]);
    scene.steps.push("removed".into());
    scene.options = vec![
        StepOptions {
            repeat: 50,
            delay_ms: 60_000,
            ..when("absent", "ne", "private")
        },
        StepOptions {
            disabled: true,
            repeat: 50,
            delay_ms: 60_000,
            ..Default::default()
        },
    ];
    let network = Trace::default();
    let report = timeout(Duration::from_secs(1), trace(&project, &scene, &network))
        .await
        .unwrap();
    assert!(!report.passed);
    assert_eq!(states(&report), ["skip", "skip"]);
    assert_eq!(report.steps[0].error, "未满足执行条件");
    assert_eq!(report.steps[1].error, "步骤已停用");
    assert!(network.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_iteration_stops_the_repeat_and_respects_stop_on_fail() {
    let (project, mut scene) = scenario(
        vec![request("", vec![]), request("", vec![])],
        vec![Vars::new(); 2],
    );
    scene.options = vec![StepOptions {
        repeat: 3,
        ..Default::default()
    }];
    for stop in [true, false] {
        scene.stop_on_fail = stop;
        let network = Trace {
            fail_at: Some(2),
            ..Default::default()
        };
        let report = trace(&project, &scene, &network).await;
        assert!(!report.passed);
        assert_eq!(report.steps[1].iteration, 1);
        if stop {
            assert_eq!(states(&report), ["pass", "fail", "skip", "skip", "skip"]);
        } else {
            assert_eq!(
                states(&report),
                ["pass", "fail", "skip", "pass", "pass", "pass", "pass"]
            );
        }
    }
}

#[tokio::test]
async fn cancellation_during_step_delay_interrupts_the_wait_and_skips_all_io() {
    let (project, mut scene) = scenario(vec![request("", vec![]), request("", vec![])], vec![]);
    scene.options = vec![StepOptions {
        delay_ms: 60_000,
        repeat: 10,
        ..Default::default()
    }];
    let cancel = CancellationToken::new();
    let network = Trace::default();
    let vars = Vars::new();
    let run = run_with(&project, &scene, &vars, cancel.clone(), &network);
    tokio::pin!(run);
    assert!(timeout(Duration::from_millis(20), &mut run).await.is_err());
    cancel.cancel();
    let report = timeout(Duration::from_secs(1), run).await.unwrap();
    assert_eq!(states(&report), ["cancelled", "cancelled"]);
    assert!(!report.passed);
    assert!(network.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn duplicate_interface_ids_keep_their_own_conditions_over_real_loopback() {
    let (base, observed) = service(vec![
        (200, "", r#"{"next":"ready"}"#),
        (200, "", r#"{"next":"ready"}"#),
        (200, "", r#"{"next":"done"}"#),
    ])
    .await;
    let request = request(
        "{{baseUrl}}/status/{{state}}",
        vec![capture("$.next", "state")],
    );
    let (project, mut scene) = scenario(vec![request], vec![]);
    scene.steps = vec![scene.steps[0].clone(); 3];
    scene.options = vec![
        StepOptions {
            disabled: true,
            ..StepOptions::default()
        },
        StepOptions {
            repeat: 2,
            ..when("state", "eq", "new")
        },
        when("state", "eq", "ready"),
    ];
    let vars = Vars::from([("state".into(), "new".into()), ("baseUrl".into(), base)]);
    let report = run(&project, &scene, &vars, CancellationToken::new()).await;
    assert_eq!(states(&report), ["skip", "pass", "pass", "pass"]);
    assert!(report.passed);
    let requests = timeout(Duration::from_secs(2), observed)
        .await
        .unwrap()
        .unwrap();
    assert!(requests[0].starts_with("GET /status/new "));
    assert!(
        requests[1..]
            .iter()
            .all(|r| r.starts_with("GET /status/ready "))
    );
}
