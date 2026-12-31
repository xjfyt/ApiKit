//! Build a standalone JSON response. The listener never receives the project,
//! the original URL, request bodies, auth settings or environment values.
mod generate;
#[cfg(test)]
mod tests;

use apikit_core::{Project, Request, cloud, contract, store};
use serde_json::Value;
use std::io::{self, Write};

const MAX_BYTES: usize = 256 * 1024;
const PRIVATE: &str = "示例可能包含私密值或变量，请在「设计」中填写已脱敏的 JSON";
const LARGE: &str = "结构或格式化后的示例超过 256 KiB，请精简后再启动";
const INVALID_PATH: &str = "请使用 HTTP 路径，路径参数应独占一段";
const GENERATION: &str = "无法从该结构生成可用数据，请在「设计」中填写 JSON 响应示例";

#[derive(Debug, Clone)]
pub(super) struct Sample {
    pub path: String,
    pub body: String,
    pub generated: bool,
    pub status: u16,
}

/// Extract the path without expanding a draft or normalizing path parameters.
/// `url::Url` would encode braces and resolve dot segments before validation.
pub(super) fn path(url: &str) -> Result<String, String> {
    if url.len() > 65_536 {
        return Err(INVALID_PATH.into());
    }
    let base = url.trim().split(['?', '#']).next().unwrap_or_default();
    if base.is_empty() || base.contains(store::PRIVATE) {
        return Err(INVALID_PATH.into());
    }
    let raw = if let Some(rest) = base.strip_prefix("{{") {
        let (key, tail) = rest.split_once("}}").ok_or(INVALID_PATH)?;
        if key.trim().is_empty()
            || key.contains(['{', '}', '/'])
            || !(tail.starts_with('/') || tail.is_empty())
        {
            return Err(INVALID_PATH.into());
        }
        tail
    } else if let Some((scheme, rest)) = base.split_once("://") {
        if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
            return Err(INVALID_PATH.into());
        }
        let (host, tail) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if host.is_empty() || host.contains(['@', '\\']) || host.contains(char::is_whitespace) {
            return Err(INVALID_PATH.into());
        }
        tail
    } else {
        if !base.starts_with('/')
            && base
                .split('/')
                .next()
                .is_some_and(|head| head.contains(':') && !head.starts_with(':'))
        {
            return Err(INVALID_PATH.into());
        }
        base
    };
    if raw.len() > 2048 {
        return Err(INVALID_PATH.into());
    }
    let result = format!("/{}", raw.strip_prefix('/').unwrap_or(raw));
    super::server::validate_path(&result)?;
    if cloud::private_text(&result) {
        return Err("地址可能包含私密信息，请将敏感路径段改为变量".into());
    }
    Ok(result)
}

pub(super) fn prepare(req: &Request, p: &Project) -> Result<Sample, String> {
    if req.quick {
        return Err("请先将快捷请求转为正式接口".into());
    }
    let path = path(&req.url)?;
    if req.schema.len() > MAX_BYTES || req.example.len() > MAX_BYTES {
        return Err(LARGE.into());
    }
    let generated = req.example.trim().is_empty();
    let data = if generated {
        if req.schema.trim().is_empty() {
            return Err("请在「设计」中填写 JSON 响应示例或关联响应模型".into());
        }
        generate::response(&req.schema, p)?
    } else {
        if req.example.contains("{{") || req.example.contains("__APIKIT_PRIVATE__") {
            return Err(PRIVATE.into());
        }
        // An explicit example may be a negative test case. Check JSON and
        // duplicate keys, but do not require matching a success contract.
        // Ambiguous schema keys could otherwise hide privacy annotations.
        if !req.schema.trim().is_empty() {
            contract::validate("true", &req.schema, &p.models)
                .map_err(|_| "请修正「设计」中的 JSON 响应结构或移除重复字段")?;
        }
        contract::validate("true", &req.example, &p.models)
            .map_err(|_| "请在「设计」中填写有效且没有重复字段的 JSON 响应示例")?;
        serde_json::from_str(&req.example).map_err(|_| "请使用有效的 JSON 响应示例")?
    };
    let mut bytes = Limited(Vec::new());
    serde_json::to_writer_pretty(&mut bytes, &data).map_err(|_| LARGE)?;
    let body = String::from_utf8(bytes.0).map_err(|_| LARGE)?;
    if generated {
        contract::validate(&req.schema, &body, &p.models).map_err(|_| GENERATION)?;
    }
    // Only clone the bounded response-side fields. A request may have a
    // multi-megabyte upload or other unrelated private fields.
    let draft = Request {
        example: body,
        schema: req.schema.clone(),
        ..Default::default()
    };
    if store::redact_with_models(&draft, &p.models).example != draft.example || private_data(&data)
    {
        return Err(PRIVATE.into());
    }
    let status = req
        .rules
        .iter()
        .filter(|r| r.source == "status" && r.op == "eq")
        .filter_map(|r| r.expected.trim().parse().ok())
        .find(|n| (200..600).contains(n))
        .unwrap_or(200);
    Ok(Sample {
        path,
        body: draft.example,
        generated,
        status,
    })
}

fn private_data(data: &Value) -> bool {
    match data {
        Value::String(value) => private_text(value),
        Value::Object(fields) => fields.iter().any(|(key, v)| {
            key.eq_ignore_ascii_case("key")
                || store::sensitive(key)
                || private_text(key)
                || private_data(v)
        }),
        Value::Array(items) => items.iter().any(private_data),
        _ => false,
    }
}

fn private_text(text: &str) -> bool {
    // Inspect decoded strings too, including escaped credentials in notes.
    text.contains("{{")
        || text.contains("__APIKIT_PRIVATE__")
        || text.split_whitespace().next().is_some_and(|part| {
            part.eq_ignore_ascii_case("basic") || part.eq_ignore_ascii_case("bearer")
        })
        || cloud::private_text(text)
}

// Pretty printing an otherwise small, deeply nested array can multiply its
// size. Abort the write at the cap instead of allocating an unbounded String.
struct Limited(Vec<u8>);

impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
