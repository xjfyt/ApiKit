//! Infer a field tree locally. Examples describe possible shapes, not which
//! fields are mandatory. Never copy example values into a shared definition.
use super::tree::{MAX_DEPTH, MAX_FIELDS, parse_json};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub(super) fn from_example(raw: &str) -> Result<Value, String> {
    if raw.trim().is_empty() {
        return Err("请先填写 JSON 示例".into());
    }
    let value = parse_json(raw, true)?;
    check(&value, 0)?;
    let mut remaining = MAX_FIELDS;
    infer(&[&value], 0, &mut remaining)
}

fn check(value: &Value, depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("JSON 示例嵌套超过 16 层，请简化结构".into());
    }
    match value {
        Value::Object(fields) => {
            for (key, child) in fields {
                if key.trim().is_empty() || key.chars().any(char::is_control) {
                    return Err("JSON 示例中的字段名不能为空或包含控制字符".into());
                }
                if key.len() > 256 {
                    return Err("JSON 示例中的字段名不能超过 256 字节".into());
                }
                check(child, depth + 1)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                check(item, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

// Group observations by their path before inferring a type. Empty arrays
// contribute no item observations and repeated rows cost only one schema node.
fn infer(samples: &[&Value], depth: usize, remaining: &mut usize) -> Result<Value, String> {
    if *remaining == 0 {
        return Err("生成的结构超过 512 个节点，请精简 JSON 示例".into());
    }
    *remaining -= 1;
    let Some((first, rest)) = samples.split_first() else {
        return Ok(json!({}));
    };
    let mut ty = kind(first);
    for sample in rest {
        match (ty, kind(sample)) {
            (left, right) if left == right => {}
            ("number", "integer") | ("integer", "number") => ty = "number",
            _ => return Ok(json!({})),
        }
    }
    let mut schema = json!({"type":ty});
    match ty {
        "object" => {
            let mut columns: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
            for sample in samples {
                for (key, value) in sample.as_object().unwrap() {
                    columns.entry(key).or_default().push(value);
                    if columns.len() > *remaining {
                        return Err("生成的结构超过 512 个节点，请精简 JSON 示例".into());
                    }
                }
            }
            let mut properties = Map::new();
            for (key, observations) in columns {
                properties.insert(key.to_owned(), infer(&observations, depth + 1, remaining)?);
            }
            schema["properties"] = Value::Object(properties);
        }
        "array" => {
            if depth >= MAX_DEPTH {
                return Err("生成的数组结构将超过 16 层，请简化 JSON 示例".into());
            }
            let items = samples
                .iter()
                .flat_map(|v| v.as_array().unwrap())
                .collect::<Vec<_>>();
            schema["items"] = infer(&items, depth + 1, remaining)?;
        }
        _ => {}
    }
    Ok(schema)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_arrays_merge_all_observations_without_samples_or_required_flags() {
        let sample = r#"[
            {"items": [], "flag":true, "meta":{}},
            {"items":[{"id":1,"code":"never-copy"}],"flag":null},
            {"items":[{"id":1.2,"extra":null}]}
        ]"#;
        let schema = from_example(sample).unwrap();
        assert_eq!(
            schema,
            json!({
                "type":"array","items":{"type":"object","properties":{
                    "items":{"type":"array","items":{"type":"object","properties":{
                        "id":{"type":"number"},"code":{"type":"string"},"extra":{"type":"null"}
                    }}},
                    "flag":{}, "meta":{"type":"object","properties":{}}
                }}
            })
        );
    }

    #[test]
    fn sparse_mixed_and_scalar_samples_do_not_gain_extra_constraints() {
        for raw in ["[]", r#"[{}, 0, null]"#, r#"["a", false, "b"]"#] {
            assert_eq!(
                from_example(raw).unwrap(),
                json!({"type":"array","items":{}})
            );
        }
        assert_eq!(from_example("false").unwrap(), json!({"type":"boolean"}));
        assert_eq!(from_example("-2").unwrap(), json!({"type":"integer"}));
        let items = vec!["1"; 2048].join(",");
        assert_eq!(
            from_example(&format!("[{items}]")).unwrap()["items"]["type"],
            "integer"
        );
    }

    #[test]
    fn rejects_incomplete_ambiguous_and_oversized_examples() {
        for raw in [
            " ",
            "{",
            r#"{"a":1,"\u0061":2}"#,
            r#"{"  ":2}"#,
            r#"{"\n":1}"#,
        ] {
            assert!(from_example(raw).is_err());
        }
        assert!(from_example(&json!({"字".repeat(86):1}).to_string()).is_err());
        assert!(from_example(&json!("a".repeat(256 * 1024)).to_string()).is_err());
        let nested = |n| format!("{}0{}", "[".repeat(n), "]".repeat(n));
        assert!(from_example(&nested(16)).is_ok());
        assert!(from_example(&nested(17)).is_err());
        let fields =
            |n| Value::Object((0..n).map(|i| (i.to_string(), json!(0))).collect()).to_string();
        assert!(from_example(&fields(511)).is_ok());
        assert!(from_example(&fields(512)).is_err());
    }
}
