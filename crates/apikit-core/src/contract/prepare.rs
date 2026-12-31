//! Check the entire contract before testing an instance. A bad reference or
//! unsupported assertion must not disappear behind an absent optional property.
use super::{Validator, Value, field, number, reference_name};
use regex::RegexBuilder;
use std::collections::HashSet;

const TYPES: [&str; 7] = [
    "object", "array", "string", "integer", "number", "boolean", "null",
];

fn valid_type(value: &Value) -> bool {
    match value {
        Value::String(s) => TYPES.contains(&s.as_str()),
        Value::Array(a) => {
            let mut seen = HashSet::new();
            !a.is_empty()
                && a.len() <= TYPES.len()
                && a.iter().all(|item| {
                    item.as_str()
                        .is_some_and(|t| TYPES.contains(&t) && seen.insert(t))
                })
        }
        _ => false,
    }
}

fn valid_name(key: &str) -> bool {
    key.len() <= 256 && !key.contains(char::is_control)
}

impl<'a> Validator<'a> {
    pub(super) fn prepare(
        &mut self,
        schema: &'a Value,
        path: &str,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 32 || self.nodes == 0 {
            return Err(format!("{path} · 结构层级或展开节点过多"));
        }
        self.nodes -= 1;
        if schema.is_boolean() {
            return Ok(());
        }
        let fields = schema
            .as_object()
            .ok_or_else(|| format!("{path} · 结构应为对象或布尔值"))?;
        for (key, v) in fields {
            self.budget.charge(key.len())?;
            let valid = match key.as_str() {
                // Annotations and extension data never install implicit checks.
                "title" | "description" | "example" | "examples" | "default" | "readOnly"
                | "writeOnly" | "deprecated" | "format" | "$schema" | "$comment" | "$id"
                | "externalDocs" | "xml" => true,
                key if key.starts_with("x-") => true,
                "$ref" => {
                    let reference = v
                        .as_str()
                        .ok_or_else(|| format!("{path} · 引用应为字符串"))?;
                    self.budget.charge(reference.len())?;
                    let name = reference_name(reference)
                        .ok_or_else(|| format!("{path} · 只支持项目内数据模型引用"))?;
                    let target = self
                        .models
                        .get(&name)
                        .ok_or_else(|| format!("{path} · 找不到引用的数据模型"))?;
                    if !self.active.insert(reference) {
                        return Err(format!("{path} · 数据模型存在循环引用"));
                    }
                    self.references.insert(reference, target);
                    self.prepare(target, path, depth + 1)?;
                    self.active.remove(reference);
                    true
                }
                "type" => valid_type(v),
                "nullable" => v.is_boolean(),
                "properties" => {
                    let props = v
                        .as_object()
                        .ok_or_else(|| format!("{path} · properties 应为对象"))?;
                    for (name, child) in props {
                        if !valid_name(name) {
                            return Err(format!("{path} · 字段名过长或含控制字符"));
                        }
                        self.prepare(child, &field(path, name), depth + 1)?;
                    }
                    true
                }
                "required" => {
                    let names = v
                        .as_array()
                        .ok_or_else(|| format!("{path} · required 应为数组"))?;
                    self.budget.charge(names.len().saturating_mul(256))?;
                    let mut seen = HashSet::new();
                    names.len() <= 4096
                        && names.iter().all(|name| {
                            name.as_str()
                                .is_some_and(|s| valid_name(s) && seen.insert(s))
                        })
                }
                "items" | "additionalProperties" => {
                    self.prepare(v, &format!("{path}[*]"), depth + 1)?;
                    true
                }
                "allOf" => {
                    let choices = v
                        .as_array()
                        .ok_or_else(|| format!("{path} · allOf 应为数组"))?;
                    for child in choices {
                        self.prepare(child, path, depth + 1)?;
                    }
                    !choices.is_empty()
                }
                "enum" => v.as_array().is_some_and(|a| !a.is_empty()),
                "const" => true,
                "minimum" | "maximum" => v.is_number(),
                "exclusiveMinimum" | "exclusiveMaximum" => {
                    // OpenAPI 3.0 uses a flag paired with minimum or maximum.
                    let peer = if key == "exclusiveMinimum" {
                        "minimum"
                    } else {
                        "maximum"
                    };
                    v.is_number() || (v.is_boolean() && fields.contains_key(peer))
                }
                "multipleOf" => v
                    .as_number()
                    .is_some_and(|n| number::compare(n, &0.into()).is_gt()),
                "minLength" | "maxLength" | "minItems" | "maxItems" | "minProperties"
                | "maxProperties" => v.is_u64(),
                "pattern" => {
                    let pattern = v
                        .as_str()
                        .ok_or_else(|| format!("{path} · pattern 应为字符串"))?;
                    self.budget.charge(pattern.len())?;
                    if !self.patterns.contains_key(pattern) {
                        if pattern.len() > 1024 || self.patterns.len() >= 32 {
                            return Err(format!("{path} · 正则表达式过长或数量过多"));
                        }
                        let re = RegexBuilder::new(pattern)
                            .size_limit(128 * 1024)
                            .dfa_size_limit(128 * 1024)
                            .build()
                            .map_err(|_| format!("{path} · 正则表达式无效或过于复杂"))?;
                        self.patterns.insert(pattern, re);
                    }
                    true
                }
                "oneOf"
                | "anyOf"
                | "not"
                | "if"
                | "then"
                | "else"
                | "uniqueItems"
                | "contains"
                | "prefixItems"
                | "patternProperties"
                | "unevaluatedProperties" => return Err(format!("{path} · 暂不支持 {key} 约束")),
                _ => return Err(format!("{path} · 结构包含不支持的关键字")),
            };
            if !valid {
                return Err(format!("{path} · {key} 定义无效"));
            }
        }
        Ok(())
    }
}
