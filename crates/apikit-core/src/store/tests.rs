use super::*;
use crate::{Check, Environment, Report, Row, Rule, Scenario, StepResult, id};
use serde_json::json;

fn project() -> Project {
    Project {
        id: id(),
        name: "端到端示例".into(),
        ..Default::default()
    }
}

#[test]
fn new_resources_and_history_round_trip_with_filtered_examples() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    let mut p: Project = serde_json::from_value(json!({
        "id":"book","name":"书店","description":"# 书店\r\npassword=MARKER\r\n文档",
        "modules":[{"id":"m","name":"销售","description":"[登录](https://u:MARKER@example.test)","folders":["订单"]}],
        "documents":[{"id":"d","name":"接入","module_id":"m",
            "body":"## 鉴权\nAuthorization: Bearer MARKER\n\nAuthorization: Bearer {{token}}\n# 查询"}],
        "requests":[{"id":"r","quick":true,"module_id":"m","description":"cookie=MARKER"}],
        "models":{"Sale":{"type":"object"}},"model_modules":{"Sale":"m"},
        "datasets":[{"id":"set","name":"书单","rows":[{
            "token":"MARKER","isbn":"123","nested":"{\"api_key\":\"MARKER\",\"n\":1}",
            "endpoint":"https://example.test?key=MARKER"
        }]}],
        "scenarios":[{"id":"s","dataset_id":"set","steps":["r"],"folder":"回归"}]
    })).unwrap();
    p.history
        .push(history(&p.requests[0], &Response::default()));
    assert!(db.save(&mut p).unwrap());
    let saved = db.projects().unwrap().remove(0);
    assert!(p.documents[0].body.contains("MARKER"));
    assert!(!serde_json::to_string(&saved).unwrap().contains("MARKER"));
    assert!(!crate::import::export(&p).unwrap().contains("MARKER"));
    assert_eq!(saved.description, format!("# 书店\r\n{PRIVATE}\r\n文档"));
    assert_eq!(saved.modules[0].folders, ["订单"]);
    assert_eq!(saved.model_modules, p.model_modules);
    assert_eq!(saved.scenarios, p.scenarios);
    assert_eq!(saved.datasets[0].rows[0]["isbn"], "123");
    assert_eq!(saved.datasets[0].rows[0]["token"], PRIVATE);
    assert!(saved.documents[0].body.starts_with("## 鉴权\n"));
    assert!(
        saved.documents[0]
            .body
            .ends_with("Authorization: Bearer {{token}}\n# 查询")
    );
    assert!(saved.history[0].request.quick);
    assert_eq!(saved.history[0].request.module_id, "m");
    assert_eq!(privacy::local_copy(&saved), (saved, false));
}

#[test]
fn legacy_sqlite_projects_keep_default_module_and_revision() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    db.0.execute(
        "INSERT INTO projects VALUES ('a', 7, ?1)",
        [r#"{"id":"a","revision":7,"name":"旧项目","requests":[{"id":"q","folder":"订单"}]}"#],
    )
    .unwrap();
    let mut p = db.projects().unwrap().remove(0);
    assert!(p.modules.is_empty() && p.requests[0].module_id.is_empty());
    assert!(p.suites.is_empty());
    assert!(!p.requests[0].quick);
    assert!(p.requests[0].request_schema.is_empty());
    assert!(!p.requests[0].validate_response);
    db.save(&mut p).unwrap();
    assert_eq!(p.revision, 8);
    assert_eq!(db.projects().unwrap()[0], p);
}

#[test]
fn private_samples_follow_model_references_without_losing_contracts() {
    let mut p = project();
    p.models.insert(
        "User/v1".into(),
        json!({
            "type":"object",
            "properties":{
                "pin":{"type":"string","format":"password","examples":["MARKER","{{pin}}"]},
                "example":{"writeOnly":true,"default":"MARKER","minLength":2},
                "title":{"type":"string","default":"公开"}
            },
            "example":{"pin":"MARKER","example":"MARKER","title":"公开"}
        }),
    );
    let user = json!({"$ref":"#/components/schemas/User~1v1"});
    let sample = json!({"pin":"MARKER","example":"MARKER","title":"公开"});
    let req = Request {
        request_schema: json!({"type":"array","items":user,"default":[sample]}).to_string(),
        schema: json!({"allOf":[user],"examples":[sample]}).to_string(),
        validate_response: true,
        body_kind: "json".into(),
        body: json!([sample]).to_string(),
        example: sample.to_string(),
        ..Request::new()
    };
    p.history
        .push(history_with_models(&req, &Response::default(), &p.models));
    let h = &p.history[0].request;
    assert!(h.request_schema.is_empty() && h.schema.is_empty() && h.example.is_empty());
    assert!(!h.validate_response && !h.body.contains("MARKER"));
    assert!(h.body.contains("公开"));
    let clean = redact_with_models(&req, &p.models);
    assert_eq!(clean.body, h.body);
    assert_eq!(
        clean.example,
        json!({"pin":PRIVATE,"example":PRIVATE,"title":"公开"}).to_string()
    );
    assert!(
        clean
            .request_schema
            .contains("#/components/schemas/User~1v1")
    );
    assert!(clean.validate_response);
    p.requests.push(req);
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    assert!(db.save(&mut p).unwrap());
    let saved = db.projects().unwrap().remove(0);
    assert_eq!(saved.requests[0], clean);
    assert!(!serde_json::to_string(&saved).unwrap().contains("MARKER"));
    let properties = &saved.models["User/v1"]["properties"];
    assert_eq!(properties["pin"]["examples"], json!([PRIVATE, "{{pin}}"]));
    assert_eq!(properties["example"]["minLength"], 2);
    assert_eq!(properties["title"]["default"], "公开");
    let export = crate::import::export(&p).unwrap();
    assert!(!export.contains("MARKER"));
    assert_eq!(
        crate::import::parse(&export).unwrap().0.models,
        saved.models
    );
    assert_eq!(privacy::local_copy(&saved), (saved, false));
}

#[test]
fn inline_contracts_protect_samples_in_drafts_and_history() {
    let mut req = Request {
        request_schema: json!({"properties":{"pin":{"writeOnly":true,"const":"MARKER"}}})
            .to_string(),
        body: json!({"pin":"MARKER","title":"公开"}).to_string(),
        schema: json!({"format":"password","enum":["MARKER","{{pin}}"]}).to_string(),
        example: "MARKER".into(),
        ..Request::new()
    };
    let safe = redact(&req);
    assert!(!privacy::session_is_safe(&json!(req)));
    assert!(privacy::session_is_safe(&json!(safe)));
    assert_eq!(safe.example, PRIVATE);
    assert_eq!(safe.body, history(&req, &Response::default()).request.body);
    assert_eq!(redact(&safe), safe);
    req.body = r#"{"pin":"MARKER","n":{{n}}}"#.into();
    assert_eq!(redact(&req).body, PRIVATE);
    let recursive = json!({"$ref":"#/components/schemas/Cycle"});
    req.request_schema = recursive.to_string();
    req.body = json!({"pin":"MARKER"}).to_string();
    let safe = redact_with_models(&req, &[("Cycle".into(), recursive)].into());
    assert!(!serde_json::to_string(&safe).unwrap().contains("MARKER"));
}

#[test]
fn private_comparisons_are_blocked_after_reopen_and_export() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    let mut p: Project = serde_json::from_value(json!({
        "id":"store","name":"商店",
        "requests":[{"id":"r","rules":[{"path":"$.auth.password","op":"capture","expected":"alias"}]}],
        "environments":[{"id":"hidden","vars":[{"key":"custom","secret":true}]}],
        "scenarios":[{"id":"s","steps":["r","r","r","r","r"],"options":[
            {"op":"ne","variable":"token","expected":"{{MARKER}}"},
            {"op":"eq","variable":"custom","expected":"MARKER2"},
            {"op":"eq","variable":"alias","expected":"MARKER3"},
            {"op":"contains","variable":"q","expected":"https://example.test?q=1&key=MARKER4"},
            {"op":"eq","variable":"page","expected":"3","repeat":2,"delay_ms":5}
        ]}],
        "suites":[{"id":"suite","name":"商店回归","scene_ids":["s"]}]
    })).unwrap();
    assert!(db.save(&mut p).unwrap());
    let saved = db.projects().unwrap().remove(0);
    assert_eq!(p.scenarios[0].options[0].expected, "{{MARKER}}");
    assert_eq!(saved.suites, p.suites);
    assert!(
        saved.scenarios[0].options[..4]
            .iter()
            .all(|o| o.expected == PRIVATE)
    );
    assert_eq!(saved.scenarios[0].options[4], p.scenarios[0].options[4]);
    assert!(!serde_json::to_string(&saved).unwrap().contains("MARKER"));
    assert!(!crate::import::export(&p).unwrap().contains("MARKER"));
    assert!(crate::runner::planned_steps(&saved, &saved.scenarios[0]).is_err());
    assert_eq!(privacy::local_copy(&saved), (saved, false));
    assert!(
        db.save_session(r#"{"variable":"api_key","expected":"MARKER"}"#)
            .is_err()
    );
}

#[test]
fn aliases_cannot_expose_later_private_operands_across_groups() {
    let p: Project = serde_json::from_value(json!({
        "id":"store","name":"商店",
        "requests":[{"id":"r","rules":[{"path":"$.auth.password","op":"capture","expected":"alias"}]}],
        "environments":[{"id":"hidden","vars":[{"key":"custom","secret":true}]}],
        "scenarios":[{"id":"s","steps":["r"],"options":[{"op":"groups","groups":[
            [{"op":"ne","variable":"alias2","expected":"MARKER"},{"op":"eq","variable":"page","expected":"2"}],
            [{"op":"ne","variable":"custom","expected":"MARKER"},{"op":"eq","variable":"alias","expected":"MARKER2"}],
            [{"op":"eq","variable":"token","expected":"MARKER3"}]
        ]}]}]
    })).unwrap();
    let (safe, private) = privacy::local_copy(&p);
    assert!(private);
    let groups = &safe.scenarios[0].options[0].groups;
    assert_eq!(groups[0][0].expected, PRIVATE);
    assert_eq!(groups[0][1].expected, "2");
    assert!(groups[1].iter().all(|c| c.expected == PRIVATE));
    assert_eq!(groups[2][0].expected, PRIVATE);
    assert_eq!(privacy::local_copy(&safe), (safe.clone(), false));
    assert!(crate::runner::planned_steps(&safe, &safe.scenarios[0]).is_err());
    assert!(!crate::import::export(&p).unwrap().contains("MARKER"));
    assert!(!privacy::session_is_safe(&json!(p.scenarios[0].options)));
}

#[test]
fn report_metadata_survives_but_only_fixed_skip_diagnostics_are_persisted() {
    let mut p = project();
    let reasons = [
        "未满足执行条件",
        "步骤已停用",
        "第 1 步未通过，本行已停止",
        "前序数据行未通过，场景已停止",
        "未进入 ELSE 分支",
        "未进入 ELSE 分支 MARKER",
        "未满足执行条件 MARKER",
        "第 MARKER 步未通过，本行已停止",
    ];
    p.reports.push(Report {
        suite_id: "suite".into(),
        run_id: "run".into(),
        steps: reasons
            .iter()
            .map(|s| StepResult {
                iteration: 2,
                cycle: 3,
                state: "skip".into(),
                error: s.to_string(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    });
    let report = privacy::local_copy(&p).0.reports.remove(0);
    assert_eq!(report.suite_id, "suite");
    assert_eq!(report.run_id, "run");
    assert_eq!(report.steps[..5], p.reports[0].steps[..5]);
    assert!(report.steps[5..].iter().all(|s| s.error == "请求未完成"));
    assert!(sanitized(&p).reports.is_empty());
}

#[test]
fn stale_writes_conflict_without_advancing_the_revision() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = Database::open(dir.path()).unwrap();
    let mut b = Database::open(dir.path()).unwrap();
    let mut p = project();
    let mut stale = p.clone();
    a.save(&mut p).unwrap();
    assert!(b.save(&mut stale).is_err());
    assert_eq!(stale.revision, 0);
    let mut stale = b.load_project(&p.id).unwrap().unwrap();
    stale.name = "另一窗口".into();
    p.name = "新版本".into();
    a.save(&mut p).unwrap();
    assert!(b.save(&mut stale).unwrap_err().contains("冲突"));
    assert_eq!(stale.revision, 1);
    assert_eq!(p.revision, 2);
    assert_eq!(b.project_summaries(Some(&p.id)).unwrap()[0].revision, 2);
    assert_eq!(b.load_project(&p.id).unwrap().as_ref(), Some(&p));
    assert_eq!(b.projects().unwrap(), [p]);
}

#[test]
fn scoped_reads_and_saves_never_decode_or_rewrite_unrelated_records() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    db.0.execute("INSERT INTO projects VALUES('other', 1, 'broken')", [])
        .unwrap();
    let mut p = project();
    p.id = "local/%'_".into();
    db.save(&mut p).unwrap();
    assert!(db.projects().is_err());
    assert!(db.project_summaries(None).is_err());
    assert!(db.load_project("other").is_err());
    assert!(db.project_summaries(Some("other")).is_err());
    for missing in ["", "local", "%", "local/%", "OTHER"] {
        assert_eq!(db.load_project(missing).unwrap(), None);
        assert!(db.project_summaries(Some(missing)).unwrap().is_empty());
    }
    let mut selected = db.load_project(&p.id).unwrap().unwrap();
    assert_eq!(selected, p);
    selected.name = "新名称".into();
    db.save(&mut selected).unwrap();
    let list = db.project_summaries(Some(&p.id)).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, selected.name);
    assert_eq!(list[0].revision, 2);
    let other: (u64, String) =
        db.0.query_row(
            "SELECT revision, document FROM projects WHERE id='other'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(other, (1, "broken".into()));
}

#[test]
fn scoped_reads_and_summaries_check_document_identity_and_revision() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(dir.path()).unwrap();
    for (id, revision) in [("other", 7), ("target", 6)] {
        db.0.execute(
            "INSERT OR REPLACE INTO projects VALUES ('target', 7, ?1)",
            [json!({"id":id, "revision":revision}).to_string()],
        )
        .unwrap();
        assert!(db.load_project("target").unwrap_err().contains("不一致"));
        assert!(
            db.project_summaries(Some("target"))
                .unwrap_err()
                .contains("不一致")
        );
        assert!(db.project_summaries(None).unwrap_err().contains("不一致"));
    }
}

#[test]
fn project_index_preserves_order_counts_and_environment_label_but_skips_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(dir.path()).unwrap();
    let doc = json!({
        "id":"z", "name":"商店", "revision":5, "active_env":"selected",
        "environments":[{"id":"unused","name":"HIDDEN"},{
            "id":"selected", "name":"本机", "vars":[{"key":"value","value":"HIDDEN"}]
        }],
        "requests":[{"body":"HIDDEN"},{"quick":true}],
        "scenarios":[{"steps":["HIDDEN"]}],
        "suites":[{}, {}, {}],
        "history":[{"created":1},{"created":now()}],
        "models":{"Entry":{"example":"HIDDEN"}}
    });
    db.0.execute(
        "INSERT INTO projects VALUES ('z', 5, ?1)",
        [doc.to_string()],
    )
    .unwrap();
    db.0.execute(
        "INSERT INTO projects VALUES ('a', 7, ?1)",
        [r#"{"id":"a","revision":7,"name":"旧项目","active_env":"missing"}"#],
    )
    .unwrap();
    let list = db.project_summaries(None).unwrap();
    assert_eq!(
        serde_json::to_value(&list).unwrap(),
        json!([
            {"id":"z","name":"商店","revision":5,"active_environment":"本机","requests":2,"scenarios":1,"suites":3},
            {"id":"a","name":"旧项目","revision":7,"active_environment":null,"requests":0,"scenarios":0,"suites":0}
        ])
    );
    assert_eq!(list[..1], db.project_summaries(Some("z")).unwrap());
    let scoped = db.load_project("z").unwrap().unwrap();
    assert_eq!(scoped.history.len(), 1);
    assert_eq!(scoped, db.projects().unwrap()[0]);
}

#[test]
fn ui_session_survives_restart_and_rejects_invalid_json() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(dir.path()).unwrap();
    assert_eq!(db.session().unwrap(), "{}");
    let state = r#"{"active":"中文","split":0.48}"#;
    db.save_session(state).unwrap();
    drop(db);
    let db = Database::open(dir.path()).unwrap();
    assert!(db.save_session("unfinished").is_err());
    assert_eq!(db.session().unwrap(), state);
}

#[test]
fn unrecognized_version_never_recreates_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    let mut p = project();
    db.save(&mut p).unwrap();
    db.0.execute_batch("PRAGMA user_version=99").unwrap();
    drop(db);
    assert!(Database::open(dir.path()).is_err());
    let raw = Connection::open(dir.path().join("apikit.sqlite3")).unwrap();
    let version: i64 = raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 99);
    assert_eq!(Database(raw).projects().unwrap(), [p]);
}

#[test]
fn corrupt_document_fails_instead_of_resetting_project_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    let mut p = project();
    db.save(&mut p).unwrap();
    db.0.execute_batch("UPDATE projects SET document='broken'")
        .unwrap();
    assert!(db.projects().is_err());
    let data: String =
        db.0.query_row("SELECT document FROM projects", [], |r| r.get(0))
            .unwrap();
    assert_eq!(data, "broken");
}

#[test]
fn aborted_write_preserves_snapshot_and_caller() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    let mut p = project();
    db.save(&mut p).unwrap();
    let original = p.clone();
    db.0.execute_batch(
        "CREATE TRIGGER fail BEFORE UPDATE ON projects BEGIN SELECT RAISE(ABORT,'full'); END;",
    )
    .unwrap();
    p.name = "未保存的更改".into();
    assert!(db.save(&mut p).is_err());
    assert_eq!(p.revision, original.revision);
    assert_eq!(p.name, "未保存的更改");
    assert_eq!(db.projects().unwrap(), [original]);
}

#[test]
fn preserves_templates_and_query_bytes_masks_userinfo_and_encoded_keys() {
    let mut req = Request::new();
    req.url="https://person:literal@example.test/路径?a&a=&a=one+two&b=%2F&access%5Ftoken=literal&empty#api-key=literal".into();
    req.headers = vec![
        Row::new("Authorization", "Bearer {{token}}"),
        Row::new("x-api-key", "literal"),
    ];
    req.auth_value = "{{secret}}".into();
    req.body = r#"{"a":"ordinary", "password": "{{pwd}}"}"#.into();
    let safe = redact(&req);
    assert_eq!(
        safe.url,
        format!(
            "https://{PRIVATE}@example.test/路径?a&a=&a=one+two&b=%2F&access%5Ftoken={PRIVATE}&empty#api-key={PRIVATE}"
        )
    );
    assert_eq!(safe.headers[0], req.headers[0]);
    assert_eq!(safe.headers[1].value, PRIVATE);
    assert_eq!(safe.auth_value, req.auth_value);
    assert_eq!(safe.body, req.body);
    assert_eq!(redact(&safe), safe);
}

#[test]
fn session_literals_never_written_even_inside_reports_or_snapshots() {
    const SECRET: &str = "private-sentinel-4378";
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    let mut p = project();
    let mut req = Request::new();
    req.auth_kind = "basic".into();
    req.auth_key = SECRET.into();
    req.auth_value = SECRET.into();
    req.cookies.push(Row::new("myCookie", SECRET));
    req.pre.push(Row::new("PASSWORD", SECRET));
    req.form.push(Row::new("access_token", SECRET));
    req.headers.push(Row::new("X-Api-Key", SECRET));
    req.url = format!("https://example.test/?a=x&apiKey={SECRET}");
    req.body = json!({"rows":[{"session_id":SECRET,"count":3}]}).to_string();
    req.rules.push(Rule {
        path: "$.user.password".into(),
        expected: SECRET.into(),
        ..Default::default()
    });
    req.example = json!({"result":{"client_secret":SECRET}}).to_string();
    p.models.insert(
        "User".into(),
        json!({"type":"object","properties":{"password":{"type":"string","example":SECRET}}}),
    );
    p.requests.push(req.clone());
    p.environments.push(Environment {
        vars: vec![Row {
            secret: true,
            ..Row::new("custom", SECRET)
        }],
        ..Default::default()
    });
    p.scenarios.push(Scenario {
        data: vec![[("API_KEY".to_owned(), SECRET.to_owned())].into()],
        ..Default::default()
    });
    let resp = Response {
        status: 200,
        size: 50,
        elapsed_ms: 12,
        error: format!("连接失败 {SECRET}"),
        body: SECRET.into(),
        ..Default::default()
    };
    let item = history(&req, &resp);
    assert_eq!(item.status, 200);
    assert_eq!(item.elapsed_ms, 12);
    assert!(!serde_json::to_string(&item).unwrap().contains(SECRET));
    p.history.push(History {
        request: req,
        error: SECRET.into(),
        ..item
    });
    p.reports.push(Report {
        steps: vec![StepResult {
            error: SECRET.into(),
            checks: vec![
                Check {
                    expected: SECRET.into(),
                    actual: format!("Bearer {SECRET}"),
                    ..Default::default()
                },
                Check {
                    label: "user.token".into(),
                    actual: "unknown-secret".into(),
                    ..Default::default()
                },
                Check {
                    label: "$.price".into(),
                    actual: "43".into(),
                    expected: "42".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut before = p.clone();
    assert!(has_private(&p));
    assert!(db.save(&mut p).unwrap());
    before.revision = 1;
    assert_eq!(p, before);
    let saved = db.projects().unwrap().remove(0);
    assert!(!has_private(&saved));
    assert_eq!(saved.requests[0].auth_value, PRIVATE);
    assert_eq!(
        saved.models["User"]["properties"]["password"]["type"],
        "string"
    );
    assert_eq!(
        saved.models["User"]["properties"]["password"]["example"],
        PRIVATE
    );
    assert_eq!(saved.reports[0].steps[0].checks[2].actual, "43");
    assert!(
        !serde_json::to_string(&saved)
            .unwrap()
            .contains("unknown-secret")
    );
    let exported = sanitized(&p);
    assert!(exported.history.is_empty() && exported.reports.is_empty());
    assert!(!serde_json::to_string(&exported).unwrap().contains(SECRET));
    drop(db);
    for entry in fs::read_dir(dir.path()).unwrap() {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        assert!(!bytes.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()));
    }
}

#[test]
fn preserve_local_file_bindings_but_strip_from_portable_copies() {
    let mut p = project();
    let mut req = Request::new();
    req.body_kind = "binary".into();
    req.body = "/example/file.bin".into();
    req.form.push(Row {
        file: true,
        ..Row::new("upload", "/example/other.bin")
    });
    p.requests.push(req.clone());
    assert_eq!(privacy::local_copy(&p).0.requests[0], req);
    let safe = sanitized(&p);
    assert!(safe.requests[0].body.is_empty());
    assert!(safe.requests[0].form[0].value.is_empty());
}

#[test]
fn retention_is_bounded_even_with_out_of_order_events() {
    let mut p = project();
    let base = now();
    p.history = (0..MAX_HISTORY + 2)
        .map(|n| History {
            created: base - n as u64,
            ..Default::default()
        })
        .rev()
        .collect();
    p.reports = (0..MAX_REPORTS + 2)
        .map(|n| Report {
            created: base - n as u64,
            ..Default::default()
        })
        .rev()
        .collect();
    let (safe, _) = privacy::local_copy(&p);
    assert_eq!(safe.history.len(), MAX_HISTORY);
    assert_eq!(safe.history[0].created, base);
    assert_eq!(safe.reports.len(), MAX_REPORTS);
    assert_eq!(safe.reports[0].created, base);
    p.history = vec![History {
        created: base - MAX_AGE - 1,
        ..Default::default()
    }];
    assert!(privacy::local_copy(&p).0.history.is_empty());
}

#[test]
fn masks_unstructured_sensitive_payloads_without_discarding_ordinary_data() {
    let mut req = Request::new();
    for s in [
        "password=literal&name=alice",
        "<xml><secret>literal</secret></xml>",
        r#"{"token":"literal","#,
    ] {
        req.body = s.into();
        assert_eq!(redact(&req).body, PRIVATE);
    }
    for s in [
        "text as typed",
        r#"{ "code": 20, "items": [] }"#,
        "<xml>ordinary</xml>",
    ] {
        req.body = s.into();
        assert_eq!(redact(&req).body, s);
    }
}

#[test]
fn credentials_in_urls_do_not_reappear_in_labels_or_environment_bases() {
    let mut p = project();
    let url = "https://public.test/path?token=secret?stillsecret";
    p.environments.push(Environment {
        vars: vec![Row::new("baseUrl", url)],
        ..Default::default()
    });
    let mut req = Request::new();
    req.url = url.into();
    req.name = url.into();
    req.rules.push(Rule {
        source: "json".into(),
        path: "$.token".into(),
        op: "capture".into(),
        expected: "renewal".into(),
        ..Default::default()
    });
    p.requests.push(req);
    let safe = sanitized(&p);
    let saved = &safe.requests[0];
    assert!(!saved.url.contains("secret"));
    assert_eq!(saved.name, saved.url);
    assert_eq!(safe.environments[0].vars[0].value, saved.url);
    assert_eq!(saved.rules[0].expected, "renewal");
}

#[test]
fn large_inputs_need_explicit_replacement_when_reopened_from_history() {
    let mut req = Request::new();
    req.body_kind = "json".into();
    req.body = "x".repeat(100_000);
    let item = history(&req, &Response::default());
    assert_eq!(item.request.body, PRIVATE);
    assert_eq!(req.body.len(), 100_000);
}

#[test]
fn browser_copy_redacts_referer_and_percent_encoded_form_keys() {
    let mut req = Request::new();
    req.headers.push(Row::new(
        "REFERER",
        "{{baseUrl}}/index?api_key=literal&tag=a+b",
    ));
    req.headers.push(Row::new(
        "Content-Type",
        "application/x-www-form-urlencoded; charset=utf-8",
    ));
    req.body_kind = "text".into();
    req.body = "p=2&access%5ftoken=literal&tag=a%2Bb&tag=2".into();
    let safe = redact(&req);
    assert_eq!(
        safe.headers[0].value,
        format!("{{{{baseUrl}}}}/index?api_key={PRIVATE}&tag=a+b")
    );
    assert_eq!(
        safe.body,
        format!("p=2&access%5ftoken={PRIVATE}&tag=a%2Bb&tag=2")
    );
}

#[test]
fn unsanitized_drafts_cannot_bypass_credential_policy_through_ui_state() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(dir.path()).unwrap();
    let mut draft = Request::new();
    draft.url = "https://example.test/?api-key=literal".into();
    let valid = json!({"tabs":[redact(&draft)]}).to_string();
    db.save_session(&valid).unwrap();
    let unsafe_json = json!({"tabs":[draft]}).to_string();
    assert!(db.save_session(&unsafe_json).is_err());
    assert!(
        db.save_session(r#"{"vars":[{"key":"x","value":"literal","secret":true}]}"#)
            .is_err()
    );
    assert_eq!(db.session().unwrap(), valid);
}

#[test]
fn query_state_survives_save_url_edits_and_portable_roundtrip() {
    use crate::http::{edit_url, request_query, set_request_query};
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path()).unwrap();
    let mut p = project();
    let mut req = Request::new();
    req.url = "https://example.test/items?flag&q=a+b&q=gone&q=%2B#docs".into();
    let mut rows = request_query(&req);
    rows[1].description = "第一条".into();
    rows[2].description = "停用参数".into();
    rows[2].enabled = false;
    rows[3].description = "第二条".into();
    set_request_query(&mut req, &rows);
    assert_eq!(req.url, "https://example.test/items?flag&q=a+b&q=%2B#docs");
    p.requests.push(req);
    db.save(&mut p).unwrap();
    let saved = db.projects().unwrap().remove(0);
    assert_eq!(request_query(&saved.requests[0]), rows);
    let package = crate::import::export(&saved).unwrap();
    let (mut imported, _) = crate::import::parse(&package).unwrap();
    let req = &mut imported.requests[0];
    assert_eq!(request_query(req), rows);
    let url = "https://example.test/items?flag&q=c%20d&q=%2B#docs";
    rows[1].value = "c d".into();
    assert_eq!(edit_url(req, url.into()), rows);
    set_request_query(req, &rows);
    assert_eq!(req.url, url);
    rows[2].enabled = true;
    set_request_query(req, &rows);
    assert_eq!(
        req.url,
        "https://example.test/items?flag&q=c%20d&q=gone&q=%2B#docs"
    );
}

#[test]
fn query_private_values_are_excluded_from_disk_exports_and_history() {
    use crate::http::{request_query, set_request_query};
    let mut p = project();
    let mut req = Request::new();
    req.url="https://example.test/?key=private-key-value&access%5Ftoken=private-token-value&key=private-hidden-value".into();
    let mut rows = request_query(&req);
    rows[1].enabled = false;
    rows[1].description = "令牌".into();
    rows[2].enabled = false;
    rows[0].description = "private-token-value".into();
    set_request_query(&mut req, &rows);
    let history = history(&req, &Response::default());
    assert!(history.request.query_state.disabled.is_empty());
    assert!(history.request.query_state.notes.is_empty());
    p.requests.push(req);
    p.history.push(history);
    let (local, private) = privacy::local_copy(&p);
    assert!(private);
    let restored = request_query(&local.requests[0]);
    assert_eq!(restored[1].description, "令牌");
    assert!(restored.iter().all(|r| r.value == PRIVATE));
    for output in [
        serde_json::to_string(&local).unwrap(),
        crate::import::export(&p).unwrap(),
    ] {
        assert!(!output.contains("private-"));
    }
}
