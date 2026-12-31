//! Read only the parts of the current draft meant for documentation. References
//! are local, and a graph with many paths to the same model is still bounded.
use super::*;
use apikit_core::contract::reference_name;
use std::collections::HashSet;

const LIMIT: usize = 256;

#[derive(Debug, Default)]
pub(super) struct Table {
    pub model: String,
    pub linked: bool,
    pub rows: Vec<Field>,
    pub notice: &'static str,
}

#[derive(Debug, Default)]
pub(super) struct Field {
    pub name: String,
    pub kind: String,
    pub required: bool,
    pub description: String,
    pub depth: usize,
}

fn model_name(value: &Value) -> Option<String> {
    value
        .get("$ref")?
        .as_str()
        .filter(|s| s.len() <= 2048)
        .and_then(reference_name)
}

fn kind(v: &Value) -> String {
    if v.get("$ref").is_some() {
        return model_name(v).unwrap_or_else(|| "$ref".into());
    }
    let mut label = if let Some(types) = v["type"].as_array() {
        types
            .iter()
            .take(8)
            .filter_map(Value::as_str)
            .map(|s| short(s, 32))
            .collect::<Vec<_>>()
            .join(" | ")
    } else if let Some(t) = v["type"].as_str() {
        short(t, 64).into()
    } else if v.get("items").is_some() {
        "array".into()
    } else if v.get("properties").is_some() {
        "object".into()
    } else if v.get("enum").is_some() {
        "enum".into()
    } else if let Some(op) = ["allOf", "oneOf", "anyOf"]
        .into_iter()
        .find(|op| v.get(op).is_some())
    {
        op.into()
    } else if v.as_bool() == Some(false) {
        "never".into()
    } else {
        "any".into()
    };
    if v["nullable"] == true {
        label.push_str(" | null");
    }
    label
}

impl Table {
    pub(super) fn params(req: &Request, query: &[Row]) -> Self {
        let mut table = Self::default();
        for key in crate::request::path::names(&req.url) {
            if table.rows.len() == LIMIT {
                table.notice = "参数较多，仅展示前 256 项";
                return table;
            }
            table.rows.push(Field {
                name: key.into(),
                kind: "Path".into(),
                required: true,
                ..Default::default()
            });
        }
        for (source, rows) in [
            ("Query", query),
            ("Header", req.headers.as_slice()),
            ("Form", req.form.as_slice()),
        ] {
            if source == "Form" && !matches!(req.body_kind.as_str(), "form" | "multipart") {
                continue;
            }
            for row in rows
                .iter()
                .filter(|r| r.enabled && !r.key.trim().is_empty())
            {
                if table.rows.len() == LIMIT {
                    table.notice = "参数较多，仅展示前 256 项";
                    return table;
                }
                let private = row.secret
                    || row.key.len() > 256
                    || store::sensitive(&row.key)
                    || row.key.eq_ignore_ascii_case("key");
                table.rows.push(Field {
                    name: short(row.key.trim(), 256).into(),
                    kind: if row.file { "File" } else { source }.into(),
                    description: if private {
                        "私密参数".into()
                    } else {
                        note(&row.description)
                    },
                    ..Default::default()
                });
            }
        }
        table
    }

    pub(super) fn schema(text: &str, project: &Project) -> Self {
        let mut table = Self::default();
        if text.len() > 256 * 1024 {
            table.notice = "结构超过 256 KiB，暂不展开";
        } else if text.trim().is_empty() {
            return table;
        } else if let Ok(root) = serde_json::from_str::<Value>(text)
            && (root.is_object() || root.is_boolean())
        {
            table.model = kind(&root);
            table.linked = model_name(&root).is_some_and(|name| project.models.contains_key(&name));
            let mut budget = LIMIT;
            table.expand(&root, project, 0, &mut Vec::new(), &mut budget);
            if table.rows.is_empty() && table.notice.is_empty() {
                table.rows.push(Field {
                    name: "根节点".into(),
                    kind: kind(&root),
                    description: note(root["description"].as_str().unwrap_or_default()),
                    ..Default::default()
                });
            }
        } else {
            table.notice = "结构格式有误，请检查 JSON Schema";
        }
        table
    }

    fn expand(
        &mut self,
        v: &Value,
        project: &Project,
        depth: usize,
        refs: &mut Vec<String>,
        budget: &mut usize,
    ) {
        if *budget == 0 || depth + refs.len() > 12 {
            self.notice = "结构较大，仅展开部分字段";
            return;
        }
        *budget -= 1;
        if v.get("$ref").is_some() {
            if let Some(name) = model_name(v) {
                if refs.contains(&name) {
                    self.notice = "已折叠循环引用";
                } else if let Some(model) = project.models.get(&name) {
                    refs.push(name);
                    self.expand(model, project, depth, refs, budget);
                    refs.pop();
                } else {
                    self.notice = "关联模型不存在";
                }
            } else {
                self.notice = "仅展开本项目的数据模型";
            }
        }
        let required = v["required"]
            .as_array()
            .into_iter()
            .flatten()
            .take(4096)
            .filter_map(Value::as_str)
            .filter(|s| s.len() <= 1024)
            .collect::<HashSet<_>>();
        let properties = v["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, field)| (name.as_str(), field));
        let items = v.get("items").map(|item| ("[]", item));
        let extra = v
            .get("additionalProperties")
            .filter(|s| s.is_object())
            .map(|item| ("*", item));
        let variants = ["allOf", "oneOf", "anyOf"].into_iter().flat_map(|op| {
            v[op]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |field| (op, field))
        });
        for (name, field) in properties.chain(items).chain(extra).chain(variants) {
            if *budget == 0 || self.rows.len() == LIMIT {
                self.notice = "结构较大，仅展开部分字段";
                return;
            }
            let private = field["writeOnly"] == true
                || field["format"] == "password"
                || store::sensitive(short(name, 1024));
            self.rows.push(Field {
                name: short(name, 512).into(),
                required: required.contains(name),
                kind: kind(field),
                description: if private {
                    "私密字段".into()
                } else {
                    note(field["description"].as_str().unwrap_or_default())
                },
                depth,
            });
            self.expand(field, project, depth + 1, refs, budget);
        }
    }
}
