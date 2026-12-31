//! A schema describes data. Preserve field names, constraints and references,
//! while applying the same policy to embedded examples and matching payloads.
use super::{Filter, Value, sensitive};
use crate::contract::reference_name;
use std::collections::BTreeMap;

pub type Models = BTreeMap<String, Value>;

fn private(spec: &Value) -> bool {
    spec["writeOnly"] == true
        || spec["format"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("password"))
}

// An unquoted variable (e.g. a numeric quantity) is legal in a request draft,
// but not in JSON. Temporarily quote just these tokens so we can hide private
// peers without losing the public fields or changing how they expand later.
// Reject existing delimiters, incomplete tokens and non-literal variable names.
fn template_sample(raw: &str) -> Option<Value> {
    if !raw.contains("{{") || raw.contains(r"\u0000") {
        return None;
    }
    let mut json = String::with_capacity(raw.len());
    let mut input = raw;
    let mut quoted = false;
    while let Some((prefix, rest)) = input.split_once("{{") {
        let mut escaped = false;
        for byte in prefix.bytes() {
            if !escaped && byte == b'"' {
                quoted = !quoted;
            }
            escaped = !escaped && byte == b'\\';
        }
        let (key, tail) = rest.split_once("}}")?;
        if key.trim().is_empty() || key.len() > 256 || key.contains(['{', '}', '"', '\\']) {
            return None;
        }
        json.push_str(prefix);
        if !quoted {
            json.push_str(r#""\u0000"#);
        }
        json.push_str(&input[prefix.len()..input.len() - tail.len()]);
        if !quoted {
            json.push_str(r#"\u0000""#);
        }
        input = tail;
    }
    json.push_str(input);
    serde_json::from_str(&json).ok()
}

struct Walk<'a> {
    models: &'a Models,
    remaining: usize,
    unparsed: bool,
}

impl Walk<'_> {
    // A model graph can be recursive or branch exponentially. Never fetch a
    // reference. Fail closed on the affected sample if the walk is too large.
    fn apply(
        &mut self,
        filter: &mut Filter,
        spec: &Value,
        value: &mut Value,
        depth: usize,
    ) -> Result<bool, ()> {
        if depth > 64 || self.remaining == 0 {
            return Err(());
        }
        self.remaining -= 1;
        if private(spec) {
            return Ok(filter.json(value, true));
        }
        let mut changed = false;
        if let Some(reference) = spec.get("$ref") {
            // Standalone exports (e.g. cURL) have no project registry. Keep
            // the definition, but never assume its payload fields are public.
            let Some(target) = reference
                .as_str()
                .and_then(reference_name)
                .and_then(|key| self.models.get(&key))
            else {
                return Ok(filter.json(value, true));
            };
            changed |= self.apply(filter, target, value, depth + 1)?;
        }
        for keyword in ["allOf", "oneOf", "anyOf"] {
            if let Some(variants) = spec[keyword].as_array() {
                for variant in variants {
                    changed |= self.apply(filter, variant, value, depth + 1)?;
                }
            }
        }
        if self.unparsed || value.as_str().is_some_and(|s| s.starts_with('\0')) {
            // A draft can contain unfinished JSON or unquoted variables. We
            // cannot safely locate just one field, so consider the whole draft.
            if let Some(fields) = spec["properties"].as_object() {
                for field in fields.values() {
                    changed |= self.apply(filter, field, value, depth + 1)?;
                }
            }
            for key in ["items", "additionalProperties"] {
                if spec[key].is_object() {
                    changed |= self.apply(filter, &spec[key], value, depth + 1)?;
                }
            }
        } else if let Some(fields) = value.as_object_mut() {
            self.remaining = self.remaining.checked_sub(fields.len()).ok_or(())?;
            for (key, item) in fields {
                if key.contains("{{") && spec["properties"].is_object() {
                    changed |= filter.json(item, true);
                    continue;
                }
                let child = spec["properties"]
                    .get(key)
                    .unwrap_or(&spec["additionalProperties"]);
                if child.is_object() {
                    changed |= self.apply(filter, child, item, depth + 1)?;
                }
            }
        } else if let Some(items) = value.as_array_mut() {
            self.remaining = self.remaining.checked_sub(items.len()).ok_or(())?;
            for (i, item) in items.iter_mut().enumerate() {
                let child = spec["prefixItems"].get(i).unwrap_or(&spec["items"]);
                if child.is_object() {
                    changed |= self.apply(filter, child, item, depth + 1)?;
                }
            }
        }
        Ok(changed)
    }
}

impl Filter {
    fn sample(&mut self, value: &mut Value, spec: &Value, models: &Models, unparsed: bool) -> bool {
        let mut walk = Walk {
            models,
            remaining: 65_536,
            unparsed,
        };
        match walk.apply(self, spec, value, 0) {
            Ok(changed) => self.json(value, false) || changed,
            Err(()) => self.json(value, true),
        }
    }

    pub(super) fn schema(&mut self, spec: &mut Value, inherited: bool, models: &Models) -> bool {
        if !spec.is_object() && !spec.is_array() {
            return false;
        }
        let mut changed = false;
        let hidden = inherited || private(spec);
        for key in ["example", "examples", "default", "const", "enum"] {
            let Some(slot) = spec.get_mut(key) else {
                continue;
            };
            let mut data = slot.take();
            let samples = match &mut data {
                Value::Array(items) if matches!(key, "examples" | "enum") => items.as_mut_slice(),
                item => std::slice::from_mut(item),
            };
            for sample in samples {
                changed |= if hidden {
                    self.json(sample, true)
                } else {
                    self.sample(sample, spec, models, false)
                };
            }
            spec[key] = data;
        }
        if let Value::Object(map) = spec {
            for (key, child) in map {
                match key.as_str() {
                    "example" | "examples" | "default" | "const" | "enum" => {}
                    "properties" | "patternProperties" | "$defs" | "definitions" => {
                        // A property named "example" is itself a schema.
                        if let Some(fields) = child.as_object_mut() {
                            for (name, field) in fields {
                                changed |= self.schema(field, hidden || sensitive(name), models);
                            }
                        }
                    }
                    _ => changed |= self.schema(child, hidden || sensitive(key), models),
                }
            }
        } else if let Value::Array(items) = spec {
            for item in items {
                changed |= self.schema(item, hidden, models);
            }
        }
        changed
    }

    pub(super) fn contract(
        &mut self,
        raw: &mut String,
        payload: Option<&mut String>,
        models: &Models,
    ) {
        if raw.is_empty() {
            if let Some(text) = payload {
                self.text(text);
            }
            return;
        }
        let Ok(mut spec) = serde_json::from_str::<Value>(raw) else {
            if raw.contains("writeOnly")
                || raw.to_ascii_lowercase().contains("password")
                || raw.contains("$ref")
            {
                self.mask(raw);
                if let Some(text) = payload {
                    self.private_sample(text);
                }
            } else {
                self.text(raw);
                if let Some(text) = payload {
                    self.text(text);
                }
            }
            return;
        };
        if let Some(text) = payload.filter(|s| !s.is_empty()) {
            if let Ok(mut data) = serde_json::from_str::<Value>(text) {
                if self.sample(&mut data, &spec, models, false) {
                    *text = data.to_string();
                }
            } else if self.for_code
                && let Some(mut data) = template_sample(text)
            {
                if self.sample(&mut data, &spec, models, false) {
                    *text = data
                        .to_string()
                        .replace(r#""\u0000"#, "")
                        .replace(r#"\u0000""#, "");
                }
            } else {
                let mut data = Value::String(std::mem::take(text));
                self.sample(&mut data, &spec, models, true);
                if let Value::String(value) = data {
                    *text = value;
                }
                self.text(text);
            }
        }
        if self.schema(&mut spec, false, models) {
            *raw = spec.to_string();
        }
    }
}
