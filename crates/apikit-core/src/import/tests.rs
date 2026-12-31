use super::*;
use crate::{History, Report, Scenario};
use serde_json::json;

fn resource_package() -> Value {
    json!({
        "format": "apikit",
        "version": 1,
        "project": {
            "name": "书店",
            "description": "接口与示例",
            "folders": ["商品"],
            "modules": [{"id": "m1", "name": "仓库", "folders": ["商品"]}],
            "documents": [
                {"id":"intro", "name":"入门", "body":"# 使用指南"},
                {"id":"guide", "name":"出入库", "module_id":"m1", "body":"# 库存"}
            ],
            "models":{"Item":{"type":"object"}, "Title":{"type":"string"}},
            "model_modules":{"Item":"m1"},
            "requests":[
                {"id":"a","folder":"商品"},
                {"id":"b","quick":true,"module_id":"m1"},
                {"id":"c","module_id":"m1","folder":"商品","schema":"{\"$ref\":\"#/components/schemas/Item\"}"}
            ],
            "datasets":[{"id":"set","name":"书单","rows":[{"isbn":"1001"}]}],
            "scenarios":[{"id":"s","name":"盘点","folder":"回归","steps":["b","c","b"],"dataset_id":"set"}]
        }
    })
}

#[test]
fn project_copy_rebinds_module_owners_and_reusable_datasets() {
    let (p, notes) = parse(&resource_package().to_string()).unwrap();
    assert!(notes.is_empty());
    let (copy, notes) = parse(&export(&p).unwrap()).unwrap();
    assert!(notes.is_empty());
    assert_ne!(p.modules[0].id, copy.modules[0].id);
    assert_ne!(p.documents[1].id, copy.documents[1].id);
    assert_ne!(p.datasets[0].id, copy.datasets[0].id);
    assert_eq!(copy.description, "接口与示例");
    assert_eq!(copy.folders, copy.modules[0].folders);
    assert!(copy.requests[0].module_id.is_empty());
    assert!(copy.documents[0].module_id.is_empty());
    assert_eq!(copy.documents[1].body, "# 库存");
    assert_eq!(copy.documents[1].module_id, copy.modules[0].id);
    assert_eq!(copy.model_modules["Item"], copy.modules[0].id);
    assert!(copy.requests[1].quick);
    assert_eq!(copy.requests[1].module_id, copy.modules[0].id);
    assert_eq!(copy.requests[2].module_id, copy.modules[0].id);
    assert_eq!(copy.requests[2].schema, p.requests[2].schema);
    assert_eq!(copy.scenarios[0].folder, "回归");
    assert_eq!(copy.scenarios[0].dataset_id, copy.datasets[0].id);
    assert_eq!(copy.datasets[0].rows[0]["isbn"], "1001");
    assert_eq!(copy.scenarios[0].steps[2], copy.requests[1].id);
}

#[test]
fn suites_and_conditions_round_trip_in_scene_order_with_fresh_ids() {
    let mut input = resource_package();
    let source = &mut input["project"];
    source["scenarios"][0]["options"] = json!([
        {"variable":"isbn","op":"eq","expected":"1001","repeat":3,"delay_ms":15},
        {"disabled":true},
        {"op":"groups","groups":[
            [{"variable":"isbn","op":"eq","expected":"1001"},{"variable":"draft","op":"missing"}],
            [{"variable":"override","op":"exists"}]
        ]}
    ]);
    source["scenarios"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"s2","steps":["a"]}));
    source["suites"] = json!([
        {"id":"t","name":"库存回归","scene_ids":["s2","s"],"stop_on_fail":true},
        {"id":"empty","name":"待配置"}
    ]);
    let (p, warnings) = parse(&input.to_string()).unwrap();
    assert!(warnings.is_empty());
    let (copy, _) = parse(&export(&p).unwrap()).unwrap();
    let suite = &copy.suites[0];
    assert!(suite.stop_on_fail && copy.suites[1].scene_ids.is_empty());
    assert_ne!(suite.id, p.suites[0].id);
    assert_ne!(suite.scene_ids, p.suites[0].scene_ids);
    assert_eq!(
        suite.scene_ids,
        [copy.scenarios[1].id.clone(), copy.scenarios[0].id.clone()]
    );
    let options = &copy.scenarios[0].options;
    assert_eq!(options, &p.scenarios[0].options);
    assert_eq!(options[0].expected, "1001");
    assert!(options[1].disabled);
    assert_eq!(options[2].groups[0][0].expected, "1001");
    assert_eq!(options[2].groups[1][0].variable, "override");
    assert_eq!(
        crate::runner::planned_steps(&copy, &copy.scenarios[0]).unwrap(),
        4
    );
}

#[test]
fn invalid_suite_links_and_step_options_are_rejected_before_rekeying() {
    let mut input = resource_package();
    for suites in [
        json!([{"id":"t","name":"x","scene_ids":["s","s"]}]),
        json!([{"id":"t","name":"x","scene_ids":["missing"]}]),
        json!([{"id":"t","name":"x"},{"id":"t","name":"y"}]),
        json!([{"id":"t","name":"x"},{"id":"q","name":" x "}]),
        json!([{"id":"t","name":" "}]),
        json!([{"id":"","name":"x"}]),
    ] {
        input["project"]["suites"] = suites;
        assert!(parse(&input.to_string()).is_err());
    }
    input["project"]["suites"] = json!([]);
    for options in [
        json!([{"repeat":101}]),
        json!([{"delay_ms":60001}]),
        json!([{"op":"eq","variable":" "}]),
        json!([{"op":"other"}]),
        json!([{"op":"groups"}]),
        json!([{"op":"groups","groups":[[]]}]),
        json!([{"groups":[[{"variable":"x","op":"exists"}]]}]),
        json!([{"op":"groups","groups":[[{"variable":"x","op":"bad"}]]}]),
        json!([{}, {}, {}, {}]),
    ] {
        input["project"]["scenarios"][0]["options"] = options;
        assert!(parse(&input.to_string()).is_err());
    }
    let (mut p, _) = parse(&resource_package().to_string()).unwrap();
    p.scenarios = (0..101)
        .map(|_| Scenario {
            id: id(),
            ..Default::default()
        })
        .collect();
    p.suites.push(crate::Suite {
        id: id(),
        name: "回归".into(),
        scene_ids: p.scenarios.iter().map(|s| s.id.clone()).collect(),
        ..Default::default()
    });
    assert!(export(&p).is_err());
    p.suites[0].scene_ids.pop();
    assert!(export(&p).is_ok());
}

#[test]
fn reject_ambiguous_or_dangling_resource_references() {
    for path in [
        "/modules/0/id",
        "/documents/1/module_id",
        "/requests/1/module_id",
        "/model_modules/Item",
        "/scenarios/0/dataset_id",
        "/datasets/0/id",
    ] {
        let mut input = resource_package();
        *input["project"].pointer_mut(path).unwrap() = json!("absent");
        assert!(parse(&input.to_string()).is_err(), "{path}");
    }
    let mut input = resource_package();
    input["project"]["model_modules"]["missing"] = json!("m1");
    assert!(parse(&input.to_string()).is_err());
    for key in ["modules", "documents", "datasets"] {
        let mut input = resource_package();
        let rows = input["project"][key].as_array_mut().unwrap();
        rows.push(rows[0].clone());
        assert!(parse(&input.to_string()).is_err(), "{key}");
    }
}

#[test]
fn legacy_packages_default_to_normal_requests_and_inline_data() {
    let input = json!({"format":"apikit","version":1,"project":{
        "name":"旧项目","requests":[{"id":"a","folder":"商品"}],
        "scenarios":[{"id":"s","steps":["a"],"data":[{"size":"4"}]}]
    }});
    let (p, notes) = parse(&input.to_string()).unwrap();
    assert!(notes.is_empty());
    assert!(!p.requests[0].quick);
    assert!(p.requests[0].module_id.is_empty());
    assert!(p.scenarios[0].dataset_id.is_empty());
    assert!(p.scenarios[0].options.is_empty() && p.suites.is_empty());
    assert_eq!(p.scenarios[0].data[0]["size"], "4");
    assert_eq!(p.scenarios[0].steps[0], p.requests[0].id);
}

#[test]
fn documentation_only_package_is_not_an_empty_import() {
    let input = json!({"format":"apikit","version":1,"project":{
        "name":"资料库","requests":[],"documents":[{"id":"d","name":"手册","body":"# 指南"}]
    }});
    let (p, notes) = parse(&input.to_string()).unwrap();
    assert!(notes.is_empty());
    assert_eq!(p.documents[0].body, "# 指南");
}

#[test]
fn markdown_inline_templates_survive_but_literal_credentials_do_not() {
    let mut package = resource_package();
    let guide = "示例 `Authorization: Bearer {{token}}`\nhttps://example.test?q=1\n";
    package["project"]["documents"][0]["body"] = json!(format!("{guide}password=`MARKER`"));
    let (p, notes) = parse(&package.to_string()).unwrap();
    assert!(!notes.is_empty());
    assert_eq!(p.documents[0].body, format!("{guide}{}", store::PRIVATE));
    assert!(!export(&p).unwrap().contains("MARKER"));
}

#[test]
fn package_roundtrip_rekeys_every_owner_and_preserves_step_order() {
    let r1 = Request {
        url: "{{baseUrl}}/items".into(),
        ..Request::new()
    };
    let r2 = Request {
        url: "{{baseUrl}}/item/{{id}}".into(),
        ..Request::new()
    };
    let scene = Scenario {
        id: "flow".into(),
        steps: vec![r1.id.clone(), r2.id.clone(), r2.id.clone()],
        data: vec![BTreeMap::from([("sku".into(), "A17".into())])],
        ..Default::default()
    };
    let src = Project {
        id: "original".into(),
        revision: 11,
        requests: vec![r1, r2],
        scenarios: vec![scene],
        environments: vec![Environment {
            id: "testing".into(),
            name: "测试".into(),
            vars: vec![Row::new("baseUrl", "https://example.test")],
        }],
        active_env: "testing".into(),
        name: "商店".into(),
        ..Default::default()
    };
    let package = export(&src).unwrap();
    let (dst, notes) = parse(&package).unwrap();
    assert_eq!(notes, Vec::<String>::new());
    assert_eq!(src.revision, 11);
    assert_eq!(dst.revision, 0);
    assert_ne!(dst.id, src.id);
    assert_ne!(dst.active_env, src.active_env);
    assert_eq!(dst.active_env, dst.environments[0].id);
    assert_eq!(dst.values(), src.values());
    assert_ne!(dst.scenarios[0].id, src.scenarios[0].id);
    assert_eq!(
        dst.scenarios[0].steps,
        vec![
            dst.requests[0].id.clone(),
            dst.requests[1].id.clone(),
            dst.requests[1].id.clone()
        ]
    );
    assert_ne!(dst.requests[0].id, src.requests[0].id);
    assert_eq!(dst.scenarios[0].data, src.scenarios[0].data);
    let (copy, _) = parse(&package).unwrap();
    assert_ne!(copy.id, dst.id);
    assert_ne!(copy.requests[0].id, dst.requests[0].id);
}

#[test]
fn portable_content_is_redacted_in_both_directions() {
    let mut upload = Row::new("file", "/private/MARKER.xlsx");
    upload.file = true;
    let r = Request {
        headers: vec![Row::new("Authorization", "Bearer MARKER")],
        auth_value: "MARKER".into(),
        form: vec![upload],
        body_kind: "multipart".into(),
        example: r#"{"token":"MARKER","price":42}"#.into(),
        ..Request::new()
    };
    let original = Project {
        name: "测试".into(),
        requests: vec![
            r,
            Request {
                body_kind: "binary".into(),
                body: "/private/MARKER".into(),
                ..Request::new()
            },
        ],
        reports: vec![Report {
            name: "MARKER".into(),
            ..Default::default()
        }],
        history: vec![History {
            error: "MARKER".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let portable = export(&original).unwrap();
    assert!(!portable.contains("MARKER"));
    assert!(portable.contains("price"));
    let unsafe_input = json!({"format":"apikit","version":1,"project":original});
    let (clean, warnings) = parse(&unsafe_input.to_string()).unwrap();
    assert!(!clean.requests[0].form[0].value.contains("MARKER"));
    assert!(clean.history.is_empty() && clean.reports.is_empty());
    assert!(clean.requests[1].body.is_empty());
    assert!(!serde_json::to_string(&clean).unwrap().contains("MARKER"));
    assert!(!warnings.join("").contains("MARKER"));
    assert!(!warnings.is_empty());
}

#[test]
fn broken_package_is_rejected_before_persistence() {
    let mut package = json!({"format":"apikit","version":1,"project":{"name":"p","requests":[{"id":"A"},{"id":"A"}]}});
    assert!(parse(&package.to_string()).is_err());
    package["project"]["requests"] = json!([{"id":"X"}]);
    package["project"]["scenarios"] = json!([{"id":"s","steps":["A"]}]);
    assert!(parse(&package.to_string()).is_err());
    package["project"]["scenarios"] = json!([]);
    package["project"]["active_env"] = json!("missing");
    assert!(parse(&package.to_string()).is_err());
    package["project"]["active_env"] = json!("");
    package["version"] = json!(2);
    assert!(parse(&package.to_string()).is_err());
}

#[test]
fn rejects_unsupported_or_malformed_data_without_echoing_source() {
    for s in [
        "",
        "[]",
        r#"{"MARKER":"x"}"#,
        r#"{"openapi":"2.0.0"}"#,
        r#"{"openapi":"3.1.0"}"#,
        r#"{"format":"apikit","version":1,"project":{"requests":"MARKER"}}"#,
        r#"{"info":{"schema":"v1.0.0"},"item":[]}"#,
    ] {
        assert!(!parse(s).unwrap_err().contains("MARKER"));
    }
    assert!(parse(&" ".repeat(MAX_BYTES + 1)).is_err());
}

#[test]
fn openapi_local_refs_form_parameters_and_overrides() {
    let doc = json!({
        "openapi":"3.0.3","info":{"title":"商品","description":"商品手册"},
        "servers":[{"url":"https://{sub}.test/v1/","variables":{"sub":{"default":"shop"}}}],
        "components":{
            "parameters":{"id":{"name":"id","in":"path","required":true,"schema":{"example":42}}},
            "schemas":{"Item":{"type":"object","properties":{"name":{"type":"string","example":"树莓"}}}},
            "requestBodies":{"form":{"content":{"multipart/form-data":{"schema":{"type":"object","properties":{
                "avatar":{"type":"string","format":"binary","example":"/private/NOT_IMPORTED"},
                "note":{"type":"string","default":"test"}
            }}}}}},
            "securitySchemes":{"Key":{"type":"apiKey","in":"header","name":"X-Key"}}
        },
        "security":[{"Key":[]}],
        "paths":{"/items/{id}":{
            "parameters":[{"$ref":"#/components/parameters/id"},{"name":"tag","in":"query","example":"ignored"}],
            "post":{"summary":"头像","tags":["商品","个人信息"],"parameters":[
                {"name":"tag","in":"query","example":["a b","100%"]},
                {"name":"X-Flag","in":"header","schema":{"default":true}}
            ],"requestBody":{"$ref":"#/components/requestBodies/form"},
            "responses":{"201":{"content":{"application/json":{
                "schema":{"$ref":"#/components/schemas/Item"},
                "examples":{"foo":{"value":{"id":42}}}
            }}}}}}}
    });
    let (p, _) = parse(&doc.to_string()).unwrap();
    let r = &p.requests[0];
    assert_eq!(p.description, "商品手册");
    assert_eq!(r.url, "{{baseUrl}}/items/{{id}}?tag=a+b&tag=100%25");
    assert_eq!(p.values()["baseUrl"], "https://shop.test/v1");
    assert_eq!(r.method, "POST");
    assert_eq!(r.name, "头像");
    assert_eq!(r.folder, "商品");
    assert_eq!(r.auth_key, "X-Key");
    assert_eq!(r.auth_kind, "api-key");
    assert_eq!(r.headers[0], Row::new("X-Flag", "true"));
    assert_eq!(r.pre[0], Row::new("id", "42"));
    assert_eq!(r.body_kind, "multipart");
    assert!(r.form[0].file && r.form[0].value.is_empty());
    assert_eq!(r.form[1].value, "test");
    assert_eq!(r.example, r#"{"id":42}"#);
    assert!(r.schema.contains("#/components/schemas/Item"));
    assert_eq!(p.models.len(), 1);
}

#[test]
fn openapi_31_nested_sample_and_local_response_reference() {
    let doc = json!({
        "openapi":"3.1.0","info":{"title":"商店"},
        "servers":[{"url":"https://example.test"}],
        "paths":{"/create":{"post":{
            "operationId":"createItem","servers":[{"url":"https://api.test/base"}],
            "requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Order"}}}},
            "responses":{"200":{"$ref":"#/components/responses/success"}}
        }}},
        "components":{
            "responses":{"success":{"content":{"application/json":{"schema":{"examples":[{"ok":true}]}}}}},
            "schemas":{
                "Order":{"properties":{
                    "items":{"type":"array","items":{"$ref":"#/components/schemas/Item"}},
                    "auto":{"type":"string","readOnly":true}
                }},
                "Item":{"allOf":[{"$ref":"#/components/schemas/Price"},{"properties":{"name":{"type":"string","default":"商品"}}}]},
                "Price":{"properties":{"price":{"type":"integer","examples":[42]}}}
            }
        }
    });
    let (p, _) = parse(&format!("\u{feff}{}", doc)).unwrap();
    let r = &p.requests[0];
    assert_eq!(r.name, "createItem");
    assert_eq!(r.url, "https://api.test/base/create");
    assert_eq!(
        serde_json::from_str::<Value>(&r.body).unwrap(),
        json!({"items":[{"price":42,"name":"商品"}]})
    );
    assert_eq!(r.example, r#"{"ok":true}"#);
}

#[test]
fn references_do_not_open_external_paths_and_schema_cycles_stop() {
    let doc = json!({"openapi":"3.1.1","components":{
        "schemas":{"Node":{"type":"object","properties":{"child":{"$ref":"#/components/schemas/Node"}}}},
        "parameters":{"loop":{"$ref":"#/components/parameters/loop"}}
    },"paths":{
        "/a":{"post":{
            "parameters":[{"$ref":"#/components/parameters/loop"}],
            "requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Node"}}}},
            "responses":{"200":{"$ref":"https://example.test/not-read.json"}}
        }},
        "/b":{"$ref":"file:///example.json"}
    }});
    let (p, notes) = parse(&doc.to_string()).unwrap();
    assert_eq!(p.requests.len(), 1);
    assert!(p.requests[0].body.len() < 256);
    assert!(notes.iter().any(|m| m.contains("外部")));
    assert!(!notes.join("").contains("example.test"));
}

#[test]
fn project_scale_preview_and_reimport_preserve_counts() {
    let paths: serde_json::Map<_, _> = (0..134)
        .map(|i| {
            (
                format!("/item/{i}"),
                json!({"get":{"tags":["商品","其他"]}}),
            )
        })
        .collect();
    let models: serde_json::Map<_, _> = (0..118)
        .map(|i| (format!("Item{i}"), json!({"type":"object"})))
        .collect();
    let doc = json!({"openapi":"3.0.0","paths":paths,"components":{"schemas":models}});
    let (p, _) = parse(&doc.to_string()).unwrap();
    let (p, _) = parse(&export(&p).unwrap()).unwrap();
    assert_eq!(p.requests.len(), 134);
    assert_eq!(p.models.len(), 118);
    assert_eq!(p.folders, vec!["商品"]);
}

#[test]
fn postman_collection_preserves_public_variables_and_drops_scripts() {
    let doc = json!({
        "info":{"schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json","name":"示例","description":{"content":"集合说明"}},
        "variable":[{"key":"host","value":"https://example.test"}],
        "auth":{"type":"bearer","bearer":[{"key":"token","value":"MARKER"}]},
        "item":[{"name":"目录","item":[{"name":"查询","event":[{"script":{"exec":["MARKER"]}}],
                "request":{"method":"post","url":{
                    "raw":"{{host}}/users/:id?x=1&skip=2",
                    "query":[{"key":"x","value":"1"},{"key":"skip","value":"2","disabled":true}],
                    "variable":[{"key":"id","value":"42"}]
                },"body":{"mode":"raw","raw":"{}","options":{"raw":{"language":"json"}}}
                },"response":[{"body":"ok"}]
        }]}]
    });
    let (p, notes) = parse(&doc.to_string()).unwrap();
    let r = &p.requests[0];
    assert_eq!(p.description, "集合说明");
    assert_eq!(r.folder, "目录");
    assert_eq!(r.method, "POST");
    assert_eq!(r.url, "{{host}}/users/{{id}}?x=1");
    assert_eq!(r.pre[0], Row::new("id", "42"));
    assert_eq!(r.auth_kind, "bearer");
    assert_eq!(r.body_kind, "json");
    assert_eq!(p.values()["host"], "https://example.test");
    assert_eq!(r.example, "ok");
    assert!(!serde_json::to_string(&p).unwrap().contains("MARKER"));
    assert!(notes.iter().any(|n| n.contains("脚本")));
}
