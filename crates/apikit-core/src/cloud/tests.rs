use super::*;
use crate::{
    Dataset, Environment, History, Module, ProjectDoc, Report, Request, Row, Scenario, StepOptions,
    Suite, store::PRIVATE,
};
use serde_json::json;

fn fixture() -> Project {
    let request = Request {
        id: "req".into(),
        name: "商品".into(),
        module_id: "catalog".into(),
        url: "{{baseUrl}}/items".into(),
        headers: vec![Row::new("Authorization", "Bearer {{token}}")],
        quick: true,
        ..Request::new()
    };
    Project {
        name: "商店".into(),
        id: "local-id".into(),
        revision: 17,
        requests: vec![request],
        modules: vec![Module {
            id: "catalog".into(),
            name: "商品".into(),
            ..Default::default()
        }],
        documents: vec![ProjectDoc {
            id: "doc".into(),
            name: "说明".into(),
            module_id: "catalog".into(),
            body: "# API".into(),
        }],
        models: [("Item".into(), json!({"type":"object"}))].into(),
        model_modules: [("Item".into(), "catalog".into())].into(),
        datasets: vec![Dataset {
            id: "data".into(),
            name: "测试".into(),
            rows: vec![[("page".into(), "1".into())].into()],
        }],
        scenarios: vec![Scenario {
            id: "scene".into(),
            steps: vec!["req".into(), "req".into()],
            dataset_id: "data".into(),
            ..Default::default()
        }],
        suites: vec![Suite {
            id: "suite".into(),
            name: "商品回归".into(),
            scene_ids: vec!["scene".into()],
            ..Default::default()
        }],
        active_env: "local".into(),
        environments: vec![Environment {
            id: "local".into(),
            name: "本地".into(),
            vars: vec![
                Row::new("baseUrl", "http://localhost:1234"),
                Row::new("region", "private-region"),
            ],
        }],
        history: vec![History {
            error: "private-history".into(),
            ..Default::default()
        }],
        reports: vec![Report {
            id: "private-report".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn contracts_and_branch_loops_round_trip_in_snapshots_and_deltas() {
    let mut p = fixture();
    let baseline = snapshot(&p).unwrap();
    p.models.insert(
        "Item".into(),
        json!({
            "properties":{"pin":{"format":"password","default":"MARKER"}}
        }),
    );
    let req = &mut p.requests[0];
    req.request_schema = r##"{"$ref":"#/components/schemas/Item","example":{"pin":"MARKER","name":"商品","site":"http://\u006cocalhost/"}}"##.into();
    req.schema = json!({"properties":{"code":{"writeOnly":true,"example":"MARKER"}}}).to_string();
    req.validate_response = true;
    req.example = json!({"code":"MARKER","name":"商品"}).to_string();
    p.scenarios[0].options = serde_json::from_value(json!([
        {"op":"eq","variable":"page","expected":"1","loop_steps":2,"loop_count":3},
        {"op":"else"}
    ]))
    .unwrap();
    let clean = snapshot(&p).unwrap();
    let req = &clean.requests[0];
    let schema: serde_json::Value = serde_json::from_str(&req.request_schema).unwrap();
    assert_eq!(schema["$ref"], "#/components/schemas/Item");
    assert_eq!(
        schema["example"],
        json!({"pin":PRIVATE,"site":PRIVATE,"name":"商品"})
    );
    assert!(req.validate_response && req.schema.contains("writeOnly"));
    assert_eq!(clean.scenarios[0].options, p.scenarios[0].options);
    assert!(!serde_json::to_string(&clean).unwrap().contains("MARKER"));
    let patch = delta::between(&baseline, &clean);
    assert!(!patch.to_string().contains("MARKER"));
    let downloaded = delta::apply(&baseline, patch).unwrap();
    assert_eq!(snapshot(&local_copy(&downloaded).unwrap()).unwrap(), clean);
    let exported = import::export(&p).unwrap();
    let copy = import::parse(&exported).unwrap().0;
    assert_eq!(copy.scenarios[0].options, p.scenarios[0].options);
    p.scenarios[0].options[0].loop_steps = 1;
    assert!(snapshot(&p).is_err());
    assert!(import::export(&p).is_err());
}

#[test]
fn grouped_conditions_keep_their_shape_but_exclude_local_inputs() {
    let mut p = fixture();
    p.scenarios[0].options.push(
        serde_json::from_value(json!({
            "op":"groups","groups":[
                [{"variable":"page","op":"eq","expected":"1"}],
                [{"variable":"target","op":"ne","expected":"http://localhost:8080"},
                 {"variable":"token","op":"eq","expected":"private-marker"}]
            ]
        }))
        .unwrap(),
    );
    let clean = snapshot(&p).unwrap();
    let groups = &clean.scenarios[0].options[0].groups;
    assert_eq!(groups[0][0].expected, "1");
    assert!(groups[1].iter().all(|item| item.expected == PRIVATE));
    assert_eq!(snapshot(&clean).unwrap(), clean);
    assert!(crate::runner::planned_steps(&clean, &clean.scenarios[0]).is_err());
    let baseline = snapshot(&fixture()).unwrap();
    let patch = delta::between(&baseline, &clean);
    assert!(!patch.to_string().contains("private-marker"));
    let downloaded = delta::apply(&baseline, patch).unwrap();
    assert_eq!(snapshot(&local_copy(&downloaded).unwrap()).unwrap(), clean);
    // Do not attach the original private operand to a changed alternative.
    let mut remote = clean.clone();
    remote.scenarios[0].options[0].groups[0][0].expected = "2".into();
    assert!(apply_update(&p, &remote).is_err());
    p.scenarios[0].options[0].groups[1][0].variable = "http://localhost:8081".into();
    assert!(snapshot(&p).is_err());
}

#[test]
fn cloud_projection_is_stable_and_minimal() {
    let mut p = fixture();
    let r = &mut p.requests[0];
    r.url.push_str("?token=private-param&page=2");
    r.auth_value = "private-auth".into();
    r.cookies.push(Row::new("name", "private-cookie"));
    r.query_state
        .disabled
        .push((0, Row::new("key", "private-disabled")));
    r.headers.push(Row {
        secret: true,
        ..Row::new("custom", "private-header")
    });
    r.pre.push(Row::new("other", "/Users/test/private-dir"));
    r.form.push(Row {
        file: true,
        ..Row::new("file", "private-file")
    });
    r.body_kind = "binary".into();
    r.body = "private-binary".into();
    p.models.insert(
        "Login".into(),
        json!({"properties":{"password":{"type":"string","default":"private-model"}}}),
    );
    p.modules[0].description = "http://localhost:4021/api".into();
    p.documents[0].body = "# Doc\nAuthorization: Bearer private-doc".into();
    p.description = "http://printer.local/api".into();
    p.datasets[0].rows[0].insert("secret".into(), "private-dataset".into());
    p.scenarios[0]
        .data
        .push([("target".into(), "http://10.0.0.1".into())].into());
    p.scenarios[0].options = vec![
        StepOptions {
            variable: "target".into(),
            op: "ne".into(),
            expected: "http://localhost:8080".into(),
            ..Default::default()
        },
        StepOptions {
            variable: "access_token".into(),
            op: "eq".into(),
            expected: "private-key".into(),
            ..Default::default()
        },
    ];
    let clean = snapshot(&p).unwrap();
    assert_eq!(snapshot(&clean).unwrap(), clean);
    assert!(clean.id.is_empty() && clean.revision == 0);
    assert!(clean.environments.is_empty() && clean.active_env.is_empty());
    assert!(clean.history.is_empty() && clean.reports.is_empty());
    assert!(
        clean.scenarios[0]
            .options
            .iter()
            .all(|o| o.expected == PRIVATE)
    );
    assert!(crate::runner::planned_steps(&clean, &clean.scenarios[0]).is_err());
    let wire = serde_json::to_string(&clean).unwrap();
    for term in [
        "private-",
        "localhost",
        "printer.local",
        "/Users/",
        "10.0.0.1",
    ] {
        assert!(!wire.contains(term), "{term}");
    }
    let draft = &clean.requests[0];
    assert!(draft.quick);
    assert_eq!(draft.headers[0].value, "Bearer {{token}}");
    assert!(draft.url.contains(PRIVATE) && draft.url.ends_with("&page=2"));
    assert_eq!(clean.datasets[0].rows[0]["page"], "1");
    assert_eq!(
        clean.models["Login"]["properties"]["password"]["type"],
        "string"
    );
    assert_eq!(apply_update(&p, &clean).unwrap(), p);
}

#[test]
fn local_targets_and_dependent_scenarios_stay_on_device() {
    let mut p = fixture();
    for url in [
        "https://localhost:8443",
        "http://127.1",
        "http://[::1]/",
        "http://10.0.0.1",
        "https://office.lan/",
        "http://printer",
        "file:///tmp/x",
        "https://user:pass@example.org",
        "http://0x7f000001",
        "https://{{host}}.local",
        "http://192.168.0.5:{{port}}",
    ] {
        let req = Request {
            url: url.into(),
            ..Request::new()
        };
        p.scenarios.push(Scenario {
            id: id(),
            steps: vec!["req".into(), req.id.clone()],
            ..Default::default()
        });
        p.requests.push(req);
    }
    p.suites.insert(
        0,
        Suite {
            id: "mixed".into(),
            name: "本地与线上".into(),
            scene_ids: p.scenarios.iter().map(|s| s.id.clone()).collect(),
            ..Default::default()
        },
    );
    let public = snapshot(&p).unwrap();
    assert_eq!(public.requests.len(), 1);
    assert_eq!(public.scenarios.len(), 1);
    assert_eq!(public.suites, p.suites[1..]);
    assert_eq!(apply_update(&p, &public).unwrap(), p);
    for url in [
        "https://api.example.com",
        "https://{{host}}:{{port}}/items",
        "{{origin}}/v1",
        "https://{{region}}.example.com/v2",
    ] {
        p.requests[0].url = url.into();
        assert_eq!(snapshot(&p).unwrap().requests[0].url, url);
    }
}

#[test]
fn fresh_copies_have_distinct_ids_and_reversible_references() {
    let p = fixture();
    let mut a = local_copy(&p).unwrap();
    let b = local_copy(&p).unwrap();
    assert!(a.id != b.id && a.id != p.id);
    assert!(a.requests[0].id != b.requests[0].id && a.requests[0].id != p.requests[0].id);
    assert_eq!(a.requests[0].module_id, a.modules[0].id);
    assert_eq!(a.documents[0].module_id, a.modules[0].id);
    assert_eq!(a.model_modules["Item"], a.modules[0].id);
    assert_eq!(a.scenarios[0].steps, vec![a.requests[0].id.clone(); 2]);
    assert_eq!(a.scenarios[0].dataset_id, a.datasets[0].id);
    assert_ne!(a.suites[0].id, b.suites[0].id);
    assert_eq!(a.suites[0].scene_ids[0], a.scenarios[0].id);
    assert_eq!(a.revision, 0);
    assert!(a.environments.is_empty() && a.history.is_empty() && a.reports.is_empty());
    assert_eq!(snapshot(&a).unwrap(), snapshot(&p).unwrap());
    a.requests.push(Request {
        url: "https://example.org".into(),
        ..Request::new()
    });
    let mut next = snapshot(&a).unwrap();
    next.requests.push(Request {
        url: "https://example.org/2".into(),
        ..Request::new()
    });
    let updated = apply_update(&a, &next).unwrap();
    assert_eq!(updated.requests[..2], a.requests);
    assert_eq!(snapshot(&updated).unwrap(), next);
    assert_eq!(apply_update(&updated, &next).unwrap(), updated);
}

#[test]
fn bound_update_preserves_machine_data_and_never_retargets_secrets() {
    let mut local = fixture();
    local.requests[0].auth_value = "private-auth".into();
    let mut remote = snapshot(&local).unwrap();
    remote.name = "商店二期".into();
    remote.history.push(History::default());
    remote.id = "another-machine".into();
    remote.revision = 71;
    let merged = apply_update(&local, &remote).unwrap();
    assert_eq!(merged.name, remote.name);
    assert_eq!(
        merged,
        Project {
            name: remote.name.clone(),
            ..local.clone()
        }
    );
    remote.requests[0].url = "https://other.example.com/".into();
    assert!(apply_update(&local, &remote).is_err());
    local.requests[0].auth_value.clear();
    let changed = apply_update(&local, &remote).unwrap();
    assert_eq!(changed.environments, local.environments);
    assert!(changed.active_env.is_empty());
}

#[test]
fn pull_cannot_replace_local_only_resources_or_orphan_references() {
    let mut local = fixture();
    local.requests[0].url = "http://127.0.0.1".into();
    let mut remote = snapshot(&fixture()).unwrap();
    assert!(apply_update(&local, &remote).is_err());
    remote = snapshot(&local).unwrap();
    remote.modules.clear();
    remote.documents.clear();
    remote.model_modules.clear();
    assert!(apply_update(&local, &remote).is_err());
    let mut broken = fixture();
    broken.scenarios[0].steps.push("missing".into());
    assert!(local_copy(&broken).is_err());
    let mut invalid = fixture();
    invalid.requests.push(invalid.requests[0].clone());
    assert!(snapshot(&invalid).is_err());
    let mut unsafe_id = fixture();
    unsafe_id.documents[0].id = "other~doc".into();
    assert!(snapshot(&unsafe_id).is_err());
}

#[test]
fn indirect_retargeting_of_private_steps_requires_a_separate_copy() {
    let mut local = fixture();
    local.requests[0].auth_value = "private-input".into();
    let mut changed = snapshot(&local).unwrap();
    changed.datasets[0].rows[0].insert("baseUrl".into(), "https://new.example.org".into());
    assert!(apply_update(&local, &changed).is_err());
    let mut separate = snapshot(&local).unwrap();
    separate.requests.push(Request {
        url: "https://new.example.org".into(),
        ..Request::new()
    });
    assert!(apply_update(&local, &separate).is_ok());
    separate.scenarios[0]
        .steps
        .insert(0, separate.requests[1].id.clone());
    assert!(apply_update(&local, &separate).is_err());
}

#[test]
fn no_op_pull_keeps_local_order() {
    let mut local = fixture();
    local.requests.insert(
        0,
        Request {
            url: "http://localhost".into(),
            ..Request::new()
        },
    );
    local.requests.push(Request {
        url: "http://printer".into(),
        ..Request::new()
    });
    assert_eq!(
        apply_update(&local, &snapshot(&local).unwrap()).unwrap(),
        local
    );
}

#[test]
fn private_resources_cannot_be_added_to_a_new_execution_path_by_suite_edits() {
    let mut local = fixture();
    local.requests[0].auth_value = "private-auth".into();
    let mut remote = snapshot(&local).unwrap();
    remote.suites[0].stop_on_fail = true;
    assert_eq!(apply_update(&local, &remote).unwrap_err(), CONFLICT);
    local.requests[0].auth_value.clear();
    let merged = apply_update(&local, &remote).unwrap();
    assert!(merged.suites[0].stop_on_fail);
    assert!(merged.active_env.is_empty());

    local.requests[0].url = "http://localhost:3000".into();
    let mut remote = snapshot(&local).unwrap();
    assert!(remote.suites.is_empty());
    remote.suites.push(Suite {
        scene_ids: Vec::new(),
        ..local.suites[0].clone()
    });
    assert_eq!(apply_update(&local, &remote).unwrap_err(), CONFLICT);
}
