//! Build inert, local documentation from saved definitions only. Never expand
//! environment variables or include the last exchange or request payload.
use apikit_core::{Request, http, store};
use serde_json::Value;
use std::{collections::HashSet, fmt::Write};

const LIMIT: usize = 64 * 1024;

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
            reference
                .strip_prefix("#/components/schemas/")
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

fn json_block(out: &mut String, raw: &str, is_schema: bool) {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        out.push_str("仅展示 JSON 格式的内容。\n\n");
        return;
    };
    if is_schema {
        fields(out, &value);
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

pub(super) fn schema(model: &Value) -> String {
    let mut out = String::new();
    if let Some(summary) = model["description"].as_str().filter(|s| !s.is_empty()) {
        let _ = writeln!(out, "{}\n", cell(summary));
    }
    let _ = writeln!(out, "## 数据结构 · {}\n", kind(model));
    let safe = store::redact(&Request {
        schema: model.to_string(),
        ..Default::default()
    });
    json_block(&mut out, &safe.schema, true);
    out
}

pub(super) fn request(req: &Request, project: &apikit_core::Project) -> String {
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
        let _ = writeln!(out, "{}\n", req.description.trim());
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
                cell(&r.description)
            );
        }
    }
    if started {
        out.push_str("\n仅展示参数定义，已隐藏请求值及私密字段。\n\n");
    }
    // Redact structured samples before formatting. Skip arbitrary raw text
    // because malformed examples cannot be safely filtered field by field.
    let safe = store::redact(&Request {
        example: req.example.clone(),
        schema: req.schema.clone(),
        ..Default::default()
    });
    for (heading, raw, is_schema) in [
        ("响应示例", safe.example, false),
        ("响应结构", safe.schema, true),
    ] {
        if !raw.trim().is_empty() {
            let _ = writeln!(out, "## {heading}\n");
            json_block(&mut out, &raw, is_schema);
        }
    }
    // Resolve only a direct, project-local model. Never follow URLs or walk
    // arbitrary nested references, including self-referential structures.
    if let Ok(value) = serde_json::from_str::<Value>(&req.schema)
        && let Some(reference) = value["$ref"].as_str()
        && let Some(key) = reference.strip_prefix("#/components/schemas/")
        && !key.contains('/')
    {
        let name = key.replace("~1", "/").replace("~0", "~");
        if let Some(model) = project.models.get(&name) {
            let _ = writeln!(out, "## 引用模型 · {}\n", cell(&name));
            out.push_str(&schema(model));
        }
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
    fn schema_previews_preserve_names_and_constraints_but_mask_password_samples() {
        let model = json!({"type":"array","items":{"type":"object","required":["password"],"properties":{
            "password":{"type":"string","default":"sensitive"},
            "x|y":{"$ref":"#/components/schemas/Item","description":"A\nB"}
        }}});
        let md = schema(&model);
        assert!(md.contains("password | string | 是"));
        assert!(md.contains("x\\|y | Item | 否 | A B"));
        assert!(!md.contains("sensitive"));
    }
}
