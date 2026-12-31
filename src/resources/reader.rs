//! Build inert, local documentation from saved definitions only. Never expand
//! environment variables or include the last exchange or request payload.
use apikit_core::{Project, Request, contract, http, store};
use serde_json::Value;
use std::{collections::HashSet, fmt::Write};

const LIMIT: usize = 64 * 1024;
const MAX_MODELS: usize = 8;

fn note(text: &str) -> String {
    if text.contains(store::PRIVATE)
        || text.split_once(' ').is_some_and(|(prefix, _)| {
            prefix.eq_ignore_ascii_case("Bearer") || prefix.eq_ignore_ascii_case("Basic")
        })
    {
        return "••••••".into();
    }
    if !text.contains([':', '=', '<']) {
        return text.to_owned();
    }
    store::redact(&Request {
        description: text.to_owned(),
        ..Default::default()
    })
    .description
    .replace(store::PRIVATE, "••••••")
}

// Annotations and external schema URLs are not typed examples. The JSON
// block can be copied independently from the table, so clean both together.
fn clean_notes(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                match child {
                    Value::String(s) if key == "$ref" && !s.starts_with('#') => {
                        *s = "已隐藏外部引用".into();
                    }
                    Value::String(s) if matches!(key.as_str(), "description" | "title") => {
                        *s = note(s);
                    }
                    _ => clean_notes(child),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(clean_notes),
        _ => {}
    }
}

fn cell(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars().take(256) {
        if "\\`|*_[]<>~".contains(ch) {
            out.push('\\');
        }
        out.push(if ch.is_control() { ' ' } else { ch });
    }
    out
}

fn kind(field: &Value) -> String {
    if let Some(reference) = field["$ref"].as_str() {
        return cell(
            contract::reference_name(reference)
                .as_deref()
                .unwrap_or("引用"),
        );
    }
    if let Some(types) = field["type"].as_array() {
        return types
            .iter()
            .filter_map(Value::as_str)
            .map(cell)
            .collect::<Vec<_>>()
            .join(" / ");
    }
    let ty = field["type"]
        .as_str()
        .unwrap_or(if field["properties"].is_object() {
            "object"
        } else {
            "—"
        });
    if ty == "array" && field["items"].is_object() {
        format!("{}[]", kind(&field["items"]))
    } else {
        cell(ty)
    }
}

fn fields(out: &mut String, model: &Value) {
    let object = if model["type"] == "array" {
        &model["items"]
    } else {
        model
    };
    let Some(props) = object["properties"].as_object().filter(|m| !m.is_empty()) else {
        return;
    };
    let required: HashSet<&str> = object["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    out.push_str("| 字段 | 类型 | 必填 | 说明 |\n| --- | --- | --- | --- |\n");
    for (name, field) in props {
        if out.len() > LIMIT {
            out.push_str("\n字段较多，仅展示部分定义。\n");
            break;
        }
        if name.is_empty() {
            continue;
        }
        let flag = if required.contains(name.as_str()) {
            "是"
        } else {
            "否"
        };
        let description = field["description"].as_str().unwrap_or("—");
        let _ = writeln!(
            out,
            "| {} | {} | {flag} | {} |",
            cell(name),
            kind(field),
            cell(description)
        );
    }
    out.push('\n');
}

// Only schema positions can reference a model. A $ref in sample data,
// annotations or arbitrary JSON must not pull other models into the page.
fn references(spec: &Value, names: &mut Vec<String>) {
    if !spec.is_object() || names.len() >= MAX_MODELS {
        return;
    }
    if let Some(name) = spec["$ref"].as_str().and_then(contract::reference_name)
        && !names.contains(&name)
    {
        names.push(name);
    }
    if let Some(properties) = spec["properties"].as_object() {
        for field in properties.values() {
            references(field, names);
        }
    }
    for key in [
        "items",
        "additionalProperties",
        "contains",
        "not",
        "if",
        "then",
        "else",
    ] {
        references(&spec[key], names);
    }
    for key in ["allOf", "oneOf", "anyOf", "prefixItems"] {
        if let Some(items) = spec[key].as_array() {
            for field in items {
                references(field, names);
            }
        }
    }
}

fn json_block(out: &mut String, raw: &str, models: Option<&mut Vec<String>>) {
    let Ok(mut value) = serde_json::from_str::<Value>(raw) else {
        out.push_str("仅展示 JSON 格式的内容。\n\n");
        return;
    };
    clean_notes(&mut value);
    if let Some(names) = models {
        fields(out, &value);
        references(&value, names);
    }
    // Limit pretty-print expansion for deeply nested models. Avoid copying
    // a partial JSON fragment into the code block's copy action.
    let mut bytes = vec![0; LIMIT];
    let mut remaining = bytes.as_mut_slice();
    let rendered = serde_json::to_writer_pretty(&mut remaining, &value);
    let used = LIMIT - remaining.len();
    if rendered.is_ok() {
        let _ = writeln!(
            out,
            "```json\n{}\n```\n",
            String::from_utf8_lossy(&bytes[..used]).replace(store::PRIVATE, "••••••")
        );
    } else {
        out.push_str("内容较长，已省略 JSON 预览。\n\n");
    }
}

fn model_block(model: &Value, project: &Project, names: &mut Vec<String>) -> String {
    let mut out = String::new();
    if let Some(summary) = model["description"].as_str().filter(|s| !s.is_empty()) {
        let _ = writeln!(out, "{}\n", cell(&note(summary)));
    }
    let _ = writeln!(out, "## 数据结构 · {}\n", kind(model));
    let safe = store::redact_with_models(
        &Request {
            schema: model.to_string(),
            ..Default::default()
        },
        &project.models,
    );
    json_block(&mut out, &safe.schema, Some(names));
    out
}

pub(super) fn schema(model: &Value, project: &Project) -> String {
    model_block(model, project, &mut Vec::new())
}

pub(super) fn request(req: &Request, project: &Project) -> String {
    let path = req.url.split(['?', '#']).next().unwrap_or_default();
    let endpoint = if path.is_empty() {
        "尚未设置路径"
    } else if path.contains('@') {
        "已隐藏含身份信息的地址"
    } else {
        path
    };
    let mut out = format!(
        "```http\n{} {}\n```\n\n",
        cell(&req.method),
        endpoint.replace(['\r', '\n'], " ")
    );
    if !req.description.trim().is_empty() {
        let _ = writeln!(out, "{}\n", note(req.description.trim()));
    }
    if req.body_kind != "none" && !req.body_kind.is_empty() {
        let _ = writeln!(out, "**请求体** · {}\n", cell(&req.body_kind));
    }
    let query = http::request_query(req);
    let mut started = false;
    'parameters: for (source, rows) in [
        ("Query", &query),
        ("Header", &req.headers),
        ("表单", &req.form),
    ] {
        for r in rows {
            if out.len() > LIMIT {
                out.push_str("\n内容较长，部分参数已省略。\n\n");
                break 'parameters;
            }
            if !r.enabled || r.key.is_empty() || r.secret || store::sensitive(&r.key) {
                continue;
            }
            if !started {
                out.push_str("## 请求参数\n\n| 位置 | 名称 | 说明 |\n| --- | --- | --- |\n");
                started = true;
            }
            let _ = writeln!(
                out,
                "| {source} | {} | {} |",
                cell(&r.key),
                cell(&note(&r.description))
            );
        }
    }
    if started {
        out.push_str("\n仅展示参数定义，已隐藏请求值及私密字段。\n\n");
    }
    // Redact structured samples before formatting. Skip arbitrary raw text
    // because malformed examples cannot be safely filtered field by field.
    let safe = store::redact_with_models(
        &Request {
            request_schema: req.request_schema.clone(),
            example: req.example.clone(),
            schema: req.schema.clone(),
            ..Default::default()
        },
        &project.models,
    );
    let mut names = Vec::new();
    let response_heading = if req.validate_response {
        "响应结构 · 已启用校验"
    } else {
        "响应结构"
    };
    for (heading, raw, is_schema) in [
        ("请求结构", safe.request_schema, true),
        ("响应示例", safe.example, false),
        (response_heading, safe.schema, true),
    ] {
        if !raw.trim().is_empty() {
            let _ = writeln!(out, "## {heading}\n");
            json_block(&mut out, &raw, is_schema.then_some(&mut names));
        } else if heading == response_heading && req.validate_response {
            let _ = writeln!(out, "## {heading}\n\n请先设置响应结构。\n");
        }
    }
    // Follow local links breadth first. Each model is rendered at most once
    // even if both sides share it, or two models refer to one another.
    let mut index = 0;
    while let Some(name) = names.get(index) {
        if out.len() >= LIMIT {
            out.push_str("内容较长，部分引用模型已省略。\n");
            break;
        }
        if let Some(model) = project.models.get(name) {
            let _ = writeln!(out, "## 引用模型 · {}\n", cell(name));
            out.push_str(&model_block(model, project, &mut names));
        } else {
            let _ = writeln!(out, "未找到项目模型 · {}\n", cell(name));
        }
        index += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use apikit_core::Row;
    use serde_json::json;

    #[test]
    fn generated_docs_show_metadata_and_redact_response_examples() {
        let req = Request {
            method: "POST".into(),
            url: "https://api.example/test?lang=secret1&token=secret2#secret3".into(),
            headers: vec![
                Row::new("Authorization", "secret4"),
                Row::new("Accept", "secret5"),
            ],
            cookies: vec![Row::new("sid", "secret6")],
            body: "secret7".into(),
            auth_value: "secret8".into(),
            example: r#"{"access_token":"secret9","item":"苹果"}"#.into(),
            ..Default::default()
        };
        let md = request(&req, &Default::default());
        for text in [
            "POST https://api.example/test",
            "Query | lang",
            "Header | Accept",
            "苹果",
        ] {
            assert!(md.contains(text));
        }
        assert!(!md.contains("secret") && !md.contains("Authorization"));
        let hidden = request(
            &Request {
                url: "https://secret@api.example/test".into(),
                example: "secret".into(),
                ..Default::default()
            },
            &Default::default(),
        );
        assert!(!hidden.contains("secret"));
    }

    #[test]
    fn copied_document_omits_external_reference_urls_and_credentials_in_annotations() {
        let req = Request {
            description: "概要\nAuthorization: Bearer hidden-key".into(),
            request_schema: json!({"properties":{
                "row":{"$ref":"https://example.test/item?key=hidden-query"},
                "info":{"type":"string","description":"token=hidden-note"}
            }})
            .to_string(),
            validate_response: true,
            ..Default::default()
        };
        let md = request(&req, &Project::default());
        assert!(!md.contains("hidden-") && !md.contains("example.test"));
        assert!(md.contains("概要") && md.contains("已隐藏外部引用"));
        assert!(md.contains("请先设置响应结构"));
    }

    #[test]
    fn docs_follow_escaped_nested_models_once_and_hide_private_samples() {
        let mut project = Project::default();
        project.models.insert(
            "Alias".into(),
            json!({"$ref":"#/components/schemas/A~0~1B"}),
        );
        project.models.insert(
            "A~/B".into(),
            json!({"properties":{
                "code":{"type":"integer"},
                "note":{"type":"string","writeOnly":true,"default":"sensitive-default"},
                "parent":{"$ref":"#/components/schemas/Alias"}
            }}),
        );
        project
            .models
            .insert("Other".into(), json!({"description":"unrelated model"}));
        let req = Request {
            request_schema: json!({
                "properties":{
                    "rows":{"type":"array","items":{"$ref":"#/components/schemas/Alias"}},
                    "apiKey":{"type":"string","example":"sensitive-key"}
                },
                "example":{"rows":[{"note":"sensitive-inline"}],"$ref":"#/components/schemas/Other"}
            })
            .to_string(),
            schema: r##"{"$ref":"#/components/schemas/A~0~1B"}"##.into(),
            example: r#"{"code":42,"note":"sensitive-response"}"#.into(),
            validate_response: true,
            ..Default::default()
        };
        let md = request(&req, &project);
        assert!(md.contains("## 请求结构"));
        assert!(md.contains("rows | Alias[]"));
        assert!(md.contains("## 响应结构 · 已启用校验"));
        assert!(md.contains("code | integer"));
        assert!(md.contains("\"code\": 42"));
        assert!(md.contains("## 引用模型 · A\\~/B"));
        assert_eq!(md.matches("## 引用模型").count(), 2);
        assert!(!md.contains("sensitive") && !md.contains("unrelated model"));
        let standalone = schema(
            &json!({
                "$ref":"#/components/schemas/Alias",
                "example":{"note":"sensitive-model","code":12}
            }),
            &project,
        );
        assert!(standalone.contains("\"code\": 12"));
        assert!(!standalone.contains("sensitive-model"));
    }

    #[test]
    fn schema_previews_preserve_names_and_constraints_but_mask_password_samples() {
        let model = json!({"type":"array","items":{"type":"object","required":["password"],"properties":{
            "password":{"type":"string","default":"sensitive"},
            "x|y":{"$ref":"#/components/schemas/Item","description":"A\nB"}
        }}});
        let md = schema(&model, &Project::default());
        assert!(md.contains("password | string | 是"));
        assert!(md.contains("x\\|y | Item | 否 | A B"));
        assert!(!md.contains("sensitive"));
    }
}
