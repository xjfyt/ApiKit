use super::*;
use apikit_core::Rule;
use serde_json::json;

fn request(example: &str, schema: Value) -> Request {
    Request {
        example: example.into(),
        schema: schema.to_string(),
        url: "{{baseUrl}}/v1/orders/{{orderId}}?lang=zh".into(),
        method: "POST".into(),
        ..Request::new()
    }
}

#[test]
fn paths_keep_templates_and_strip_all_origin_and_query_data() {
    for (raw, expected) in [
        (
            "https://service.test:8040/orders/{id}?lang=zh#more",
            "/orders/{id}",
        ),
        ("http://{{host}}:{{port}}/v2/:item", "/v2/:item"),
        ("{{apiRoot}}/商品/{{id}}/?key=a", "/商品/{{id}}/"),
        ("{{baseUrl}}", "/"),
        ("HTTPS://demo.test?x=1", "/"),
        ("v1/orders?tag=1", "/v1/orders"),
        (":tenant/orders/{id}", "/:tenant/orders/{id}"),
        ("/items/%E4%B8%AD", "/items/%E4%B8%AD"),
        ("/", "/"),
    ] {
        assert_eq!(path(raw).unwrap(), expected);
    }
    for raw in [
        "",
        "#empty",
        "//server/path",
        "file:///tmp/test",
        "ws://service/x",
        "https:///x",
        "relative/../x",
        "/a//b",
        "/a/../",
        "/a/%2e%2E/x",
        "/a/%2F/x",
        "/a/%ZZ",
        "/empty/{}",
        "/mixed/p{{id}}",
        "/x/{{id}",
        "https://user:pass@example.test/items",
        "{{base}}suffix/x",
        "/x/{{__APIKIT_PRIVATE__}}",
    ] {
        assert!(path(raw).is_err(), "{raw}");
    }
}

#[test]
fn explicit_example_can_simulate_an_error_without_using_inputs_or_the_success_schema() {
    let mut r = request(r#"{"error":"商品不存在"}"#, json!({"type":"array"}));
    r.body = "never-use-request-body".into();
    r.auth_value = "private-auth".into();
    r.rules = vec![
        Rule {
            source: "json".into(),
            op: "eq".into(),
            expected: "502".into(),
            ..Default::default()
        },
        Rule {
            source: "status".into(),
            op: "eq".into(),
            expected: "999".into(),
            ..Default::default()
        },
        Rule {
            source: "status".into(),
            op: "eq".into(),
            expected: "404".into(),
            ..Default::default()
        },
    ];
    let sample = prepare(&r, &Project::default()).unwrap();
    assert_eq!(sample.status, 404);
    assert!(!sample.generated);
    assert_eq!(sample.path, "/v1/orders/{{orderId}}");
    assert_eq!(
        serde_json::from_str::<Value>(&sample.body).unwrap(),
        json!({"error":"商品不存在"})
    );
    let mut quick = r;
    quick.quick = true;
    assert!(prepare(&quick, &Project::default()).is_err());
}

#[test]
fn samples_cannot_publish_variables_or_private_values_including_model_annotations() {
    let mut p = Project::default();
    p.models.insert(
        "Order".into(),
        json!({"type":"object","properties":{
            "memo":{"writeOnly":true},
            "pin":{"type":"string","format":"password"}
        }}),
    );
    for raw in [
        r#"{"memo":"blocked"}"#,
        r#"{"pin":"blocked"}"#,
        r#"{"name":"{{user}}"}"#,
        r#"{"name":"\u007b\u007b__APIKIT_PRIVATE__}}"}"#,
        r#"{"name":"Bearer blocked"}"#,
        r#"{"name":"https://user:blocked@example.com/"}"#,
        r#"{"name":"token=blocked"}"#,
        r#"{"nested":[{"api_key":"blocked"}]}"#,
        r#"{"name":"blocked","name":"public"}"#,
    ] {
        let r = request(raw, json!({"$ref":"#/components/schemas/Order"}));
        let error = prepare(&r, &p).unwrap_err();
        assert!(!error.contains("blocked"));
    }
    let unresolved = request(
        r#"{"value":"blocked"}"#,
        json!({"$ref":"#/components/schemas/Missing"}),
    );
    assert!(prepare(&unresolved, &p).is_err());
    let mut ambiguous = request(r#"{"note":"blocked"}"#, json!({}));
    ambiguous.schema = r#"{"properties":{"note":{"writeOnly":true}},"properties":{}}"#.into();
    assert!(prepare(&ambiguous, &p).is_err());
    let variable = request(r#"{"id":{{userId}}}"#, json!({}));
    assert_eq!(prepare(&variable, &p).unwrap_err(), PRIVATE);
}

#[test]
fn generated_nested_model_is_deterministic_and_valid_without_reading_annotations() {
    let mut p = Project::default();
    p.models.insert(
        "Line/条目".into(),
        json!({
            "type":"object","required":["id","active","currency","title"],
            "properties":{
                "id":{"type":"integer","minimum":3},
                "active":{"type":"boolean"},
                "title":{"type":"string","minLength":4,"default":"blocked","example":"blocked"},
                "currency":{"enum":["CNY","USD"]},
                "memo":{"writeOnly":true,"type":"string"},
                "token":{"type":"string"}
            }
        }),
    );
    let r = request(
        "",
        json!({"type":"array","minItems":2,"items":{"$ref":"#/components/schemas/Line~1条目"}}),
    );
    let result = prepare(&r, &p).unwrap();
    assert!(result.generated);
    assert_eq!(result.status, 200);
    assert_eq!(result.body, prepare(&r, &p).unwrap().body);
    assert!(!result.body.contains("blocked"));
    let a: Value = serde_json::from_str(&result.body).unwrap();
    assert_eq!(a.as_array().unwrap().len(), 2);
    assert_eq!(
        a[0],
        json!({"id":3,"active":true,"title":"示例xx","currency":"CNY"})
    );
    contract::validate(&r.schema, &result.body, &p.models).unwrap();
}

#[test]
fn generated_scalars_obey_declared_bounds() {
    let p = Project::default();
    for (schema, expected) in [
        (
            json!({"type":"integer","minimum":3,"multipleOf":2}),
            json!(4),
        ),
        (
            json!({"type":"number","exclusiveMaximum":0,"multipleOf":0.5}),
            json!(-0.5),
        ),
        (
            json!({"type":"string","format":"date"}),
            json!("2026-01-01"),
        ),
        (json!({"type":"array","maxItems":0}), json!([])),
        (json!({"type":["null"]}), Value::Null),
    ] {
        let sample = prepare(&request("", schema), &p).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&sample.body).unwrap(),
            expected
        );
    }
}

#[test]
fn unusable_models_fail_closed_without_emitting_arbitrary_data() {
    let mut p = Project::default();
    p.models.insert(
        "Circular".into(),
        json!({"$ref":"#/components/schemas/Circular"}),
    );
    for schema in [
        json!({"$ref":"#/components/schemas/Circular"}),
        json!({"$ref":"https://example.test/public.json"}),
        json!({"type":"array","minItems":1_000_000}),
        json!({"type":"string","minLength":1_000_000}),
        json!({"type":"object","properties":{"pin":{"writeOnly":true}},"required":["pin"]}),
        json!({"type":"object","properties":{"password":{"const":"blocked"}},"required":["password"]}),
        json!({"type":"string","enum":["Bearer blocked"]}),
        json!({"type":"string","pattern":"^Z$"}),
        json!({"type":"number","minimum":20,"maximum":10}),
        json!({}),
        json!(false),
    ] {
        let err = prepare(&request("", schema), &p).unwrap_err();
        assert!(!err.contains("blocked"));
    }
}

#[test]
fn response_limits_apply_before_and_after_pretty_printing() {
    let p = Project::default();
    let compact = format!("[{}]", vec!["0"; 65_000].join(","));
    assert!(compact.len() < MAX_BYTES);
    assert_eq!(
        prepare(&request(&compact, json!(true)), &p).unwrap_err(),
        LARGE
    );
    let mut r = request("{}", json!(true));
    r.example = " ".repeat(MAX_BYTES + 1);
    assert_eq!(prepare(&r, &p).unwrap_err(), LARGE);
    r.example.clear();
    r.schema.clear();
    assert!(prepare(&r, &p).unwrap_err().contains("设计"));
}

#[test]
fn compact_schemas_cannot_expand_indefinitely() {
    let p = Project::default();
    for (layers, count) in [(3, 16), (20, 1)] {
        let mut nested = json!({"type":"integer"});
        for _ in 0..layers {
            nested = json!({"type":"array","minItems":count,"items":nested});
        }
        assert_eq!(prepare(&request("", nested), &p).unwrap_err(), GENERATION);
    }
}
