//! Keep every unedited JSON Schema keyword. Only the properties, required flags
//! and homogeneous array items shown in the tree are rebuilt.
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) const MAX_FIELDS: usize = 512;
pub(super) const MAX_DEPTH: usize = 16;
const MAX_BYTES: usize = 256 * 1024;
pub(super) const TYPES: [&str; 8] = [
    "string", "integer", "number", "boolean", "object", "array", "null", "any",
];

// A decimal constraint must not be rounded when its sibling is edited.
// Normalize decimal placement and trailing zeroes without using a float.
fn decimal(token: &str) -> Option<(String, i64)> {
    let (mantissa, exp) = token.split_once(['e', 'E']).unwrap_or((token, "0"));
    let (whole, fraction) = mantissa
        .trim_start_matches('-')
        .split_once('.')
        .unwrap_or((mantissa.trim_start_matches('-'), ""));
    let digits = format!("{whole}{fraction}");
    let nonzero = digits.trim_start_matches('0');
    if nonzero.is_empty() {
        return Some((String::new(), 0));
    }
    let significant = nonzero.trim_end_matches('0');
    let power = exp
        .parse::<i64>()
        .ok()?
        .checked_sub(fraction.len() as i64)?
        .checked_add((nonzero.len() - significant.len()) as i64)?;
    Some((significant.to_owned(), power))
}

pub(super) fn parse_json(raw: &str, example: bool) -> Result<Value, String> {
    if raw.len() > MAX_BYTES {
        return Err("内容超过 256 KiB，请使用源码编辑".into());
    }
    let value: Value = serde_json::from_str(raw).map_err(|err| {
        format!(
            "请检查第 {} 行、第 {} 列的 JSON 格式",
            err.line(),
            err.column()
        )
    })?;
    // A parsed object loses earlier duplicate entries. For valid JSON exactly
    // one colon outside strings is consumed per member, including nested keys.
    let mut count = 0;
    let mut string = false;
    let mut escaped = false;
    let mut bytes = raw.bytes().enumerate().peekable();
    while let Some((start, ch)) = bytes.next() {
        if escaped {
            escaped = false;
        } else if ch == b'\\' && string {
            escaped = true;
        } else if ch == b'"' {
            string = !string;
        } else if ch == b':' && !string {
            count += 1;
        } else if !string && !example && (ch == b'-' || ch.is_ascii_digit()) {
            while bytes
                .next_if(|(_, c)| matches!(c, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'))
                .is_some()
            {}
            let end = bytes.peek().map_or(raw.len(), |(index, _)| *index);
            let token = &raw[start..end];
            let number = token
                .parse::<serde_json::Number>()
                .map_err(|_| "数字格式有误")?;
            if number.is_f64() && decimal(token) != decimal(&number.to_string()) {
                return Err("数值精度超出可视化编辑范围，请使用源码编辑".into());
            }
        }
    }
    fn members(value: &Value) -> usize {
        match value {
            Value::Object(m) => m.len() + m.values().map(members).sum::<usize>(),
            Value::Array(v) => v.iter().map(members).sum(),
            _ => 0,
        }
    }
    if count != members(&value) {
        return Err("JSON 中有同名字段，请在源码中处理后再试".into());
    }
    Ok(value)
}

fn keyed(v: &Value) -> bool {
    match v {
        Value::Object(map) => {
            ["$ref", "$dynamicRef", "$recursiveRef"].iter().any(|key| {
                map.get(*key).and_then(Value::as_str).is_some_and(|s| {
                    s.contains("/properties/") || s.contains("/items") || s.contains('%')
                })
            }) || map.values().any(keyed)
        }
        Value::Array(list) => list.iter().any(keyed),
        _ => false,
    }
}

pub(super) struct Tree {
    pub root: Node,
    pub protected: bool,
    next_id: usize,
}

pub(super) struct Node {
    pub id: usize,
    pub depth: usize,
    pub name: Option<String>,
    pub required: bool,
    pub open: bool,
    pub children: Vec<Node>,
    original: Option<String>,
    original_keys: BTreeSet<String>,
    meta: Value,
}

impl Tree {
    pub fn build(value: Value) -> Result<Self, String> {
        let mut next_id = 0;
        let protected = keyed(&value);
        let root = Node::decode(value, 0, &mut next_id, None)?;
        Ok(Self {
            root,
            protected,
            next_id,
        })
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        if raw.trim().is_empty() {
            Self::build(json!({"type":"object","properties":{}}))
        } else {
            Self::build(parse_json(raw, false)?)
        }
    }

    pub fn serialize(&self) -> Result<String, String> {
        let value = self.root.encode()?;
        let pretty = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        if pretty.len() <= MAX_BYTES {
            return Ok(pretty);
        }
        let compact = value.to_string();
        if compact.len() > MAX_BYTES {
            return Err("修改后超过 256 KiB，请精简结构".into());
        }
        Ok(compact)
    }

    pub fn node(&mut self, id: usize) -> Result<&mut Node, String> {
        self.root.find(id).ok_or_else(|| "字段已移除".into())
    }

    pub fn add(&mut self, id: usize) -> Result<usize, String> {
        let next = self.next_id;
        if self.root.len() >= MAX_FIELDS {
            return Err("字段树最多可编辑 512 个节点".into());
        }
        let parent = self.node(id)?;
        if !parent.can_add() {
            return Err("此节点无法添加子字段".into());
        }
        let key = (parent.kind() == "object").then(String::new);
        let mut counter = 0;
        let mut child = Node::decode(
            json!({"type":"string"}),
            parent.depth + 1,
            &mut counter,
            key,
        )?;
        child.id = next;
        child.original = None;
        parent.open = true;
        parent.children.push(child);
        self.next_id += 1;
        Ok(next)
    }
}

impl Node {
    fn decode(
        mut meta: Value,
        depth: usize,
        counter: &mut usize,
        name: Option<String>,
    ) -> Result<Self, String> {
        if *counter >= MAX_FIELDS || depth > MAX_DEPTH {
            return Err("字段树支持 512 个节点和 16 层嵌套，请使用源码编辑".into());
        }
        if !meta.is_object() && !meta.is_boolean() {
            return Err("每个 Schema 节点应为对象或布尔值".into());
        }
        if let Some(ty) = meta.get("type") {
            let types = ty
                .as_array()
                .map_or(std::slice::from_ref(ty), Vec::as_slice);
            if types.is_empty()
                || types.len() > 7
                || types.iter().enumerate().any(|(i, name)| {
                    !name.as_str().is_some_and(|s| TYPES[..7].contains(&s))
                        || types[..i].contains(name)
                })
            {
                return Err("type 包含重复或不支持的类型，请检查源码".into());
            }
        }
        let id = *counter;
        *counter += 1;
        let mut children = vec![];
        let mut original_keys = BTreeSet::new();
        if meta.get("properties").is_some_and(|v| !v.is_object()) {
            return Err("properties 应为字段对象".into());
        }
        let mut required = BTreeSet::new();
        if let Some(raw) = meta.get("required") {
            for item in raw.as_array().ok_or("required 应为字段名数组")? {
                if !required.insert(
                    item.as_str()
                        .ok_or("required 中的字段名应为字符串")?
                        .to_owned(),
                ) {
                    return Err("required 中有重复字段名，请先修改源码".into());
                }
            }
        }
        if meta.get("description").is_some_and(|v| !v.is_string()) {
            return Err("description 应为字符串".into());
        }
        match kind(&meta) {
            "object" if meta.get("properties").is_some() => {
                let Some(properties) = meta["properties"].as_object_mut() else {
                    return Err("properties 应为字段对象".into());
                };
                for (key, value) in std::mem::take(properties) {
                    original_keys.insert(key.clone());
                    let checked = required.contains(&key);
                    let mut field = Self::decode(value, depth + 1, counter, Some(key))?;
                    field.required = checked;
                    children.push(field);
                }
            }
            "array" if meta.get("items").is_some() => {
                let items = meta["items"].take();
                children.push(Self::decode(items, depth + 1, counter, None)?);
                meta.as_object_mut().unwrap().remove("items");
            }
            _ => {}
        }
        Ok(Self {
            id,
            depth,
            original: name.clone(),
            name,
            required: false,
            open: true,
            children,
            original_keys,
            meta,
        })
    }

    fn encode(&self) -> Result<Value, String> {
        let mut out = self.meta.clone();
        if self.kind() == "object" {
            let mut properties = serde_json::Map::new();
            // Preserve undeclared required keys and the original ordering.
            let old = self.meta.get("required").and_then(Value::as_array);
            let mut required = Vec::<String>::new();
            for key in old.into_iter().flatten().filter_map(Value::as_str) {
                if let Some(child) = self
                    .children
                    .iter()
                    .find(|n| n.original.as_deref() == Some(key))
                {
                    if child.required {
                        required.push(child.name.clone().unwrap());
                    }
                } else if !self.original_keys.contains(key) {
                    required.push(key.to_owned());
                }
            }
            for child in &self.children {
                let key = child.name.as_deref().ok_or("字段缺少名称")?;
                if child.original.as_deref() != Some(key) {
                    if key.trim().is_empty() || key.chars().any(char::is_control) || key.len() > 256
                    {
                        return Err("字段名不能为空、包含控制字符或超过 256 字节".into());
                    }
                    if !self.original_keys.contains(key)
                        && old.into_iter().flatten().any(|v| v.as_str() == Some(key))
                    {
                        return Err("此名称已在 required 中保留，请使用源码编辑".into());
                    }
                }
                if properties.insert(key.to_owned(), child.encode()?).is_some() {
                    return Err("同一对象下的字段不能重名".into());
                }
                if child.required && !required.iter().any(|v| v == key) {
                    required.push(key.to_owned());
                }
            }
            if !properties.is_empty() || out.get("properties").is_some() {
                out["properties"] = Value::Object(properties);
            }
            if !required.is_empty() || old.is_some_and(Vec::is_empty) {
                out["required"] = json!(required);
            } else {
                out.as_object_mut().unwrap().remove("required");
            }
        } else if self.kind() == "array"
            && let Some(child) = self.children.first()
        {
            out["items"] = child.encode()?;
        }
        Ok(out)
    }

    pub fn len(&self) -> usize {
        1 + self.children.iter().map(Self::len).sum::<usize>()
    }

    pub fn find(&mut self, id: usize) -> Option<&mut Self> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter_mut().find_map(|child| child.find(id))
    }

    pub fn remove(&mut self, id: usize) -> bool {
        if let Some(index) = self.children.iter().position(|child| child.id == id) {
            self.children.remove(index);
            return true;
        }
        self.children.iter_mut().any(|child| child.remove(id))
    }

    pub fn kind(&self) -> &'static str {
        if self.meta.get("type").is_none()
            && self.children.first().is_some_and(|c| c.name.is_none())
        {
            return "array";
        }
        kind(&self.meta)
    }

    pub fn can_rename(&self, protected: bool) -> bool {
        self.name.is_some() && (!protected || self.original.is_none())
    }

    pub fn can_remove(&self, protected: bool) -> bool {
        self.id != 0 && (!protected || self.can_rename(protected))
    }

    pub fn locked(&self) -> bool {
        !TYPES.contains(&self.kind())
    }

    pub fn can_add(&self) -> bool {
        self.depth < MAX_DEPTH
            && (self.kind() == "object" || self.kind() == "array" && self.children.is_empty())
    }

    pub fn can_retype(&self) -> bool {
        self.children.is_empty()
            && self
                .meta
                .get("properties")
                .is_none_or(|v| v.as_object().is_some_and(serde_json::Map::is_empty))
            && self.meta.as_object().is_some_and(|m| {
                m.keys().all(|key| {
                    matches!(
                        key.as_str(),
                        "type" | "description" | "properties" | "title" | "$comment" | "$schema"
                    ) || key.starts_with("x-")
                })
            })
            && !self.locked()
    }

    pub fn set_type(&mut self, name: &'static str) -> Result<(), String> {
        if !TYPES.contains(&name) || !self.can_retype() {
            return Err("请在源码中调整已有约束或子字段的类型".into());
        }
        if name != self.kind() {
            let meta = self.meta.as_object_mut().unwrap();
            meta.remove("properties");
            if name == "any" {
                meta.remove("type");
            } else {
                meta.insert("type".into(), Value::String(name.into()));
            }
        }
        Ok(())
    }

    pub fn description(&self) -> &str {
        self.meta
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn describe(&mut self, value: String) {
        if self.locked() {
            return;
        }
        if value.is_empty() {
            self.meta.as_object_mut().unwrap().remove("description");
        } else {
            self.meta["description"] = Value::String(value);
        }
    }
}

fn kind(meta: &Value) -> &'static str {
    if meta.is_boolean() {
        return "布尔模式";
    }
    if ["$ref", "$dynamicRef", "$recursiveRef"]
        .iter()
        .any(|key| meta.get(*key).is_some())
    {
        return "$ref";
    }
    if [
        "oneOf",
        "anyOf",
        "allOf",
        "not",
        "prefixItems",
        "if",
        "then",
        "else",
        "dependentRequired",
        "dependencies",
        "dependentSchemas",
    ]
    .iter()
    .any(|k| meta.get(k).is_some())
        || meta.get("items").is_some_and(Value::is_array)
    {
        return "复合模式";
    }
    match meta.get("type") {
        Some(v) => TYPES[..7]
            .iter()
            .copied()
            .find(|&k| v.as_str() == Some(k))
            .unwrap_or("复合模式"),
        None if meta.get("properties").is_some() => "object",
        None if meta.get("items").is_some() => "array",
        _ => "any",
    }
}
