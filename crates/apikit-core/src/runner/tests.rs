use super::*;
use crate::{Environment, Response, Row, Rule};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
    time::{Duration, timeout},
};

fn rule(source: &str, path: &str, op: &str, expected: &str) -> Rule {
    Rule {
        source: source.into(),
        path: path.into(),
        op: op.into(),
        expected: expected.into(),
        ..Default::default()
    }
}

fn capture(path: &str, name: &str) -> Rule {
    Rule {
        capture: name.into(),
        ..rule("json", path, "capture", "")
    }
}

#[test]
fn datasets_support_csv_with_quotes_bom_and_json_scalars() {
    let rows = dataset(
        "\u{feff}sku,qty,comment\r\nA17,2,\"line1,\r\nline2\"\r\nB,3,\"two \"\"quotes\"\"\"\r\n",
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["comment"], "line1,\r\nline2");
    assert_eq!(rows[1]["comment"], "two \"quotes\"");
    let rows = dataset(r#"[{"sku":"A17","qty":2,"vip":true,"note":null},{"qty":3,"x":{"a":"b"}}]"#)
        .unwrap();
    assert_eq!(rows[0]["qty"], "2");
    assert_eq!(rows[0]["vip"], "true");
    assert_eq!(rows[0]["note"], "null");
    assert_eq!(rows[1]["x"], r#"{"a":"b"}"#);
    assert_eq!(dataset(r#"{"x":"  "}"#).unwrap()[0]["x"], "  ");
    assert!(dataset("   ").unwrap().is_empty());
    for bad in ["[]", "[42]", "[{}", "a,\n1,2", "a,a\n1,2", "a,b", "a,b\n1"] {
        assert!(dataset(bad).is_err(), "should reject {bad}");
    }
}

#[test]
fn strict_json_values_and_malformed_paths() {
    let response = Response {
        body: r#"{"field":[null,123,"123",false],"中文.键":{"id":9007199254740993}}"#.into(),
        ..Default::default()
    };
    let rules = [
        rule("json", "$.field[0]", "exists", ""),
        rule("json", "$.field[0]", "eq", "null"),
        rule("json", "$.field[1]", "eq", "123"),
        rule("json", "$.field[2]", "eq", r#""123""#),
        rule("json", "$.field[3]", "type", "boolean"),
        rule("json", r#"$["中文.键"].id"#, "gt", "9007199254740992"),
    ];
    let (checks, _) = evaluate(&response, &rules, &Vars::new());
    assert!(checks.iter().all(|c| c.passed), "{checks:?}");
    let bad = [
        rule("json", "$.field[99]", "ne", "null"),
        rule("json", "$.field[0]", "eq", r#""null""#),
        rule("json", "$.field[2]", "eq", "123"),
        rule("json", "$.field[2]", "gt", "1"),
        rule("json", "$.field[1]", "eq", "{{missing}}"),
        rule("json", "$.field[*]", "exists", ""),
        rule("json", "$.field[-1]", "exists", ""),
        rule("json", "$.field[0]oops", "exists", ""),
        rule("json", "$.field", "unknown", ""),
    ];
    let (checks, _) = evaluate(&response, &bad, &Vars::new());
    assert!(checks.iter().all(|c| !c.passed), "{checks:?}");
}

#[test]
fn manual_assertions_are_atomic_and_hide_sensitive_fields() {
    let mut resp = Response {
        status: 404,
        elapsed_ms: 37,
        body: r#"{"token":"private-marker","total":4180}"#.into(),
        headers: vec![Row::new("Content-Type", "application/json")],
        ..Default::default()
    };
    let mut rules = vec![
        rule("header", "content-type", "contains", "json"),
        rule("time", "", "lt", "100"),
        rule("body", "", "contains", "4180"),
        rule("json", "$.token", "eq", "private-marker"),
        capture("$.token", "local"),
    ];
    let (checks, captures) = evaluate(&resp, &rules, &Vars::new());
    assert!(checks.iter().all(|c| c.passed));
    assert!(
        !serde_json::to_string(&checks)
            .unwrap()
            .contains("private-marker")
    );
    assert_eq!(captures["local"], "private-marker");
    rules.push(rule("json", "$.total", "eq", "{{expected}}"));
    let (checks, captures) = evaluate(
        &resp,
        &rules,
        &Vars::from([("expected".into(), "3980".into())]),
    );
    assert!(captures.is_empty());
    let diagnostic = checks.last().unwrap();
    assert_eq!(diagnostic.actual, "4180");
    assert_eq!(diagnostic.expected, "3980");
    assert!(!diagnostic.passed);
    resp.truncated = true;
    let (checks, captures) = evaluate(&resp, &rules, &Vars::new());
    assert!(captures.is_empty());
    assert!(checks.iter().skip(2).all(|c| !c.passed));
}

// Single-use, loopback-only fake service. Every reply closes its connection and
// the task returns the exact observed requests for order and isolation checks.
async fn service(
    replies: Vec<(u16, &'static str, &'static str)>,
) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut seen = Vec::new();
        for (status, extra, body) in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            while !raw.ends_with(b"\r\n\r\n") && raw.len() < 8192 {
                raw.push(stream.read_u8().await.unwrap());
            }
            seen.push(String::from_utf8(raw).unwrap());
            let reply = format!(
                "HTTP/1.1 {status} Result\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
        }
        seen
    });
    (base, task)
}

fn request(url: &str, rules: Vec<Rule>) -> Request {
    Request {
        url: url.into(),
        name: "Fixture".into(),
        rules,
        timeout_ms: 2000,
        ..Request::new()
    }
}
fn scenario(requests: Vec<Request>, data: Vec<Vars>) -> (Project, Scenario) {
    let scene = Scenario {
        steps: requests.iter().map(|r| r.id.clone()).collect(),
        data,
        ..Default::default()
    };
    (
        Project {
            requests,
            ..Default::default()
        },
        scene,
    )
}
fn states(report: &Report) -> Vec<&str> {
    report.steps.iter().map(|r| r.state.as_str()).collect()
}

#[tokio::test]
async fn data_rows_capture_values_isolate_cookies_and_skip_failed_dependencies() {
    let (base, server) = service(vec![
        (
            200,
            "Set-Cookie: item=A; Path=/\r\n",
            r#"{"items":[{"id":42}]}"#,
        ),
        (200, "", r#"{"sku":"A17","price":1990}"#),
        (200, "", r#"{"total":3980}"#),
        (200, "", r#"{"items":[]}"#),
        (200, "", r#"{"items":[{"id":77}]}"#),
        (200, "", r#"{"sku":"B44","price":1100}"#),
        (200, "", r#"{"total":2300}"#),
    ])
    .await;
    let data = dataset("sku,expected\nA17,3980\nmissing,0\nB44,2200").unwrap();
    let list = request(
        "{{base}}/items?sku={{sku}}",
        vec![capture("$.items[0].id", "itemId")],
    );
    let mut detail = request(
        "{{base}}/items/{{itemId}}",
        vec![
            rule("json", "$.sku", "eq", "{{code}}"),
            capture("$.price", "price"),
        ],
    );
    detail.pre.push(Row::new("code", "{{sku}}"));
    let quote = request(
        "{{base}}/quote?unit={{price}}",
        vec![rule("json", "$.total", "eq", "{{expected}}")],
    );
    let (mut project, scene) = scenario(vec![list, detail, quote], data);
    project.environments.push(Environment {
        id: "dev".into(),
        vars: vec![Row::new("base", base), Row::new("sku", "ignored")],
        ..Default::default()
    });
    project.active_env = "dev".into();
    let report = run(&project, &scene, &Vars::new(), CancellationToken::new()).await;
    assert_eq!(
        states(&report),
        [
            "pass", "pass", "pass", "fail", "skip", "skip", "pass", "pass", "fail"
        ],
        "{report:?}"
    );
    assert!(!report.passed);
    let last = &report.steps[8];
    assert_eq!((last.row, last.step), (2, 2));
    assert_eq!(last.checks.last().unwrap().expected, "2200");
    assert_eq!(last.checks.last().unwrap().actual, "2300");
    let seen = timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    for (i, path) in [
        "/items?sku=A17",
        "/items/42",
        "/quote?unit=1990",
        "/items?sku=missing",
        "/items?sku=B44",
        "/items/77",
        "/quote?unit=1100",
    ]
    .iter()
    .enumerate()
    {
        assert!(seen[i].starts_with(&format!("GET {path} ")), "{}", seen[i]);
    }
    assert!(seen[1].to_ascii_lowercase().contains("cookie: item=a"));
    assert!(
        seen[3..]
            .iter()
            .all(|r| !r.to_ascii_lowercase().contains("cookie:"))
    );
}

#[tokio::test]
async fn explicit_status_overrides_implicit_2xx_and_stop_on_fail_skips_rows() {
    let (base, server) = service(vec![(404, "", "{}"), (404, "", "{}")]).await;
    let (project, mut scene) = scenario(
        vec![
            request(&base, vec![rule("status", "", "eq", "404")]),
            request(&base, vec![]),
        ],
        vec![Vars::new(), Vars::new()],
    );
    scene.stop_on_fail = true;
    let report = run(&project, &scene, &Vars::new(), CancellationToken::new()).await;
    assert_eq!(states(&report), ["pass", "fail", "skip", "skip"]);
    assert_eq!(report.steps[0].checks.len(), 1);
    assert_eq!(report.steps[1].checks[0].expected, "2xx");
    server.await.unwrap();
}

#[tokio::test]
async fn missing_references_and_empty_scenarios_do_not_pass() {
    let mut scene = Scenario::default();
    let p = Project::default();
    assert!(
        !run(&p, &scene, &Vars::new(), CancellationToken::new())
            .await
            .passed
    );
    scene.steps = vec!["gone".into(), "later".into()];
    assert_eq!(
        states(&run(&p, &scene, &Vars::new(), CancellationToken::new()).await),
        ["error", "skip"]
    );
}

#[tokio::test]
async fn cancellation_during_response_prevents_later_steps() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (project, scene) = scenario(vec![request(&base, vec![]), request(&base, vec![])], vec![]);
    let cancel = CancellationToken::new();
    let handle = cancel.clone();
    let running = tokio::spawn(async move { run(&project, &scene, &Vars::new(), handle).await });
    let _socket = timeout(Duration::from_secs(3), listener.accept())
        .await
        .unwrap()
        .unwrap();
    cancel.cancel();
    let report = timeout(Duration::from_secs(2), running)
        .await
        .unwrap()
        .unwrap();
    assert!(!report.passed);
    assert_eq!(states(&report), ["cancelled", "cancelled"]);
}

#[tokio::test]
async fn preflight_and_wait_cancellation_never_reach_server() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (mut project, scene) = scenario(
        vec![request(
            &base,
            vec![rule("json", "$.id", "eq", "{{not_supplied}}")],
        )],
        vec![],
    );
    let report = run(&project, &scene, &Vars::new(), CancellationToken::new()).await;
    assert_eq!(states(&report), ["error"]);
    assert!(report.steps[0].error.contains("not_supplied"));

    project.requests[0].rules.clear();
    project.requests[0].wait_ms = 5000;
    let cancel = CancellationToken::new();
    let handle = cancel.clone();
    let running = tokio::spawn(async move { run(&project, &scene, &Vars::new(), handle).await });
    assert!(
        timeout(Duration::from_millis(80), listener.accept())
            .await
            .is_err()
    );
    cancel.cancel();
    let report = timeout(Duration::from_secs(2), running)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(states(&report), ["cancelled"]);
}

#[tokio::test]
async fn successful_report_does_not_publish_private_captures_or_private_environment_values() {
    let (base, server) = service(vec![
        (200, "", r#"{"token":"private-marker"}"#),
        (200, "", r#"{"copy":"private-marker","copy2":"env-marker"}"#),
    ])
    .await;
    let (mut project, scene) = scenario(
        vec![
            request(&base, vec![capture("$.token", "alias")]),
            request(
                &base,
                vec![
                    rule("json", "$.copy", "eq", "{{alias}}"),
                    rule("json", "$.copy2", "eq", "{{other}}"),
                ],
            ),
        ],
        vec![],
    );
    project.environments.push(Environment {
        vars: vec![Row {
            secret: true,
            ..Row::new("other", "env-marker")
        }],
        ..Default::default()
    });
    let report = run(&project, &scene, &Vars::new(), CancellationToken::new()).await;
    assert!(report.passed, "{report:?}");
    let json = serde_json::to_string(&report).unwrap();
    assert!(!json.contains("private-marker"));
    assert!(!json.contains("env-marker"));
    server.await.unwrap();
}

#[path = "linked_tests.rs"]
mod linked;

#[path = "flow_tests.rs"]
mod flow;
