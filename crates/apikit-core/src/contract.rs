//! Bounded, network-free checks of response contracts and design examples.
//! Only paths taken from the schema and array indexes may enter a report.
mod number;
mod parse;
mod prepare;
#[cfg(test)]
mod tests;

use crate::{Check, Request, Response};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_SCHEMA: usize = 256 * 1024;

/// Produce one additional assertion for completed responses when enabled.
pub fn check(
    req: &Request,
    response: &Response,
    models: &BTreeMap<String, Value>,
) -> Option<Check> {
    if !req.validate_response || response.status == 0 || !response.error.is_empty() {
        return None;
    }
    let result = if response.truncated {
        Err("响应已截断，无法完整校验".into())
    } else {
        validate(&req.schema, &response.body, models)
    };
    Some(Check {
        label: "响应结构".into(),
        passed: result.is_ok(),
        expected: "符合 JSON Schema".into(),
        actual: result.err().unwrap_or_else(|| "结构匹配".into()),
    })
}

/// Validate one complete JSON document. No response values enter diagnostics.
pub fn validate(schema: &str, body: &str, models: &BTreeMap<String, Value>) -> Result<(), String> {
    if schema.len() > MAX_SCHEMA {
        return Err("结构超过 256 KiB，无法校验".into());
    }
    if body.len() > MAX_BODY {
        return Err("正文超过 8 MiB，无法校验".into());
    }
    if schema.trim().is_empty() {
        return Err("请先定义 JSON 结构或关联数据模型".into());
    }
    let definition = parse::json(schema, "结构")?;
    let mut validator = Validator {
        models,
        nodes: 4096,
        references: HashMap::new(),
        active: HashSet::new(),
        patterns: HashMap::new(),
        budget: Budget(32 * 1024 * 1024),
    };
    validator.prepare(&definition, "$", 0)?;
    let data = parse::json(body, "正文")?;
    validator.visit(&definition, &data, "$")
}

/// Parse a project reference. Model names are one JSON Pointer segment,
/// delimited before unescaping to keep `~01` distinct from `~1`.
pub fn reference_name(reference: &str) -> Option<String> {
    let name = reference.strip_prefix("#/components/schemas/")?;
    if name.is_empty() || name.len() > 2048 || name.contains('/') {
        return None;
    }
    let mut result = String::with_capacity(name.len());
    let mut chars = name.chars();
    while let Some(c) = chars.next() {
        result.push(match c {
            '~' => match chars.next()? {
                '0' => '~',
                '1' => '/',
                _ => return None,
            },
            _ => c,
        });
    }
    Some(result)
}

struct Validator<'a> {
    models: &'a BTreeMap<String, Value>,
    nodes: usize,
    references: HashMap<&'a str, &'a Value>,
    active: HashSet<&'a str>,
    patterns: HashMap<&'a str, regex::Regex>,
    budget: Budget,
}

// Account for repeated structural checks as well as the bytes they scan.
// A short schema can visit the same array many times through allOf and refs.
struct Budget(usize);
impl Budget {
    fn charge(&mut self, work: usize) -> Result<(), String> {
        self.0 = self
            .0
            .checked_sub(work.saturating_add(64))
            .ok_or("校验工作量过大，请精简结构或正文")?;
        Ok(())
    }

    fn equal(&mut self, left: &Value, right: &Value) -> Result<bool, String> {
        self.charge(0)?;
        match (left, right) {
            (Value::Number(a), Value::Number(b)) => Ok(number::compare(a, b).is_eq()),
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                for (x, y) in a.iter().zip(b) {
                    if !self.equal(x, y)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
                for (k, v) in a {
                    self.charge(k.len())?;
                    let Some(rhs) = b.get(k) else {
                        return Ok(false);
                    };
                    if !self.equal(v, rhs)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (Value::String(a), Value::String(b)) => {
                self.charge(a.len().min(b.len()))?;
                Ok(a == b)
            }
            _ => Ok(left == right),
        }
    }
}

fn field(path: &str, name: &str) -> String {
    if path.len() > 256 {
        return format!("$…{}", &path[path.ceil_char_boundary(path.len() - 128)..])
            + &field("", name);
    }
    if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
    {
        format!("{path}.{name}")
    } else {
        format!("{path}[{}]", Value::from(name))
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::String(_) => "string",
        Value::Number(n) if number::integer(n) => "integer",
        Value::Number(_) => "number",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn size(schema: &Value, len: usize, min: &str, max: &str, path: &str) -> Result<(), String> {
    if let Some(n) = schema[min].as_u64()
        && (len as u64) < n
    {
        return Err(format!("{path} · 未达到 {min} {n}"));
    }
    if let Some(n) = schema[max].as_u64()
        && (len as u64) > n
    {
        return Err(format!("{path} · 超出 {max} {n}"));
    }
    Ok(())
}

fn numeric(schema: &Value, value: &serde_json::Number, path: &str) -> Result<(), String> {
    for (name, strict, lower) in [
        ("minimum", "exclusiveMinimum", true),
        ("maximum", "exclusiveMaximum", false),
    ] {
        for key in [name, strict] {
            if let Some(limit) = schema[key].as_number() {
                let cmp = number::compare(value, limit);
                let exclusive = key == strict || schema[strict] == true;
                if (if lower { cmp.is_lt() } else { cmp.is_gt() }) || (cmp.is_eq() && exclusive) {
                    let rule = if exclusive { strict } else { name };
                    return Err(format!("{path} · 不满足 {rule} 数值范围"));
                }
            }
        }
    }
    if let Some(n) = schema["multipleOf"].as_number()
        && !number::multiple(value, n)
    {
        return Err(format!("{path} · 不满足 multipleOf 倍数约束"));
    }
    Ok(())
}

impl Validator<'_> {
    // All shape assertions below were checked by prepare, including nested
    // optional properties, before any response data was examined.
    fn visit(&mut self, schema: &Value, data: &Value, path: &str) -> Result<(), String> {
        self.budget.charge(0)?;
        if let Some(allow) = schema.as_bool() {
            return if allow {
                Ok(())
            } else {
                Err(format!("{path} · 不允许此项"))
            };
        }
        if let Some(reference) = schema["$ref"].as_str() {
            self.budget.charge(reference.len())?;
            let target = self.references[reference];
            self.visit(target, data, path)?;
        }
        if let Some(choices) = schema["allOf"].as_array() {
            for choice in choices {
                self.visit(choice, data, path)?;
            }
        }
        if let Some(expected) = schema.get("type")
            && !(data.is_null() && schema["nullable"] == true)
        {
            let actual = kind(data);
            let matches = |t: &Value| t == actual || (actual == "integer" && t == "number");
            if !expected
                .as_array()
                .map_or_else(|| matches(expected), |a| a.iter().any(matches))
            {
                return Err(format!(
                    "{path} · 期望 {}，实际为 {actual}",
                    expected
                        .as_str()
                        .map_or_else(|| expected.to_string(), String::from)
                ));
            }
        }
        if let Some(expected) = schema.get("const")
            && !self.budget.equal(expected, data)?
        {
            return Err(format!("{path} · 与约定常量不符"));
        }
        if let Some(choices) = schema["enum"].as_array() {
            let mut found = false;
            for choice in choices {
                if self.budget.equal(choice, data)? {
                    found = true;
                    break;
                }
            }
            if !found {
                return Err(format!("{path} · 不在允许的枚举范围内"));
            }
        }
        match data {
            Value::Object(obj) => self.object(schema, obj, path)?,
            Value::Array(array) => {
                size(schema, array.len(), "minItems", "maxItems", path)?;
                if let Some(child) = schema.get("items") {
                    for (i, item) in array.iter().enumerate() {
                        self.visit(child, item, &format!("{path}[{i}]"))?;
                    }
                }
            }
            Value::String(text) => {
                if schema.get("minLength").is_some() || schema.get("maxLength").is_some() {
                    self.budget.charge(text.len())?;
                    size(schema, text.chars().count(), "minLength", "maxLength", path)?;
                }
                if let Some(pattern) = schema["pattern"].as_str() {
                    self.budget
                        .charge(text.len().saturating_mul(1 + pattern.len() / 16))?;
                    if !self.patterns[pattern].is_match(text) {
                        return Err(format!("{path} · 字符串不符合 pattern 约束"));
                    }
                }
            }
            Value::Number(n) => numeric(schema, n, path)?,
            _ => {}
        }
        Ok(())
    }

    fn object(
        &mut self,
        schema: &Value,
        obj: &Map<String, Value>,
        path: &str,
    ) -> Result<(), String> {
        size(schema, obj.len(), "minProperties", "maxProperties", path)?;
        if let Some(required) = schema["required"].as_array() {
            for name in required.iter().filter_map(Value::as_str) {
                self.budget.charge(name.len())?;
                if !obj.contains_key(name) {
                    return Err(format!("{} · 缺少必填字段", field(path, name)));
                }
            }
        }
        let properties = schema["properties"].as_object();
        if let Some(props) = properties {
            for (k, child) in props {
                self.budget.charge(k.len())?;
                if let Some(value) = obj.get(k) {
                    self.visit(child, value, &field(path, k))?;
                }
            }
        }
        if let Some(extra) = schema.get("additionalProperties")
            && extra != true
        {
            let wildcard = format!("{path}[*]");
            for (k, v) in obj {
                self.budget.charge(k.len())?;
                if properties.is_some_and(|props| props.contains_key(k)) {
                    continue;
                }
                // Dynamic response keys may themselves be private identifiers.
                if extra == false {
                    return Err(format!("{path} · 含未声明字段"));
                }
                self.visit(extra, v, &wildcard)?;
            }
        }
        Ok(())
    }
}
