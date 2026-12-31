//! Deterministic, script-free response assertions. JSON is parsed once per response.
use crate::{Check, Response, Rule, Vars, http, store};
use serde_json::Value;
use std::borrow::Cow;

const MASK: &str = "••••••";
const MISSING: &str = "路径不存在";
const INVALID: &str = "不支持该路径，请使用 $.key[0] 或 $[\"key\"]";
const MAX_BODY: usize = 8 * 1024 * 1024;

fn lookup<'a>(mut node: &'a Value, path: &str) -> Result<&'a Value, &'static str> {
    let path = path.trim();
    let mut rest = path.strip_prefix('$').ok_or(INVALID)?;
    while !rest.is_empty() {
        if let Some(key) = rest.strip_prefix('.') {
            let end = key.find(['.', '[']).unwrap_or(key.len());
            let field = &key[..end];
            if field.is_empty() || field.contains(['*', ']', '?']) {
                return Err(INVALID);
            }
            node = node.get(field).ok_or(MISSING)?;
            rest = &key[end..];
        } else if let Some(tail) = rest.strip_prefix('[') {
            if tail.starts_with('"') {
                let mut quoted = serde_json::Deserializer::from_str(tail).into_iter::<String>();
                let key = quoted.next().ok_or(INVALID)?.map_err(|_| INVALID)?;
                rest = tail[quoted.byte_offset()..]
                    .strip_prefix(']')
                    .ok_or(INVALID)?;
                node = node.get(&key).ok_or(MISSING)?;
            } else {
                let (index, tail) = tail.split_once(']').ok_or(INVALID)?;
                if !index.as_bytes().iter().all(u8::is_ascii_digit) {
                    return Err(INVALID);
                }
                let index = index.parse::<usize>().map_err(|_| INVALID)?;
                node = node.get(index).ok_or(MISSING)?;
                rest = tail;
            }
        } else {
            return Err(INVALID);
        }
    }
    Ok(node)
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn brief(text: &str) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(200).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

// Preserve integer precision for database IDs larger than 2^53.
fn compare_numbers(left: &str, right: &str, greater: bool) -> Result<bool, &'static str> {
    let cmp = if let (Ok(a), Ok(b)) = (left.parse::<i128>(), right.parse::<i128>()) {
        a.cmp(&b)
    } else {
        let parse = |s: &str| {
            s.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or("需要数值")
        };
        parse(left)?.partial_cmp(&parse(right)?).ok_or("需要数值")?
    };
    Ok(if greater { cmp.is_gt() } else { cmp.is_lt() })
}

/// Variable produced by a capture rule, without exposing its current value.
pub fn capture_name(rule: &Rule) -> &str {
    if rule.capture.is_empty() && rule.op == "capture" {
        rule.expected.trim()
    } else {
        rule.capture.trim()
    }
}

fn check_one(
    resp: &Response,
    json: Option<&Value>,
    rule: &Rule,
    vars: &Vars,
    captures: &mut Vars,
    out: &mut Check,
    secrets: &[&str],
) -> Result<bool, &'static str> {
    if !resp.error.is_empty() {
        return Err("未收到完整响应");
    }
    let mut field = None;
    let value: Cow<'_, str> = match rule.source.as_str() {
        "status" => resp.status.to_string().into(),
        "time" => resp.elapsed_ms.to_string().into(),
        "header" => resp
            .headers
            .iter()
            .find(|h| h.key.eq_ignore_ascii_case(rule.path.trim()))
            .map(|h| h.value.as_str())
            .ok_or("响应头不存在")?
            .into(),
        "body" | "json" if resp.truncated || resp.body.len() > MAX_BODY => {
            return Err("响应已截断或过大，无法完整校验");
        }
        "body" => resp.body.as_str().into(),
        "json" => {
            let node = lookup(json.ok_or("响应不是有效的 JSON")?, &rule.path)?;
            field = Some(node);
            match node {
                Value::String(s) => s.as_str().into(),
                v => v.to_string().into(),
            }
        }
        _ => return Err("未知断言来源"),
    };
    let capture = rule.op == "capture";
    let secret = capture
        || store::sensitive(&rule.path)
        || store::sensitive(&rule.capture)
        || store::sensitive(&rule.expected)
        || rule.source == "body"
        || field.is_some_and(|v| v.is_object() || v.is_array());
    let expected = match rule.op.as_str() {
        "capture" | "exists" => String::new(),
        _ => http::resolve(&rule.expected, vars).map_err(|_| "期望值中的变量未定义或循环引用")?,
    };
    if secret
        || secrets
            .iter()
            .any(|s| !s.is_empty() && (value.contains(*s) || expected.contains(*s)))
    {
        out.actual = MASK.into();
        out.expected = MASK.into();
    } else {
        out.expected = brief(&expected);
        out.actual = if field.is_some_and(Value::is_string) {
            Value::String(brief(&value)).to_string()
        } else {
            brief(&value)
        };
    }
    let passed = match rule.op.as_str() {
        "capture" | "exists" => true,
        "eq" | "ne" => {
            let equal = if let Some(v) = field {
                // Literal numbers, null and booleans retain their JSON types.
                // A quoted JSON string makes "123" distinct from 123.
                match serde_json::from_str::<Value>(&expected) {
                    Ok(wanted) => v == &wanted,
                    Err(_) => v.as_str() == Some(expected.as_str()),
                }
            } else {
                value == expected
            };
            equal == (rule.op == "eq")
        }
        "contains" => value.contains(&expected),
        "gt" | "lt" => {
            if field.is_some_and(|v| !v.is_number()) {
                return Err("JSON 值不是数字");
            }
            compare_numbers(&value, expected.trim(), rule.op == "gt")?
        }
        "type" => {
            out.actual = kind(field.ok_or("仅 JSON 支持类型断言")?).into();
            out.actual == expected
        }
        _ => return Err("未知断言操作"),
    };
    if passed && (capture || !rule.capture.is_empty()) {
        let name = capture_name(rule);
        if name.is_empty() || name.len() > 256 || name.contains(['{', '}', '\n', '\r']) {
            return Err("请填写有效的提取变量名");
        }
        if value.len() > 1024 * 1024 {
            return Err("提取的变量超过 1 MiB");
        }
        if captures.contains_key(name) {
            return Err("同一步骤存在重复的提取变量名");
        }
        captures.insert(name.into(), value.into_owned());
    }
    Ok(passed)
}

/// Evaluate manual and scenario rules identically. Extraction is atomic per
/// response. Captures are returned separately and must never enter a report.
pub fn evaluate(resp: &Response, rules: &[Rule], vars: &Vars) -> (Vec<Check>, Vars) {
    evaluate_private(resp, rules, vars, &[])
}

pub(super) fn evaluate_private(
    resp: &Response,
    rules: &[Rule],
    vars: &Vars,
    private: &[&str],
) -> (Vec<Check>, Vars) {
    let mut secrets = private.to_vec();
    secrets.extend(
        vars.iter()
            .filter(|(k, _)| store::sensitive(k))
            .map(|(_, v)| v.as_str()),
    );
    let json = if rules.iter().any(|r| r.source == "json")
        && !resp.truncated
        && resp.body.len() <= MAX_BODY
    {
        serde_json::from_str::<Value>(&resp.body).ok()
    } else {
        None
    };
    let mut captures = Vars::new();
    let mut checks = Vec::with_capacity(rules.len());
    for rule in rules {
        let source = match rule.source.as_str() {
            "status" => "状态码",
            "time" => "耗时 (ms)",
            "body" => "响应正文",
            "header" => "响应头",
            "json" => "JSON",
            _ => "未知来源",
        };
        let op = match rule.op.as_str() {
            "eq" => "等于",
            "ne" => "不等于",
            "contains" => "包含",
            "exists" => "存在",
            "gt" => "大于",
            "lt" => "小于",
            "type" => "类型",
            "capture" => "提取",
            _ => "未知操作",
        };
        let mut check = Check {
            label: if rule.path.is_empty() {
                format!("{source} · {op}")
            } else {
                format!("{source} {} · {op}", brief(&rule.path))
            },
            ..Default::default()
        };
        let target = capture_name(rule);
        if !target.is_empty() {
            check.label.push_str(" → ");
            check.label.push_str(&brief(target));
        }
        match check_one(
            resp,
            json.as_ref(),
            rule,
            vars,
            &mut captures,
            &mut check,
            &secrets,
        ) {
            Ok(passed) => check.passed = passed,
            Err(reason) => check.actual = reason.to_string(),
        }
        checks.push(check);
    }
    if checks.iter().any(|c| !c.passed) {
        captures.clear();
    }
    (checks, captures)
}
