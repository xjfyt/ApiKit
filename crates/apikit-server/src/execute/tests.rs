//! No real DNS or HTTP. Unapproved targets stop before lookup, successful
//! replies are built from in-memory bodies and use the production receiver.
use super::*;
use apikit_core::{Dataset, Row, Scenario};
use serde_json::json;
use std::time::Instant;
use url::Url;

fn example() -> Request {
    Request {
        url: "https://api.example.com/v1".into(),
        ..Request::new()
    }
}

#[tokio::test]
async fn requests_and_scenarios_recheck_expanded_targets_before_resolution() {
    let policy = Destinations::parse("https://api.example.com").unwrap();
    let req = Request {
        pre: vec![Row::new("target", "http://127.0.0.1")],
        url: "{{target}}/items".into(),
        ..example()
    };
    let scene = Scenario {
        id: "scene".into(),
        steps: vec![req.id.clone(), req.id.clone()],
        stop_on_fail: true,
        dataset_id: "rows".into(),
        ..Default::default()
    };
    let project = Project {
        requests: vec![req.clone()],
        scenarios: vec![scene],
        datasets: vec![Dataset {
            id: "rows".into(),
            rows: vec![Vars::new(); 2],
            ..Default::default()
        }],
        ..Default::default()
    };
    let (status, error) = execute(&policy, &project, json!({"request":req}))
        .await
        .unwrap_err();
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!error.contains("127.0.0.1"));
    let report = execute(&policy, &project, json!({"scenario_id":"scene"}))
        .await
        .unwrap();
    assert_eq!(report["passed"], false);
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4);
    assert_eq!(steps[0]["state"], "error");
    assert_eq!(steps[0]["error"], error);
    assert!(steps[1..].iter().all(|s| s["state"] == "skip"));
}

#[tokio::test]
async fn rejects_ambiguous_jobs_and_excessive_row_counts() {
    let policy = Destinations::parse("").unwrap();
    let project = Project {
        scenarios: vec![Scenario {
            id: "large".into(),
            steps: vec!["one".into(), "two".into()],
            data: vec![Vars::new(); 51],
            ..Default::default()
        }],
        ..Default::default()
    };
    for job in [
        json!({}),
        json!({"request": example(), "scenario_id":"large"}),
        json!({"scenario_id":"missing"}),
        json!({"scenario_id":"large"}),
    ] {
        let (status, _) = execute(&policy, &project, job).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (status, error) = execute(&policy, &project, json!({"request":example()}))
        .await
        .unwrap_err();
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(error.contains("APIKIT_ONLINE_ORIGINS"));
}

#[tokio::test]
async fn prepares_core_templates_and_redacts_request_preview() {
    let req = Request {
        method: "POST".into(),
        url: "/v1?q={{item}}".into(),
        body_kind: "json".into(),
        body: r#"{"item":"{{item}}","n":{{number}}}"#.into(),
        auth_kind: "bearer".into(),
        auth_value: "sample-private".into(),
        headers: vec![
            Row::new("X-Test", "displayable"),
            Row::new("X-Item", "{{item}}"),
        ],
        ..example()
    };
    let jar = http::Jar::default();
    let vars = Vars::from([
        ("baseUrl".into(), "https://api.example.com".into()),
        ("item".into(), "a&b\"".into()),
        ("number".into(), "2".into()),
    ]);
    let msg = request::prepare(&req, &vars, &jar).await.unwrap();
    assert_eq!(msg.url().query_pairs().count(), 1);
    assert_eq!(msg.url().query_pairs().next().unwrap().1, "a&b\"");
    assert_eq!(msg.headers()["authorization"], "Bearer sample-private");
    assert_eq!(msg.headers()["accept-encoding"], "identity");
    assert!(!msg.headers().contains_key("cookie"));
    let json: Value = serde_json::from_slice(msg.body().unwrap().as_bytes().unwrap()).unwrap();
    assert_eq!(json, json!({"item":"a&b\"", "n":2}));
    let (url, preview) = http::message_preview(&req, &msg);
    assert!(!url.contains('?'));
    assert!(preview.contains("displayable"));
    assert!(!preview.contains("a&b") && !preview.contains("sample-private"));
}

#[tokio::test]
async fn transport_headers_auth_files_and_limits_are_checked_without_io() {
    let vars = Vars::from([("header".into(), "Host".into())]);
    let jar = http::Jar::default();
    for name in [
        "{{header}}",
        "Content-Length",
        "Transfer-Encoding",
        "pRoXy-Authorization",
        "X-Forwarded-For",
        "Connection",
        "Upgrade",
        "Sec-WebSocket-Key",
    ] {
        let req = Request {
            headers: vec![Row::new(name, "test")],
            ..example()
        };
        assert!(request::prepare(&req, &vars, &jar).await.is_err(), "{name}");
    }
    for req in [
        Request {
            method: "CONNECT".into(),
            ..example()
        },
        Request {
            method: "TRACE".into(),
            ..example()
        },
        Request {
            auth_kind: "api-key".into(),
            auth_key: "Connection".into(),
            auth_value: "sample".into(),
            ..example()
        },
        Request {
            body_kind: "binary".into(),
            body: "synthetic.bin".into(),
            ..example()
        },
        Request {
            body_kind: "form".into(),
            form: vec![Row {
                file: true,
                ..Row::new("f", "synthetic.bin")
            }],
            ..example()
        },
        Request {
            body_kind: "multipart".into(),
            ..example()
        },
        Request {
            headers: vec![Row::new("X-Big", "x".repeat(32769))],
            ..example()
        },
        Request {
            body_kind: "text".into(),
            body: "x".repeat(MAX_BYTES + 1),
            ..example()
        },
    ] {
        assert!(request::prepare(&req, &vars, &jar).await.is_err());
    }
    let req = Request {
        wait_ms: 5001,
        ..example()
    };
    assert!(request::validate_shape(&req).is_err());
}

#[tokio::test]
async fn synthetic_event_stream_and_cookie_scope_survive_the_web_adapter() {
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\ndata: [DONE]\n\n";
    let response = axum::http::Response::builder()
        .header("content-type", "text/event-stream")
        .header("set-cookie", "demo=synthetic; Secure; Path=/")
        .body(body.to_owned())
        .unwrap();
    let jar = http::Jar::default();
    let req = example();
    let url = Url::parse(&req.url).unwrap();
    let received = http::receive_bounded(
        async { Ok(response.into()) },
        &jar,
        &url,
        Instant::now(),
        MAX_BYTES,
    )
    .await;
    assert!(received.timing.read_ms.is_some());
    let value = response_json(received).unwrap();
    assert_eq!(value["body"], body);
    assert_eq!(value["stream"]["total"], 2);
    assert_eq!(value["llm"]["text"], "你好");
    assert!(value["llm"]["first_token_ms"].is_number());
    assert_eq!(value["bytes"], json!([]));
    assert!(!value.to_string().contains("synthetic"));
    let same = request::prepare(&req, &Vars::new(), &jar).await.unwrap();
    assert_eq!(same.headers()["cookie"], "demo=synthetic");
    let other = Request {
        url: "https://other.example.com/".into(),
        ..req
    };
    let different = request::prepare(&other, &Vars::new(), &jar).await.unwrap();
    assert!(!different.headers().contains_key("cookie"));
}

#[tokio::test]
async fn retained_response_is_bounded_and_redirect_is_only_displayed() {
    let response = axum::http::Response::builder()
        .status(302)
        .header("location", "https://other.example.com/")
        .body(vec![b'a'; MAX_BYTES + 1])
        .unwrap();
    let url = Url::parse("https://api.example.com/").unwrap();
    let received = http::receive_bounded(
        async { Ok(response.into()) },
        &http::Jar::default(),
        &url,
        Instant::now(),
        MAX_BYTES,
    )
    .await;
    assert_eq!(received.status, 302);
    assert_eq!(received.timing.redirects, 0);
    assert_eq!(received.size, MAX_BYTES);
    assert_eq!(received.body.len(), MAX_BYTES);
    assert!(received.truncated);
}

#[tokio::test]
async fn repeated_jobs_reserve_the_full_budget_before_sending_even_with_conditions() {
    let req = example();
    let mut project = Project {
        scenarios: vec![Scenario {
            id: "job".into(),
            steps: vec![req.id.clone()],
            data: vec![Vars::default(); 2],
            options: vec![apikit_core::StepOptions {
                repeat: 51,
                variable: "row".into(),
                op: "exists".into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
        requests: vec![req],
        ..Default::default()
    };
    let policy = Destinations::parse("").unwrap();
    let check = || json!({"scenario_id":"job"});
    let (status, err) = execute(&policy, &project, check()).await.unwrap_err();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(err.contains("100"));
    // The same limit applies to multi-step loops, even if a step is disabled.
    let scene = &mut project.scenarios[0];
    scene.steps.push(scene.steps[0].clone());
    scene.options[0].repeat = 1;
    scene.options[0].loop_count = 26;
    scene.options[0].loop_steps = 2;
    scene.options.push(apikit_core::StepOptions {
        disabled: true,
        ..Default::default()
    });
    let (status, err) = execute(&policy, &project, check()).await.unwrap_err();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(err.contains("100"));
    let scene = &mut project.scenarios[0];
    scene.steps.pop();
    scene.options.pop();
    scene.options[0].loop_steps = 0;
    scene.options[0].loop_count = 0;
    project.requests[0].wait_ms = 500;
    project.scenarios[0].options[0].repeat = 50;
    project.scenarios[0].options[0].delay_ms = 400;
    let (status, err) = execute(&policy, &project, check()).await.unwrap_err();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(err.contains("90"));
    project.scenarios[0].options[0].delay_ms = 399;
    let report = execute(&policy, &project, check()).await.unwrap();
    assert_eq!(report["passed"], false);
    assert_eq!(report["steps"][0]["state"], "skip");
}
