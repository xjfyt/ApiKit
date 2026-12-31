//! Finite, deterministic examples for common response models. Never use
//! defaults, descriptions, previous responses or environment data as samples.
use super::{GENERATION, MAX_BYTES, Project, Value, contract, store};
use serde_json::{Map, Number};

pub(super) fn response(schema: &str, project: &Project) -> Result<Value, String> {
    let root: Value = serde_json::from_str(schema).map_err(|_| GENERATION)?;
    let mut builder = Builder {
        project,
        nodes: 512,
        bytes: MAX_BYTES,
    };
    builder
        .build(&root, 0)
        .map_err(str::to_owned)?
        .ok_or_else(|| GENERATION.to_owned())
}

struct Builder<'a> {
    project: &'a Project,
    nodes: usize,
    bytes: usize,
}

type Built = Result<Option<Value>, &'static str>;

impl Builder<'_> {
    fn reserve(&mut self, size: usize) -> Result<(), &'static str> {
        self.bytes = self.bytes.checked_sub(size).ok_or(GENERATION)?;
        Ok(())
    }

    fn build(&mut self, spec: &Value, depth: usize) -> Built {
        if depth > 16 || self.nodes == 0 {
            return Err(GENERATION);
        }
        self.nodes -= 1;
        if spec == false
            || spec["writeOnly"] == true
            || spec["format"]
                .as_str()
                .is_some_and(|v| v.eq_ignore_ascii_case("password"))
        {
            return Ok(None);
        }
        if let Some(reference) = spec.get("$ref") {
            let name = reference
                .as_str()
                .and_then(contract::reference_name)
                .ok_or(GENERATION)?;
            let target = self.project.models.get(&name).ok_or(GENERATION)?;
            return self.build(target, depth + 1);
        }
        // Scalar constraints can be copied only after bounding them. Complex
        // constants may contain unrestricted subtrees from a shared model.
        if let Some(literal) = spec.get("const").or_else(|| spec["enum"].get(0)) {
            match literal {
                Value::String(s) if s.len() <= 1024 => self.reserve(s.len())?,
                Value::Bool(_) | Value::Null | Value::Number(_) => (),
                _ => return Err(GENERATION),
            }
            return Ok(Some(literal.clone()));
        }
        let ty = spec["type"].as_str().or_else(|| {
            spec["type"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .find(|s| *s != "null")
        });
        let value = match ty {
            Some("object") => self.object(spec, depth)?,
            Some("array") => self.array(spec, depth)?,
            Some("integer" | "number") => numeric(spec, ty == Some("integer"))?,
            Some("string") => {
                let hint = match spec["format"].as_str() {
                    Some("date-time") => "2026-01-01T00:00:00Z",
                    Some("date") => "2026-01-01",
                    Some("email") => "demo@example.com",
                    Some("uri" | "url") => "https://example.com/",
                    Some("uuid") => "00000000-0000-4000-8000-000000000001",
                    _ => "示例",
                };
                let min = spec["minLength"].as_u64().unwrap_or(0);
                let max = spec["maxLength"].as_u64().unwrap_or(4096).min(4096);
                if min > max {
                    return Err(GENERATION);
                }
                let chars = (hint.chars().count() as u64).clamp(min, max) as usize;
                self.reserve(chars + hint.len())?;
                let mut s: String = hint.chars().take(chars).collect();
                s.extend(std::iter::repeat_n(
                    'x',
                    chars.saturating_sub(s.chars().count()),
                ));
                Value::String(s)
            }
            Some("boolean") => true.into(),
            Some("null") => Value::Null,
            _ if spec["properties"].is_object() => self.object(spec, depth)?,
            _ if spec.get("items").is_some() => self.array(spec, depth)?,
            _ if spec["type"].is_array() => Value::Null,
            _ => return Err(GENERATION),
        };
        Ok(Some(value))
    }

    fn object(&mut self, spec: &Value, depth: usize) -> Result<Value, &'static str> {
        let mut fields = Map::new();
        if let Some(props) = spec["properties"].as_object() {
            if props.len() > self.nodes {
                return Err(GENERATION);
            }
            for (key, child) in props {
                if key.len() > 256 {
                    return Err(GENERATION);
                }
                if key.eq_ignore_ascii_case("key") || store::sensitive(key) {
                    continue;
                }
                self.reserve(key.len())?;
                if let Some(v) = self.build(child, depth + 1)? {
                    fields.insert(key.clone(), v);
                }
            }
        }
        Ok(Value::Object(fields))
    }

    fn array(&mut self, spec: &Value, depth: usize) -> Result<Value, &'static str> {
        let min = spec["minItems"].as_u64().unwrap_or(0);
        let max = spec["maxItems"].as_u64().unwrap_or(16).min(16);
        if min > max {
            return Err(GENERATION);
        }
        let mut items = Vec::new();
        let Some(item) = spec.get("items") else {
            return Ok(Value::Array(items));
        };
        for _ in 0..1u64.clamp(min, max) {
            let Some(v) = self.build(item, depth + 1)? else {
                break;
            };
            items.push(v);
        }
        Ok(Value::Array(items))
    }
}

// Choose a small plausible value. The shared validator is the final authority
// on decimal precision, unsupported combinations and exclusive ranges.
fn numeric(spec: &Value, integer: bool) -> Result<Value, &'static str> {
    let min = spec["exclusiveMinimum"]
        .as_f64()
        .or_else(|| spec["minimum"].as_f64());
    let max = spec["exclusiveMaximum"]
        .as_f64()
        .or_else(|| spec["maximum"].as_f64());
    let multiple = spec["multipleOf"].as_f64().filter(|m| *m > 0.);
    let step = multiple.unwrap_or(1.);
    let mut value = 1.0f64;
    if let Some(low) = min {
        let low = low / step;
        value = value.max(
            if spec["exclusiveMinimum"].is_number() || spec["exclusiveMinimum"] == true {
                low.floor() + 1.
            } else if integer || multiple.is_some() {
                low.ceil()
            } else {
                low
            },
        );
    }
    if let Some(high) = max {
        let high = high / step;
        value = value.min(
            if spec["exclusiveMaximum"].is_number() || spec["exclusiveMaximum"] == true {
                high.ceil() - 1.
            } else if integer || multiple.is_some() {
                high.floor()
            } else {
                high
            },
        );
    }
    value *= step;
    if value.fract() == 0.0 && value.abs() <= (1u64 << 53) as f64 {
        Ok((value as i64).into())
    } else {
        Number::from_f64(value).map(Value::Number).ok_or(GENERATION)
    }
}
