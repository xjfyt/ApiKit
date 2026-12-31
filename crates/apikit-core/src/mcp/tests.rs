use super::*;
use crate::{Project, Report, Request, Row, Scenario, StepOptions, StepResult, Suite, Vars};
use std::time::Duration;

fn packet(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

async fn exchange(frames: Vec<Value>, access: Access) -> Vec<Value> {
    let body = frames
        .into_iter()
        .map(|v| v.to_string() + "\n")
        .collect::<String>();
    let mut wire = Vec::new();
    drive(BufReader::new(body.as_bytes()), &mut wire, access)
        .await
        .unwrap();
    String::from_utf8(wire)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn read_only_protocol_and_notification_silence() {
    let frames = vec![
        packet(0, "tools/list", json!({})),
        packet(1, "initialize", json!({"protocolVersion":"2025-06-18"})),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        packet(2, "tools/list", json!({})),
        packet(3, "tools/call", json!({"name":"save_request"})),
        json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"create_project","arguments":{"name":"ignored"}}}),
        packet(4, "ping", json!({})),
    ];
    let messages = exchange(frames, Access::default()).await;
    assert_eq!(messages.len(), 5);
    assert_eq!(messages[0]["error"]["code"], -32002);
    assert_eq!(messages[1]["result"]["protocolVersion"], "2025-06-18");
    let tools = messages[2]["result"]["tools"].as_array().unwrap();
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true)
    );
    assert_eq!(messages[3]["error"]["code"], -32602);
    assert_eq!(messages[4]["result"], json!({}));
}

#[tokio::test]
async fn curl_preview_is_private_and_preserves_structured_content() {
    let frames = vec![
        packet(1, "initialize", json!({"protocolVersion":"unknown"})),
        packet(
            2,
            "tools/call",
            json!({"name":"preview_curl","arguments":{"curl":"curl https://example.test/private-path?token=hidden-marker -H 'Cookie: sid=hidden-marker' --data-raw hidden-marker"}}),
        ),
    ];
    let messages = exchange(frames, Access::default()).await;
    assert_eq!(messages[0]["result"]["protocolVersion"], VERSIONS[0]);
    let result = &messages[1]["result"];
    assert_eq!(result["isError"], false);
    let data = &result["structuredContent"];
    assert_eq!(data["preview"]["method"], "POST");
    assert_eq!(data["has_private_inputs"], true);
    assert_eq!(data.to_string(), result["content"][0]["text"]);
    assert!(!result.to_string().contains("hidden-marker"));
    assert!(!result.to_string().contains("private-path"));
}

#[tokio::test]
async fn malformed_and_oversized_frames_are_bounded() {
    let mut body = b"not JSON\n".to_vec();
    body.resize(MAX_LINE + 100, b' ');
    let mut wire = Vec::new();
    drive(
        BufReader::new(body.as_slice()),
        &mut wire,
        Access::default(),
    )
    .await
    .unwrap();
    let result = String::from_utf8(wire).unwrap();
    assert!(result.contains("-32700"));
    assert!(result.contains("1 MiB"));
}

#[test]
fn scoped_tools_and_strict_updates() {
    let access = Access {
        project: Some("A".into()),
        write: true,
        origins: vec![],
    };
    let schemas = tools::schema(&access);
    assert!(
        schemas
            .iter()
            .all(|t| t["name"] != "create_project" && t["name"] != "run_request")
    );
    let save = &schemas
        .iter()
        .find(|v| v["name"] == "save_request")
        .unwrap()["inputSchema"];
    let args = json!({"revision":2,"project_id":"A","name":"Example","url":"https://example.test","expected_status":204});
    assert!(tools::valid(save, &args));
    for bad in [
        json!({"revision":2,"project_id":"A","file":"/dev/null"}),
        json!({"revision":2,"project_id":"A","body_kind":"binary"}),
        json!({"revision":-1,"project_id":"A"}),
        json!({"revision":2,"project_id":"A","headers":{"test":7}}),
    ] {
        assert!(!tools::valid(save, &bad));
    }
    let mut p = Project {
        id: "A".into(),
        revision: 2,
        ..Default::default()
    };
    assert!(tools::selected(&access, vec![p.clone()], &args).is_ok());
    assert!(
        tools::selected(
            &access,
            vec![Project {
                id: "B".into(),
                ..Default::default()
            }],
            &json!({"project_id":"B"})
        )
        .is_err()
    );
    assert!(tools::check_revision(&p, &json!({"revision":1})).is_err());
    let saved = tools::modify(&mut p, "save_request", &args).unwrap();
    assert_eq!(p.requests[0].rules[0].expected, "204");
    tools::modify(
        &mut p,
        "save_request",
        &json!({"request_id":saved["id"],"name":"Patched"}),
    )
    .unwrap();
    assert_eq!(p.requests.len(), 1);
    assert_eq!(p.requests[0].name, "Patched");
    assert_eq!(p.requests[0].url, "https://example.test");
    assert!(
        tools::modify(
            &mut p,
            "import_curl",
            &json!({"name":"Bad","curl":"curl -F file=@missing https://example.test"})
        )
        .is_err()
    );
    assert!(
        tools::modify(
            &mut p,
            "save_request",
            &json!({"request_id":saved["id"],"headers":{"Authorization":"Bearer private-marker"}})
        )
        .is_err()
    );
    assert!(p.requests[0].headers.is_empty());
}

#[test]
fn request_patch_checks_the_linked_model_before_writing() {
    let mut p: Project = serde_json::from_value(json!({
        "models":{"Item":{"properties":{"pin":{"writeOnly":true}}}},
        "requests":[{"id":"a","name":"商品","url":"https://example.test","body_kind":"json",
            "request_schema":r##"{"$ref":"#/components/schemas/Item"}"##}]
    }))
    .unwrap();
    let args = |body: &str| json!({"request_id":"a","body":body});
    let public = r#"{"title":"商品","pin":"{{value}}"}"#;
    tools::modify(&mut p, "save_request", &args(public)).unwrap();
    assert!(tools::modify(&mut p, "save_request", &args(r#"{"pin":"MARKER"}"#)).is_err());
    assert_eq!(p.requests[0].body, public);
}

#[test]
fn request_patch_respects_module_and_quick_request_ownership() {
    let mut p: Project = serde_json::from_value(json!({
        "modules":[{"id":"sales","name":"销售"}],
        "requests":[
          {"id":"a","module_id":"sales","name":"出库","url":"https://example.test"},
          {"id":"b","module_id":"sales","name":"入库","url":"https://example.test","quick":true}
        ]
    }))
    .unwrap();
    tools::modify(
        &mut p,
        "save_request",
        &json!({"request_id":"a","folder":"订单"}),
    )
    .unwrap();
    tools::modify(
        &mut p,
        "save_request",
        &json!({"request_id":"b","name":"调试"}),
    )
    .unwrap();
    assert!(p.folders.is_empty());
    assert_eq!(p.modules[0].folders, ["订单"]);
    assert_eq!(p.requests[0].module_id, "sales");
    assert!(p.requests[1].quick);
}

#[test]
fn guard_pins_origins_blocks_files_and_disables_redirects() {
    let access = Access {
        origins: vec!["https://example.test".into()],
        ..Default::default()
    };
    let vars = Vars::from([("baseUrl".into(), "https://example.test/api/".into())]);
    for bad in [
        "*",
        "https://*.test",
        "https://example.test/path",
        "https://user:pw@example.test",
        "file:///tmp/",
        "https://example.test?query=bad",
    ] {
        assert!(tools::origin_setting(bad).is_err())
    }
    let mut req = Request {
        url: "{{baseUrl}}/items/{{id}}".into(),
        follow: true,
        ..Request::new()
    };
    let checked = tools::guarded(&req, &vars, &access).unwrap();
    assert_eq!(checked.url, "https://example.test/api/items/{{id}}");
    assert!(!checked.follow);
    for bad in [
        "http://example.test",
        "https://example.test:444",
        "https://example.test.other",
        "https://{{host}}/x",
        "{{baseUrl}}.other/x",
        "//other.test",
        "https://user@example.test",
        "file:///tmp/input",
    ] {
        req.url = bad.into();
        assert!(tools::guarded(&req, &vars, &access).is_err(), "{bad}");
    }
    req.url = "/items".into();
    req.body_kind = "binary".into();
    assert!(tools::guarded(&req, &vars, &access).is_err());
    req.body_kind = "multipart".into();
    req.form.push(Row {
        file: true,
        ..Default::default()
    });
    assert!(tools::guarded(&req, &vars, &access).is_err());
}

#[test]
fn report_never_includes_values_or_error_text() {
    let run = Report {
        scene_id: "scene".into(),
        suite_id: "suite".into(),
        run_id: "run".into(),
        suite_duration_us: Some(123_456),
        suite_parallelism: Some(3),
        steps: vec![StepResult {
            iteration: 2,
            cycle: 2,
            checks: vec![crate::Check {
                actual: "hidden".into(),
                expected: "hidden".into(),
                label: "hidden".into(),
                passed: false,
            }],
            error: "hidden".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let result = tools::report(&run);
    assert!(!result.to_string().contains("hidden"));
    assert_eq!(result["scene_id"], "scene");
    assert_eq!(result["suite_id"], "suite");
    assert_eq!(result["run_id"], "run");
    assert_eq!(result["suite_duration_us"], 123_456);
    assert_eq!(result["suite_parallelism"], 3);
    assert_eq!(result["steps"][0]["iteration"], 3);
    assert_eq!(result["steps"][0]["cycle"], 2);
    assert_eq!(result["steps"][0]["failed_checks"], json!([1]));
}

#[test]
fn preflight_counts_disabled_loop_positions_separately_from_requests() {
    let request = Request::new();
    let mut scene = Scenario {
        steps: vec![request.id.clone(); 2],
        data: vec![Vars::new(); 2],
        options: vec![
            StepOptions {
                loop_steps: 2,
                loop_count: 25,
                ..Default::default()
            },
            StepOptions {
                disabled: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let project = Project {
        requests: vec![request],
        ..Default::default()
    };
    assert!(tools::preflight(&project, &scene).is_ok());
    scene.options[0].loop_count = 26;
    assert_eq!(crate::runner::planned_steps(&project, &scene).unwrap(), 52);
    assert!(
        tools::preflight(&project, &scene)
            .unwrap_err()
            .contains("100")
    );
    scene.options[0].loop_count = 25;
    scene.options[0].repeat = 3;
    assert!(
        tools::preflight(&project, &scene)
            .unwrap_err()
            .contains("100")
    );
}

#[test]
fn scenario_preflight_counts_repeats_conditions_and_all_configured_waits() {
    let mut project = Project {
        requests: vec![Request {
            id: "a".into(),
            wait_ms: 200,
            ..Request::new()
        }],
        ..Default::default()
    };
    let mut scene = Scenario {
        steps: vec!["a".into()],
        data: vec![Vars::new(); 2],
        options: vec![StepOptions {
            variable: "item".into(),
            op: "exists".into(),
            repeat: 50,
            delay_ms: 999,
            ..Default::default()
        }],
        ..Default::default()
    };
    // A condition that happens to be false for both rows must still count.
    assert!(tools::preflight(&project, &scene).is_ok());
    scene.options[0].delay_ms = 1_000;
    assert!(
        tools::preflight(&project, &scene)
            .unwrap_err()
            .contains("120")
    );
    scene.options[0].delay_ms = 0;
    scene.options[0].repeat = 51;
    assert!(
        tools::preflight(&project, &scene)
            .unwrap_err()
            .contains("100")
    );
    scene.options[0].repeat = 0;
    project.requests[0].wait_ms = u64::MAX;
    assert!(tools::preflight(&project, &scene).is_err());
    project.requests[0].wait_ms = 0;
    scene.options[0].op = "bad".into();
    assert!(tools::preflight(&project, &scene).is_err());
    scene.options[0] = StepOptions {
        disabled: true,
        ..Default::default()
    };
    assert!(tools::preflight(&project, &scene).is_err());
    scene.steps.push("a".into());
    assert!(tools::preflight(&project, &scene).is_ok());
    scene.data.resize(51, Vars::new());
    assert!(tools::preflight(&project, &scene).is_err());
}

// Test in a child process with an isolated database, without changing any
// shared environment variables in the parallel Rust test harness.
#[test]
fn isolated_saved_request_and_scenario() {
    if std::env::var_os("APIKIT_TEST_MCP_CHILD").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "mcp::tests::isolated_saved_request_and_scenario",
                "--nocapture",
            ])
            .env("APIKIT_HOME", dir.path())
            .env("APIKIT_TEST_MCP_CHILD", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(dir.path().join("apikit.sqlite3").is_file());
        return;
    }
    assert!(std::env::var_os("APIKIT_HOME").is_some());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), roundtrip())
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), contract_roundtrip())
            .await
            .unwrap();
    });
}

async fn roundtrip() {
    use tokio::{io::AsyncReadExt, net::TcpListener};
    let host = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", host.local_addr().unwrap());
    let acc = Access {
        origins: vec![origin.clone()],
        write: true,
        project: None,
    };
    let invoke = async |name: &str, args: Value| {
        let catalog = tools::schema(&acc);
        let spec = &catalog.iter().find(|r| r["name"] == name).unwrap()["inputSchema"];
        assert!(tools::valid(spec, &args));
        tools::call(&acc, name, &args, CancellationToken::new()).await
    };
    let p = invoke("create_project", json!({"name":"Sandbox"}))
        .await
        .unwrap();
    let saved = invoke(
        "import_curl",
        json!({
            "project_id":p["id"],"revision":p["revision"],"name":"sample",
            "curl":format!("curl {origin}/sample")
        }),
    )
    .await
    .unwrap();
    let id = &saved["saved"]["id"];
    let scene = invoke(
        "create_scenario",
        json!({"project_id":p["id"],"revision":saved["revision"],"name":"Smoke","steps":[id]}),
    )
    .await
    .unwrap();
    let mut req = json!({"project_id":p["id"],"request_id":id,"revision":saved["revision"]});
    assert!(invoke("run_request", req.clone()).await.is_err());
    assert!(
        tokio::time::timeout(Duration::from_millis(50), host.accept())
            .await
            .is_err()
    );
    let service = tokio::spawn(async move {
        for path in [
            "/sample", "/sample", "/first", "/first", "/second", "/second",
        ] {
            let (mut conn, _) = host.accept().await.unwrap();
            let mut data = [0; 2048];
            let n = conn.read(&mut data).await.unwrap();
            assert!(data[..n].starts_with(format!("GET {path} ").as_bytes()));
            conn.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nhidden",
            )
            .await
            .unwrap();
        }
        host
    });
    req["revision"] = scene["revision"].clone();
    let single = invoke("run_request", req.clone()).await.unwrap();
    assert_eq!(single["status"], 200);
    assert_eq!(single.get("response_valid"), Some(&Value::Null));
    assert_eq!(single["checks"], 0);
    assert!(!single.to_string().contains("hidden"));
    let run = invoke(
        "run_scenario",
        json!({
            "project_id":p["id"],"revision":scene["revision"],"scenario_id":scene["saved"]["id"]
        }),
    )
    .await
    .unwrap();
    assert_eq!(run["passed"], true);
    assert_eq!(run["steps"][0]["cycle"], 0);
    assert!(!run.to_string().contains("hidden"));
    let mut project = crate::store::load().unwrap().remove(0);
    project.modules.push(crate::Module {
        id: "stock".into(),
        ..Default::default()
    });
    project.requests.push(Request {
        id: "q".into(),
        module_id: "stock".into(),
        quick: true,
        url: format!("{origin}/{{{{sku}}}}"),
        ..Request::new()
    });
    project.scenarios[0].steps = vec!["q".into()];
    project.scenarios[0].dataset_id = "set".into();
    project.datasets.push(crate::Dataset {
        id: "set".into(),
        rows: vec![Vars::default(); 101],
        ..Default::default()
    });
    crate::store::save(&mut project).unwrap();
    let mut args = json!({"project_id":p["id"],"revision":project.revision,"scenario_id":scene["saved"]["id"]});
    assert!(
        invoke("run_scenario", args.clone())
            .await
            .unwrap_err()
            .contains("100")
    );
    project.datasets[0].rows.clear();
    crate::store::save(&mut project).unwrap();
    let list = invoke("list_scenarios", json!({"project_id":p["id"]}))
        .await
        .unwrap();
    assert_eq!(list["scenarios"][0]["rows"], 0);
    assert_eq!(
        list["scenarios"][0].get("planned_positions"),
        Some(&Value::Null)
    );
    args["revision"] = json!(project.revision);
    assert!(
        invoke("run_scenario", args.clone())
            .await
            .unwrap_err()
            .contains("dataset")
    );
    project.datasets[0].rows = ["first", "second"]
        .map(|value| Vars::from([("sku".into(), value.into())]))
        .to_vec();
    project.requests.push(Request {
        id: "disabled".into(),
        url: "https://example.test/unused".into(),
        ..Request::new()
    });
    project.scenarios[0]
        .steps
        .extend(["q".into(), "disabled".into()]);
    project.scenarios[0].options = vec![
        StepOptions {
            repeat: 2,
            delay_ms: 1,
            ..Default::default()
        },
        StepOptions {
            op: "groups".into(),
            groups: vec![vec![crate::StepCondition {
                variable: "hidden-condition-key".into(),
                op: "eq".into(),
                expected: "hidden-condition-value".into(),
            }]],
            ..Default::default()
        },
        StepOptions {
            disabled: true,
            repeat: 100,
            delay_ms: 60_000,
            ..Default::default()
        },
    ];
    project.suites.push(Suite {
        id: "s".into(),
        name: "Daily".into(),
        scene_ids: vec![project.scenarios[0].id.clone()],
        stop_on_fail: true,
    });
    crate::store::save(&mut project).unwrap();
    let list = invoke("list_requests", json!({"project_id":p["id"]}))
        .await
        .unwrap();
    assert_eq!(list["requests"][1]["module_id"], "stock");
    assert_eq!(list["requests"][1]["quick"], true);
    assert_eq!(list["requests"][1]["has_request_schema"], false);
    assert_eq!(list["requests"][1]["has_response_schema"], false);
    assert_eq!(list["requests"][1]["validate_response"], false);
    let list = invoke("list_scenarios", json!({"project_id":p["id"]}))
        .await
        .unwrap();
    assert_eq!(list["scenarios"][0]["rows"], 2);
    assert_eq!(list["scenarios"][0]["planned_positions"], 6);
    assert_eq!(list["scenarios"][0]["planned_steps"], 6);
    assert_eq!(list["scenarios"][0]["planned_wait_ms"], 4);
    assert_eq!(list["scenarios"][0]["execution"][0]["repeat"], 2);
    assert_eq!(list["scenarios"][0]["execution"][0]["loop_steps"], 0);
    assert_eq!(list["scenarios"][0]["execution"][0]["loop_count"], 0);
    assert_eq!(list["scenarios"][0]["execution"][0]["is_else"], false);
    assert_eq!(list["scenarios"][0]["execution"][1]["conditional"], true);
    assert_eq!(list["scenarios"][0]["execution"][2]["disabled"], true);
    assert_eq!(list["suites"][0]["scene_ids"][0], scene["saved"]["id"]);
    assert_eq!(list["suites"][0]["stop_on_fail"], true);
    assert!(!list.to_string().contains("hidden-condition"));
    assert!(!list.to_string().contains("first"));
    args["revision"] = json!(project.revision);
    let run = invoke("run_scenario", args).await.unwrap();
    assert_eq!(run["passed"], true);
    assert_eq!(run["total"], 8);
    assert_eq!(run["steps"][1]["iteration"], 2);
    assert_eq!(run["steps"][2]["state"], "skip");
    assert_eq!(run["steps"][3]["state"], "skip");
    assert!(!run.to_string().contains("hidden-condition"));
    req["revision"] = json!(project.revision);
    let host = service.await.unwrap();
    // Leave the next request open, cancel it through stdio and check that
    // ping stays responsive. A cancelled request must not produce a result.
    let (mut client, server) = tokio::io::duplex(8192);
    let (reader, writer) = tokio::io::split(server);
    let server = tokio::spawn(drive(BufReader::new(reader), writer, acc));
    write(
        &mut client,
        packet(1, "initialize", json!({"protocolVersion":VERSIONS[0]})),
    )
    .await
    .unwrap();
    write(
        &mut client,
        packet(
            2,
            "tools/call",
            json!({"name":"run_request","arguments":req}),
        ),
    )
    .await
    .unwrap();
    let (mut connection, _) = host.accept().await.unwrap();
    let mut bytes = [0; 2048];
    assert!(connection.read(&mut bytes).await.unwrap() > 0);
    write(
        &mut client,
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2}}),
    )
    .await
    .unwrap();
    write(&mut client, packet(3, "ping", json!({})))
        .await
        .unwrap();
    // The client shuts the HTTP socket before stdin closes.
    let _ = connection.read_to_end(&mut Vec::new()).await;
    client.shutdown().await.unwrap();
    let mut wire = String::new();
    client.read_to_string(&mut wire).await.unwrap();
    let ids = wire
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["id"]
                .as_u64()
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(ids, [1, 3]);
    server.await.unwrap().unwrap();
}

async fn contract_roundtrip() {
    let host = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", host.local_addr().unwrap());
    // One single request, two ELSE visits, then a failed validation on both
    // paths. The failed scenario must skip the second visit.
    let service = tokio::spawn(async move {
        for _ in 0..5 {
            let (mut conn, _) = host.accept().await.unwrap();
            let mut data = [0; 2048];
            assert!(conn.read(&mut data).await.unwrap() > 0);
            let body = r#"{"hidden-field":"hidden-value"}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            conn.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    let request = Request {
        url: format!("{origin}/contract"),
        request_schema: json!({"description":"hidden-request"}).to_string(),
        schema: json!({"$ref":"#/components/schemas/hidden-model"}).to_string(),
        validate_response: true,
        rules: vec![crate::Rule {
            source: "status".into(),
            op: "eq".into(),
            expected: "200".into(),
            ..Default::default()
        }],
        ..Request::new()
    };
    let scene = Scenario {
        id: crate::id(),
        steps: vec![request.id.clone(); 2],
        options: vec![
            StepOptions {
                op: "eq".into(),
                variable: "hidden-condition".into(),
                expected: "hidden-literal".into(),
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
    };
    let mut project = Project {
        id: crate::id(),
        requests: vec![request],
        scenarios: vec![scene],
        ..Default::default()
    };
    let access = Access {
        origins: vec![origin],
        ..Default::default()
    };
    let invoke = async |name: &str, project: &Project| {
        let mut args = json!({"project_id":project.id});
        if name == "run_request" {
            args["request_id"] = json!(project.requests[0].id);
        } else if name == "run_scenario" {
            args["scenario_id"] = json!(project.scenarios[0].id);
        }
        if name.starts_with("run_") {
            args["revision"] = json!(project.revision);
        }
        let result = tools::call(&access, name, &args, CancellationToken::new())
            .await
            .unwrap();
        assert!(!result.to_string().contains("hidden"));
        result
    };
    for (kind, valid) in [("string", true), ("integer", false)] {
        project.models.insert(
            "hidden-model".into(),
            json!({"type":"object","required":["hidden-field"],"properties":{"hidden-field":{"type":kind}}}),
        );
        crate::store::save(&mut project).unwrap();
        let requests = invoke("list_requests", &project).await;
        assert_eq!(requests["requests"][0]["has_request_schema"], true);
        assert_eq!(requests["requests"][0]["has_response_schema"], true);
        assert_eq!(requests["requests"][0]["validate_response"], true);
        let list = invoke("list_scenarios", &project).await;
        let info = &list["scenarios"][0];
        assert_eq!(info["planned_positions"], 4);
        assert_eq!(info["planned_steps"], 4);
        assert_eq!(info["execution"][0]["loop_steps"], 2);
        assert_eq!(info["execution"][0]["loop_count"], 2);
        assert_eq!(info["execution"][1]["is_else"], true);
        assert_eq!(info["execution"][1]["conditional"], true);
        let single = invoke("run_request", &project).await;
        let failed = if valid { json!([]) } else { json!([2]) };
        assert_eq!(single["response_valid"], valid);
        assert_eq!(single["checks"], 2);
        assert_eq!(single["failed_checks"], failed);
        let run = invoke("run_scenario", &project).await;
        assert_eq!(run["passed"], valid);
        assert_eq!(run["total"], 4);
        assert_eq!(run["steps"][0]["state"], "skip");
        assert_eq!(run["steps"][1]["cycle"], 1);
        assert_eq!(run["steps"][1]["failed_checks"], failed);
        assert_eq!(run["steps"][3]["cycle"], 2);
        assert_eq!(
            run["steps"][3]["state"],
            if valid { "pass" } else { "skip" }
        );
    }
    service.await.unwrap();
}
