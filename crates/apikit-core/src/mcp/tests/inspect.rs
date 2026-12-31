use super::*;

#[test]
fn inspections_are_closed_read_only_tools_with_bounded_inputs() {
    let enabled = Access {
        write: true,
        origins: vec!["https://example.test".into()],
        ..Default::default()
    };
    assert_eq!(tools::schema(&enabled).len(), 15);
    let tools = tools::schema(&Access::default());
    assert_eq!(tools.len(), 9);
    let spec = |name: &str| {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        assert_eq!(
            tool["annotations"],
            json!({
                "readOnlyHint":true,"destructiveHint":false,"openWorldHint":false,"idempotentHint":true
            })
        );
        &tool["inputSchema"]
    };
    for (name, args) in [
        (
            "get_request_contract",
            json!({"project_id":"p","request_id":"r"}),
        ),
        (
            "validate_example",
            json!({"project_id":"p","request_id":"r","side":"response","example":"null"}),
        ),
        ("plan_scenario", json!({"project_id":"p","scenario_id":"s"})),
    ] {
        let mut args = args;
        assert!(tools::valid(spec(name), &args));
        args["revision"] = json!(0);
        assert!(!tools::valid(spec(name), &args));
        args["revision"] = json!(1);
        assert!(tools::valid(spec(name), &args));
        args["url"] = json!("https://example.test");
        assert!(!tools::valid(spec(name), &args));
    }
    let valid = |side: &str, example: Value| {
        tools::valid(
            spec("validate_example"),
            &json!({"project_id":"p","request_id":"r","side":side,"example":example}),
        )
    };
    assert!(!valid("request", json!({})));
    assert!(!valid("both", json!("{}")));
    assert!(valid("request", json!("1".repeat(262144))));
    assert!(!valid("request", json!("汉".repeat(90000))));
}

async fn inspect(access: &Access, name: &str, args: Value, success: bool) -> Value {
    let mut replies = exchange(
        vec![
            packet(1, "initialize", json!({})),
            packet(2, "tools/call", json!({"name":name,"arguments":args})),
        ],
        access.clone(),
    )
    .await;
    let result = replies.pop().unwrap()["result"].take();
    let wire = result.to_string();
    for marker in [
        "hidden",
        "127.0.0.1",
        "privatePath",
        "api_key",
        "pin",
        "password",
    ] {
        assert!(!wire.contains(marker), "unexpected {marker} in {name}");
    }
    assert_eq!(result["isError"], !success, "{result}");
    if success {
        assert_eq!(
            result["structuredContent"].to_string(),
            result["content"][0]["text"]
        );
    }
    result["structuredContent"].clone()
}

fn sample(origin: &str) -> Project {
    let request = Request {
        name: "hidden-name".into(),
        url: format!("{origin}/privatePath"),
        request_schema: json!({"type":"object","properties":{
            "items":{"type":"array","items":{"$ref":"#/components/schemas/hidden-model"}},
            "api_key":{"type":"string"},"pin":{"type":"integer","writeOnly":true},
            "hiddenPin":{"$ref":"#/components/schemas/hidden-pin"},
            "hiddenPath/x":{"type":"string"}
        }})
        .to_string(),
        schema: json!({"type":"boolean","description":"hidden-note"}).to_string(),
        body_kind: "json".into(),
        body: r#"{"title":"hidden-body"}"#.into(),
        wait_ms: 10,
        ..Request::new()
    };
    let scene = Scenario {
        id: crate::id(),
        name: "hidden-scene".into(),
        steps: vec![request.id.clone(); 3],
        data: vec![Vars::from([("hidden-column".into(), "hidden-data".into())]); 2],
        options: vec![
            StepOptions {
                op: "eq".into(),
                variable: "hidden-column".into(),
                expected: "hidden-condition".into(),
                loop_steps: 3,
                loop_count: 2,
                repeat: 2,
                delay_ms: 5,
                ..Default::default()
            },
            StepOptions {
                op: "else".into(),
                ..Default::default()
            },
            StepOptions {
                disabled: true,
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
    project.models.insert(
        "hidden-model".into(),
        json!({
            "type":"object","required":["qty"],
            "properties":{"qty":{"type":"integer","default":7,"description":"hidden-note"}}
        }),
    );
    project.models.insert(
        "hidden-pin".into(),
        json!({"type":"string","format":"password"}),
    );
    project
}

// Invoked by the isolated child process, with other projects already present.
pub(super) async fn roundtrip() {
    let host = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", host.local_addr().unwrap());
    let mut p = sample(&origin);
    crate::store::save(&mut p).unwrap();
    let access = Access {
        project: Some(p.id.clone()),
        ..Default::default()
    };
    let listing = inspect(&access, "list_projects", json!({}), true).await;
    assert_eq!(listing["projects"].as_array().unwrap().len(), 1);
    assert_eq!(listing["projects"][0]["id"], p.id);
    let req = json!({"project_id":p.id,"request_id":p.requests[0].id});
    let scene = json!({"project_id":p.id,"scenario_id":p.scenarios[0].id});
    let check = |side: &str, example: &str| {
        json!({
            "project_id":p.id,"request_id":p.requests[0].id,"side":side,"example":example,
        })
    };
    for (name, mut args) in [
        ("get_request_contract", req.clone()),
        ("validate_example", check("request", "{}")),
        ("plan_scenario", scene.clone()),
    ] {
        let other = Access {
            project: Some("other".into()),
            ..Default::default()
        };
        inspect(&other, name, args.clone(), false).await;
        args["revision"] = json!(p.revision + 1);
        inspect(&access, name, args.clone(), false).await;
        args["revision"] = json!(p.revision);
        assert_eq!(
            inspect(&access, name, args.clone(), true).await["revision"],
            p.revision
        );
        args[if name == "plan_scenario" {
            "scenario_id"
        } else {
            "request_id"
        }] = json!("unknown");
        inspect(&access, name, args, false).await;
    }
    let info = inspect(&access, "get_request_contract", req.clone(), true).await;
    assert_eq!(info["request"]["partial"], true);
    assert_eq!(info["request"]["fields"].as_array().unwrap().len(), 4);
    assert_eq!(
        info["request"]["fields"][3],
        json!({
            "path":"$.items[*].qty","type":"integer","required":true,"nullable":false
        })
    );
    assert_eq!(info["response"]["partial"], false);
    assert_eq!(info["validate_response"], false);
    for (side, example, valid, field) in [
        ("request", r#"{"items":[{"qty":2}]}"#, true, None),
        (
            "request",
            r#"{"items":[{"qty":"hidden-value"}]}"#,
            false,
            Some("$.items[*].qty"),
        ),
        ("request", r#"{"pin":"hidden-value"}"#, false, None),
        ("request", "hidden-malformed", false, None),
        ("response", "true", true, None),
        ("response", "null", false, Some("$")),
    ] {
        let result = inspect(&access, "validate_example", check(side, example), true).await;
        assert_eq!(
            result,
            json!({"revision":p.revision,"valid":valid,"field":field})
        );
    }
    let plan = inspect(&access, "plan_scenario", scene.clone(), true).await;
    assert_eq!(
        plan["per_row"],
        json!({"positions":6,"max_calls":6,"wait_ms":80})
    );
    assert_eq!(plan["planned_positions"], 12);
    assert_eq!(plan["planned_steps"], 12);
    assert_eq!(plan["planned_wait_ms"], 160);
    assert_eq!(plan["steps"][0]["branch"], "if");
    assert_eq!(plan["steps"][1]["branch"], "else");
    assert_eq!(plan["steps"][1]["loop"], json!([1, 3]));
    assert_eq!(plan["steps"][2]["max_calls_per_row"], 0);
    assert_eq!(plan["within_limits"], true);
    assert_eq!(plan["run_enabled"], false);
    assert_eq!(plan["requests_allowed"], Value::Null);
    let mut elevated = Access {
        write: true,
        origins: vec![origin],
        ..access
    };
    assert_eq!(
        inspect(&elevated, "plan_scenario", scene.clone(), true).await["requests_allowed"],
        true
    );
    elevated.origins = vec!["https://example.test".into()];
    assert_eq!(
        inspect(&elevated, "plan_scenario", scene.clone(), true).await["requests_allowed"],
        false
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(40), host.accept())
            .await
            .is_err()
    );
    let saved = crate::store::load_project(&p.id).unwrap().unwrap();
    assert_eq!(saved.revision, p.revision);
    assert!(saved.reports.is_empty() && saved.history.is_empty());

    let untyped = Request::new();
    let mut unchecked = json!({"project_id":p.id,"request_id":untyped.id});
    p.requests.push(untyped);
    let props = (0..160)
        .map(|i| (format!("n{i}"), json!({"type":"string"})))
        .collect::<serde_json::Map<_, _>>();
    p.requests[0].request_schema = json!({"properties":props}).to_string();
    p.requests[0].schema = json!({"$ref":"#/components/schemas/hidden-cycle"}).to_string();
    p.models.insert(
        "hidden-cycle".into(),
        json!({"$ref":"#/components/schemas/hidden-cycle"}),
    );
    p.scenarios[0].steps.resize(101, p.requests[0].id.clone());
    crate::store::save(&mut p).unwrap();
    let empty = inspect(&elevated, "get_request_contract", unchecked.clone(), true).await;
    assert_eq!(
        empty["request"],
        json!({"defined":false,"fields":[],"partial":false})
    );
    unchecked["side"] = json!("request");
    unchecked["example"] = json!("{}");
    inspect(&elevated, "validate_example", unchecked, false).await;
    let info = inspect(&elevated, "get_request_contract", req, true).await;
    assert_eq!(info["request"]["fields"].as_array().unwrap().len(), 128);
    assert_eq!(info["request"]["partial"], true);
    assert_eq!(info["response"]["partial"], true);
    let plan = inspect(&elevated, "plan_scenario", scene, true).await;
    assert_eq!(plan["truncated"], true);
    assert_eq!(plan["step_count"], 101);
    assert_eq!(plan["steps"].as_array().unwrap().len(), 100);
    assert_eq!(plan["within_limits"], false);
    assert_eq!(plan["requests_allowed"], Value::Null);
    assert!(tools::preflight(&p, &p.scenarios[0]).is_err());
}
