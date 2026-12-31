use super::*;
use serde_json::json;

#[test]
fn check_requires_opt_in_and_a_real_response_and_rejects_truncated_json() {
    let models = BTreeMap::new();
    let mut req = Request::new();
    req.schema = r#"{"type":"object"}"#.into();
    let mut response = Response {
        status: 200,
        body: "{}".into(),
        ..Default::default()
    };
    assert!(check(&req, &response, &models).is_none());
    req.validate_response = true;
    let result = check(&req, &response, &models).unwrap();
    assert_eq!(result.label, "响应结构");
    assert!(result.passed);
    response.truncated = true;
    assert!(!check(&req, &response, &models).unwrap().passed);
    response.truncated = false;
    response.error = "interrupted".into();
    assert!(check(&req, &response, &models).is_none());
    response.error.clear();
    response.status = 0;
    assert!(check(&req, &response, &models).is_none());
}

#[test]
fn nested_required_and_type_failures_identify_the_exact_item() {
    let models = BTreeMap::new();
    let schema = json!({
        "type": "object", "required": ["items"],
        "properties": {"items": {"type":"array", "items": {
            "type":"object", "required":["id"], "properties":{"id":{"type":"integer"}}
        }}}
    })
    .to_string();
    validate(&schema, r#"{"items":[{"id":2}]}"#, &models).unwrap();
    for item in [
        json!({}),
        json!({"id":null}),
        json!({"id":"2"}),
        json!({"id":2.7}),
    ] {
        let body = json!({"items":[{"id":1},item]}).to_string();
        let message = validate(&schema, &body, &models).unwrap_err();
        assert!(message.contains("$.items[1].id"), "{message}");
    }
}

#[test]
fn project_reference_escapes_nested_names_and_follows_live_model_changes() {
    let schema = r##"{"$ref":"#/components/schemas/List"}"##;
    let mut models = BTreeMap::from([
        (
            "List".into(),
            json!({"type":"array","items":{"$ref":"#/components/schemas/a~1b~0c"}}),
        ),
        ("a/b~c".into(), json!({"type":"integer"})),
    ]);
    validate(schema, "[1,2]", &models).unwrap();
    models.insert("a/b~c".into(), json!({"type":"string"}));
    assert!(validate(schema, "[1,2]", &models).is_err());
    models.remove("a/b~c");
    assert!(validate(schema, "[]", &models).is_err());
    models.insert(
        "a/b~c".into(),
        json!({"$ref":"#/components/schemas/a~1b~0c"}),
    );
    assert!(validate(schema, "[1]", &models).is_err());
}

#[test]
fn nullable_union_enum_and_ranges_are_independent_of_json_spelling() {
    let models = BTreeMap::new();
    for (rule, valid, invalid) in [
        (json!({"type":["integer","null"]}), "null", "false"),
        (json!({"type":"number","nullable":true}), "null", r#""2""#),
        (json!({"type":"integer"}), "2.0", "2.1"),
        (json!({"enum":[null,3,"yes"]}), "3", r#""3""#),
        (json!({"minimum":-2}), "-2", "-2.1"),
        (json!({"maximum":4.5}), "4.5", "4.51"),
        (json!({"minLength":2}), r#""🍃叶""#, r#""🍃""#),
        (json!({"maxLength":1}), r#""🍃""#, r#""绿叶""#),
        (json!({"minItems":1}), "[null]", "[]"),
        (json!({"maxItems":1}), "[null]", "[1,2]"),
        (json!({"minProperties":1}), r#"{"id":0}"#, "{}"),
        (json!({"maxProperties":0}), "{}", r#"{"id":0}"#),
        (
            json!({"additionalProperties":false}),
            "{}",
            r#"{"value":1}"#,
        ),
        (
            json!({"additionalProperties":{"type":"boolean"}}),
            r#"{"a":false}"#,
            r#"{"a":0}"#,
        ),
    ] {
        let schema = rule.to_string();
        validate(&schema, valid, &models).unwrap_or_else(|e| panic!("{schema} {valid}: {e}"));
        assert!(
            validate(&schema, invalid, &models).is_err(),
            "{schema} {invalid}"
        );
    }
    // A lossy conversion to f64 would compare these two different integers as equal.
    let limit = r#"{"maximum":9007199254740992}"#;
    assert!(validate(limit, "9007199254740993", &models).is_err());
}

#[test]
fn invalid_schema_keywords_are_not_silently_ignored_even_on_absent_fields() {
    for schema in [
        "",
        "{",
        "null",
        "[]",
        r#"{"type":"unknown"}"#,
        r#"{"required":"id"}"#,
        r#"{"properties":{"optional":{"type":1}}}"#,
        r#"{"oneOf":[{"type":"object"}]}"#,
        r#"{"items":{"minLength":-1}}"#,
        r#"{"enum":[]}"#,
        r#"{"$ref":"https://example.invalid/schema"}"#,
    ] {
        assert!(
            validate(schema, "{}", &BTreeMap::new()).is_err(),
            "{schema}"
        );
    }
}

#[test]
fn exported_checks_omit_response_values_dynamic_keys_and_expected_literals() {
    let mut req = Request::new();
    req.validate_response = true;
    for (schema, body) in [
        (
            r#"{"properties":{"token":{"enum":["private-expected"]}}}"#,
            r#"{"token":"private-actual"}"#,
        ),
        (
            r#"{"additionalProperties":false}"#,
            r#"{"private-key":"private-value"}"#,
        ),
        (r#"{"type":"object"}"#, "<html>private-value</html>"),
    ] {
        req.schema = schema.into();
        let response = Response {
            status: 200,
            body: body.into(),
            ..Default::default()
        };
        let result = check(&req, &response, &BTreeMap::new()).unwrap();
        assert!(!result.passed);
        assert!(!serde_json::to_string(&result).unwrap().contains("private-"));
    }
}

#[test]
fn oversized_valid_inputs_are_rejected_before_json_parsing() {
    let models = BTreeMap::new();
    let schema = format!("{}{{}}", " ".repeat(MAX_SCHEMA));
    assert!(validate(&schema, "{}", &models).is_err());
    let body = format!("{}{{}}", " ".repeat(MAX_BODY));
    assert!(validate("{}", &body, &models).is_err());
}

#[test]
fn checks_boolean_schemas_conjunctions_and_numeric_limits() {
    let models = BTreeMap::new();
    for (schema, pass, fail) in [
        (
            json!({"allOf":[true,{"minimum":0},{"exclusiveMaximum":10},{"multipleOf":0.1}]}),
            "0.3",
            "0.31",
        ),
        (json!({"minimum":1,"exclusiveMinimum":true}), "1.1", "1"),
        (json!({"exclusiveMaximum":1}), "-3", "1.0"),
        (
            json!({"const":{"x":[1,2,3]}}),
            r#"{"x":[1,2.0,3]}"#,
            r#"{"x":[1,2]}"#,
        ),
        (json!({"pattern":"^[A-Z]{2}-$"}), r#""AB-""#, r#""ab-""#),
        (json!({"properties":{"x":false}}), "{}", r#"{"x":1}"#),
        (
            json!({"type":"object","nullable":true,"enum":[{}]}),
            "{}",
            "null",
        ),
    ] {
        validate(&schema.to_string(), pass, &models).unwrap();
        assert!(
            validate(&schema.to_string(), fail, &models).is_err(),
            "{schema}"
        );
    }
}

#[test]
fn unsupported_or_ambiguous_definitions_never_report_success() {
    let models = BTreeMap::new();
    for schema in [
        r#"{"misspelled":true}"#,
        r#"{"properties":{"missing":{"pattern":"["}}}"#,
        r#"{"exclusiveMinimum":true}"#,
        r#"{"allOf":[]}"#,
        r#"{"multipleOf":0}"#,
        r#"{"type":"integer","ty\u0070e":"object"}"#,
        r#"{"type":["object","object"]}"#,
        r#"{"minimum":0.123456789123456789}"#,
    ] {
        assert!(validate(schema, "{}", &models).is_err(), "{schema}");
    }
    for body in [
        r#"{"x":1,"x":2}"#,
        r#"{"id":9007199254740993.0}"#,
        "1e-400",
        "}",
    ] {
        assert!(validate("true", body, &models).is_err());
    }
    validate("true", r#"{"name":"a:{[1]}\":","x":false}"#, &models).unwrap();
}

#[test]
fn reference_names_are_single_segments_and_expansion_has_a_bound() {
    let prefix = "#/components/schemas/";
    assert_eq!(
        reference_name(&format!("{prefix}~01")).as_deref(),
        Some("~1")
    );
    for name in ["", "a/b", "~", "x~2"] {
        assert!(reference_name(&format!("{prefix}{name}")).is_none());
    }
    let mut models = BTreeMap::from([("0".to_owned(), json!(true))]);
    for i in 1..=14 {
        let reference = json!({"$ref":format!("{prefix}{}", i-1)});
        models.insert(i.to_string(), json!({"allOf":[reference,reference]}));
    }
    let schema = json!({"$ref":format!("{prefix}14")}).to_string();
    assert!(validate(&schema, "{}", &models).is_err());
}
