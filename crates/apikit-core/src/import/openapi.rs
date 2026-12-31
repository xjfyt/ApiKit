//! OpenAPI request projections. Only local JSON pointers are resolved, with
//! bounds on both depth and the total expansion of a generated body.
use super::*;
use serde_json::{Map, json};

const MAX_REF_DEPTH: usize = 16;
const MAX_PARAMS: usize = 512;

pub(super) fn convert(doc: &Value) -> Result<Draft, String> {
    let mut draft = Draft::new(text(&doc["info"]["title"]));
    draft.project.description = text(&doc["info"]["description"]).into();
    if let Some(models) = doc["components"]["schemas"].as_object() {
        if models.len() > MAX_ITEMS {
            return Err("模型数量超过上限".into());
        }
        for (name, schema) in models {
            draft
                .project
                .models
                .insert(name.clone(), project_schema(doc, schema));
        }
    }
    if has_external(doc) {
        draft.warn("检测到外部引用或示例地址，仅保留定义，不会读取外部文件或联网解析");
    }
    if doc.get("webhooks").is_some() {
        draft.warn("未导入 webhooks");
    }
    for (i, server) in array(&doc["servers"]).iter().enumerate() {
        if i >= 100 {
            draft.warn("只导入前 100 个服务器");
            break;
        }
        let name = match text(&server["description"]).trim() {
            "" => format!("服务器 {}", i + 1),
            name => name.to_owned(),
        };
        let addr = server_url(server, &mut draft);
        draft.environment(&name, vec![Row::new("baseUrl", addr)]);
    }
    if draft.project.environments.is_empty() {
        draft.environment("默认环境", vec![Row::new("baseUrl", "")]);
        draft.warn("未指定服务器地址，请在环境中填写 baseUrl");
    }
    let Some(paths) = doc["paths"].as_object() else {
        return if draft.project.models.is_empty() {
            Err("OpenAPI 缺少 paths 和数据模型".into())
        } else {
            Ok(draft)
        };
    };
    for (path, node) in paths {
        if !path.starts_with('/') {
            continue;
        }
        if path.len() > 65536 {
            return Err("接口路径过长".into());
        }
        let Some(item) = reference(doc, node) else {
            draft.warn("跳过无法解析的接口路径引用");
            continue;
        };
        for (method, op) in item.as_object().into_iter().flatten() {
            if !matches!(
                method.as_str(),
                "get" | "post" | "put" | "delete" | "patch" | "head" | "options" | "trace"
            ) {
                continue;
            }
            if !op.is_object() {
                draft.warn("已跳过字段格式错误的接口");
                continue;
            }
            let mut r = Request::new();
            r.method = method.to_ascii_uppercase();
            r.name = op["summary"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| op["operationId"].as_str())
                .unwrap_or(path)
                .to_string();
            r.folder = op["tags"][0].as_str().unwrap_or("默认目录").to_string();
            r.description = text(&op["description"]).into();
            if array(&op["tags"]).len() > 1 {
                r.description.push_str("\n标签 ");
                r.description.push_str(
                    &array(&op["tags"])
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" / "),
                );
            }
            if op.get("callbacks").is_some() {
                draft.warn("跳过 callbacks 回调定义");
            }
            let server = op
                .get("servers")
                .or_else(|| item.get("servers"))
                .and_then(|s| s.get(0));
            let base = match server {
                None => "{{baseUrl}}".into(),
                Some(s) => {
                    let address = server_url(s, &mut draft);
                    // An invalid override must not silently inherit another host.
                    if address.starts_with('/') {
                        format!("{{{{baseUrl}}}}{address}")
                    } else if address.is_empty() && s["url"] != "/" {
                        "{{operationBaseUrl}}".into()
                    } else {
                        address
                    }
                }
            };
            r.url = format!("{base}{}", path.replace('{', "{{").replace('}', "}}"));
            parameters(doc, item, op, &mut r, &mut draft)?;
            auth(doc, op, &mut r, &mut draft);
            if let Some(body) = op.get("requestBody") {
                if let Some(body) = reference(doc, body) {
                    body_fields(doc, &body["content"], &mut r, &mut draft);
                } else {
                    draft.warn("请求体引用无法解析，请手动填写");
                }
            }
            if let Some(responses) = op["responses"].as_object() {
                let resp = responses
                    .get("200")
                    .or_else(|| {
                        responses
                            .iter()
                            .find(|(k, _)| k.starts_with('2'))
                            .map(|(_, v)| v)
                    })
                    .or_else(|| responses.get("default"))
                    .or_else(|| responses.values().next());
                if let Some(value) = resp {
                    if let Some(response) = reference(doc, value) {
                        if let Some((_, media)) = media_type(&response["content"]) {
                            if let Some(schema) = media.get("schema") {
                                r.schema = project_schema(doc, schema).to_string();
                            }
                            if let Some(sample) = example(doc, media) {
                                r.example = literal(&sample);
                            }
                        }
                    } else {
                        draft.warn("响应引用无法解析，请检查接口文档");
                    }
                }
            }
            draft.push(r)?;
        }
    }
    Ok(draft)
}

fn has_external(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.iter().any(|(k, x)| match k.as_str() {
            "$ref" | "$dynamicRef" | "$recursiveRef" => !text(x).starts_with('#'),
            "externalValue" => x.is_string() || has_external(x),
            _ => has_external(x),
        }),
        Value::Array(arr) => arr.iter().any(has_external),
        _ => false,
    }
}

// OpenAPI references are URI fragments. Project references use JSON Pointer
// escapes only. Decode once at import, leaving sample values untouched.
fn project_schema(doc: &Value, schema: &Value) -> Value {
    fn normalize(doc: &Value, value: &mut Value) {
        match value {
            Value::Object(fields) => {
                for (key, child) in fields {
                    match key.as_str() {
                        "$ref" => {
                            if let Some((_, Some(decoded))) = target(doc, child)
                                && decoded.starts_with("/components/schemas/")
                            {
                                *child = Value::String(format!("#{decoded}"));
                            }
                        }
                        "example" | "examples" | "enum" | "const" | "default" => {}
                        "properties" | "patternProperties" | "$defs" | "definitions" => {
                            if let Some(map) = child.as_object_mut() {
                                for sub in map.values_mut() {
                                    normalize(doc, sub);
                                }
                            }
                        }
                        _ => normalize(doc, child),
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    normalize(doc, item);
                }
            }
            _ => {}
        }
    }
    let mut value = schema.clone();
    normalize(doc, &mut value);
    value
}

fn target<'a>(root: &'a Value, spec: &Value) -> Option<(&'a Value, Option<String>)> {
    let ptr = spec.as_str()?.strip_prefix('#')?;
    if !ptr.starts_with('/') || ptr.len() > 4096 {
        return None;
    }
    if ptr.contains('%')
        && let Ok(decoded) = percent_encoding::percent_decode_str(ptr).decode_utf8()
        && let Some(value) = root.pointer(&decoded)
    {
        return Some((value, Some(decoded.into_owned())));
    }
    Some((root.pointer(ptr)?, None))
}

fn reference<'a>(root: &'a Value, mut v: &'a Value) -> Option<&'a Value> {
    for _ in 0..MAX_REF_DEPTH {
        let Some(spec) = v.get("$ref") else {
            return Some(v);
        };
        v = target(root, spec)?.0;
    }
    None
}

fn server_url(server: &Value, draft: &mut Draft) -> String {
    let raw = text(&server["url"]);
    let mut addr = String::new();
    let mut parts = raw.split('{');
    addr.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let Some((name, tail)) = part.split_once('}') else {
            draft.warn("服务器地址模板无效，请重新填写");
            return String::new();
        };
        let Some(value) = server["variables"][name]["default"].as_str() else {
            draft.warn("服务器地址变量缺少默认值，请重新填写");
            return String::new();
        };
        if addr.len() + value.len() + tail.len() > 16384 {
            draft.warn("服务器地址过长，请重新填写");
            return String::new();
        }
        addr.push_str(value);
        addr.push_str(tail);
    }
    if addr.starts_with('/') && !addr.starts_with("//") {
        draft.warn("服务器使用相对路径，请在环境中补全协议和主机名");
        return addr.trim_end_matches('/').into();
    }
    if !url::Url::parse(&addr).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
    }) {
        draft.warn("已忽略无法安全使用的服务器地址，请重新填写");
        return String::new();
    }
    addr.trim_end_matches('/').to_string()
}

fn marked_private(schema: &Value) -> bool {
    schema["writeOnly"] == true || text(&schema["format"]).eq_ignore_ascii_case("password")
}

// Flattened fields don't carry a schema into storage. A private child cannot
// be masked separately there, so protect the entire field.
fn private_field(doc: &Value, schema: &Value) -> bool {
    fn visit(doc: &Value, schema: &Value, budget: &mut usize) -> bool {
        if *budget == 0 {
            return true;
        }
        *budget -= 1;
        if marked_private(schema) {
            return true;
        }
        if let Some((s, _)) = schema.get("$ref").and_then(|spec| target(doc, spec))
            && visit(doc, s, budget)
        {
            return true;
        }
        schema
            .get("items")
            .into_iter()
            .chain(schema.get("additionalProperties"))
            .chain(
                schema["properties"]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.values()),
            )
            .chain(
                ["allOf", "oneOf", "anyOf", "prefixItems"]
                    .into_iter()
                    .flat_map(|k| array(&schema[k])),
            )
            .any(|child| visit(doc, child, budget))
    }
    visit(doc, schema, &mut 128)
}

fn parameters(
    doc: &Value,
    item: &Value,
    op: &Value,
    r: &mut Request,
    draft: &mut Draft,
) -> Result<(), String> {
    let mut params = Vec::new();
    if array(&item["parameters"]).len() + array(&op["parameters"]).len() > MAX_PARAMS * 2 {
        return Err("接口参数数量超出上限".into());
    }
    for p in array(&item["parameters"])
        .iter()
        .chain(array(&op["parameters"]))
    {
        let Some(p) = reference(doc, p) else {
            draft.warn("参数引用无法解析，已跳过");
            continue;
        };
        let (name, loc) = (text(&p["name"]), text(&p["in"]));
        if name.is_empty() {
            draft.warn("已跳过缺少名称的参数");
            continue;
        }
        if let Some(row) = params.iter_mut().find(|(k, l, _)| *k == name && *l == loc) {
            *row = (name, loc, p);
        } else {
            params.push((name, loc, p));
        }
        if params.len() > MAX_PARAMS {
            return Err("单接口参数过多，最多支持 512 项".into());
        }
    }
    let mut size = 0;
    for (key, loc, p) in params {
        let sample = example(doc, p);
        let required = p["required"] == true;
        let mut row = Row::new(key, sample.as_ref().map(literal).unwrap_or_default());
        row.enabled = required || sample.is_some();
        row.secret = private_field(doc, &p["schema"]);
        row.description = text(&p["description"]).to_owned();
        size += row.key.len() + row.value.len() + row.description.len();
        if size > MAX_BYTES / 2 {
            return Err("接口参数展开过大".into());
        }
        match loc {
            "query" => {
                if row.secret && row.enabled {
                    // Keep the placeholder literal so the sender sees an unbound
                    // variable, not a URL-encoded string that it would transmit.
                    append_query(&mut r.url, key, "");
                    r.url.push_str(store::PRIVATE);
                    draft.warn("私密查询参数已替换为占位符，发送前请填写");
                } else if let Some(arr) = sample.as_ref().and_then(Value::as_array) {
                    if p["explode"] == false {
                        let joined = arr.iter().map(literal).collect::<Vec<_>>().join(",");
                        append_query(&mut r.url, key, &joined);
                    } else {
                        if arr.len() > MAX_PARAMS || arr.len().saturating_mul(key.len()) > 65536 {
                            return Err("查询数组过大".into());
                        }
                        for v in arr {
                            append_query(&mut r.url, key, &literal(v));
                        }
                    }
                } else if row.enabled {
                    append_query(&mut r.url, key, &row.value);
                } else {
                    r.description
                        .push_str(&format!("\n可选查询参数 {key}  {}", row.description));
                }
            }
            "path" => {
                if sample.is_some() && key != "baseUrl" {
                    r.pre.push(row);
                } else {
                    draft.warn("路径参数没有示例或与 baseUrl 重名，需要手动设置");
                }
            }
            "header" => r.headers.push(row),
            "cookie" => r.cookies.push(row),
            _ => draft.warn("未知参数位置，已跳过"),
        }
        if r.url.len() > 65536 {
            return Err("请求地址及查询参数超过 64 KiB".into());
        }
    }
    Ok(())
}

fn auth(doc: &Value, op: &Value, r: &mut Request, draft: &mut Draft) {
    let security = op.get("security").unwrap_or(&doc["security"]);
    let Some(map) = security[0].as_object() else {
        return;
    };
    let Some(key) = map.keys().next() else {
        return;
    };
    if array(security).len() > 1 || map.len() > 1 {
        draft.warn("接口包含多种鉴权策略，仅映射首项");
    }
    let Some(scheme) = reference(doc, &doc["components"]["securitySchemes"][key]) else {
        draft.warn("鉴权引用不可用，需要手动配置");
        return;
    };
    match text(&scheme["type"]) {
        "http"
            if matches!(
                text(&scheme["scheme"]).to_ascii_lowercase().as_str(),
                "bearer" | "basic"
            ) =>
        {
            r.auth_kind = text(&scheme["scheme"]).to_ascii_lowercase();
        }
        "apiKey" if scheme["in"] == "header" => {
            r.auth_kind = "api-key".into();
            r.auth_key = text(&scheme["name"]).into();
        }
        _ => {
            draft.warn("未映射的鉴权策略，需要手动配置");
            return;
        }
    }
    draft.warn("已导入鉴权类型，发送前请补全认证信息");
}

fn base_mime(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or(mime)
        .trim()
        .to_ascii_lowercase()
}

fn media_type(content: &Value) -> Option<(&str, &Value)> {
    let map = content.as_object()?;
    map.iter()
        .min_by_key(|(key, _)| match base_mime(key).as_str() {
            "application/json" => 0,
            s if s.ends_with("+json") => 1,
            _ => 2,
        })
        .map(|(k, v)| (k.as_str(), v))
}

fn body_fields(doc: &Value, content: &Value, r: &mut Request, draft: &mut Draft) {
    let Some((mime, media)) = media_type(content) else {
        return;
    };
    if content.as_object().is_some_and(|m| m.len() > 1) {
        draft.warn("请求体有多种格式，仅保留首选类型");
    }
    let schema = reference(doc, &media["schema"]);
    if schema.is_none() {
        draft.warn("请求体模型未解析，需手动检查");
    }
    let mut sample = example(doc, media);
    if sample.is_none() {
        sample = schema.and_then(|s| generate(doc, s, 0, &mut 512, &mut 262_144));
        if sample.is_some() {
            draft.warn("部分接口没有示例，已根据字段类型生成请求草稿，发送前请核对");
        }
    }
    r.body_kind = match base_mime(mime).as_str() {
        "application/x-www-form-urlencoded" => "form",
        "multipart/form-data" => "multipart",
        "application/octet-stream" => "binary",
        s if s == "application/json" || s.ends_with("+json") => "json",
        s if s.ends_with("/xml") || s.ends_with("+xml") => "xml",
        _ if schema.is_some_and(|s| s["format"] == "binary") => "binary",
        _ => "text",
    }
    .into();
    if r.body_kind != "multipart"
        && !r
            .headers
            .iter()
            .any(|h| h.key.eq_ignore_ascii_case("content-type"))
    {
        r.headers.push(Row::new("Content-Type", mime));
    }
    match r.body_kind.as_str() {
        "multipart" | "form" => {
            let mut seen = BTreeSet::new();
            let private = marked_private(&media["schema"]) || schema.is_some_and(marked_private);
            if let Some(properties) = schema.and_then(|s| s["properties"].as_object()) {
                if properties.len() > MAX_PARAMS {
                    draft.warn("表单过长，请求体仅导入前 512 项");
                }
                for (name, raw) in properties.iter().take(MAX_PARAMS) {
                    let resolved = reference(doc, raw);
                    let field = resolved.unwrap_or(raw);
                    let file = field["format"] == "binary" || field["items"]["format"] == "binary";
                    let value = sample
                        .as_ref()
                        .and_then(|v| v.get(name))
                        .map(literal)
                        .unwrap_or_default();
                    let mut row = Row::new(name, if file { String::new() } else { value });
                    row.secret = private || resolved.is_none() || private_field(doc, raw);
                    row.description = text(&field["description"]).chars().take(1024).collect();
                    row.file = file;
                    r.form.push(row);
                    seen.insert(name);
                }
            }
            if let Some(map) = sample.as_ref().and_then(Value::as_object) {
                let fallback_private = private || private_field(doc, &media["schema"]);
                for (name, value) in map {
                    if !seen.contains(name) {
                        if r.form.len() >= MAX_PARAMS {
                            draft.warn("表单过长，请求体仅导入前 512 项");
                            break;
                        }
                        let mut row = Row::new(name, literal(value));
                        row.secret = fallback_private;
                        r.form.push(row);
                    }
                }
            }
        }
        "binary" => {}
        "json" => {
            // Keep the original pointer (and any sibling constraints). Only the
            // generated draft above needs to follow it into the model library.
            if let Some(raw) = media.get("schema") {
                if schema.is_some_and(|s| s.is_object() || s.is_boolean()) && !has_external(raw) {
                    r.request_schema = project_schema(doc, raw).to_string();
                } else if schema.is_some() {
                    draft.warn("部分 JSON 请求结构无效或包含外部引用，未导入结构");
                }
            }
            if let Some(s) = sample {
                r.body = s.to_string();
            } else {
                draft.warn("部分 JSON 请求缺少可用示例，请补充请求体");
            }
        }
        _ => {
            if let Some(s) = sample {
                r.body = literal(&s);
            }
        }
    }
    if !r.body.is_empty() && r.request_schema.is_empty() && private_field(doc, &media["schema"]) {
        r.body = if r.body_kind == "json" {
            json!(store::PRIVATE).to_string()
        } else {
            store::PRIVATE.into()
        };
        draft.warn("无法单独隐藏私密字段，请求示例已替换为占位符");
    }
}

fn example(doc: &Value, field: &Value) -> Option<Value> {
    let named = field["examples"]
        .as_object()
        .and_then(|m| m.values().next())
        .and_then(|e| reference(doc, e))
        .and_then(|e| e.get("value"));
    field
        .get("example")
        .or(named)
        .or_else(|| reference(doc, &field["schema"]).and_then(explicit))
        .cloned()
}

fn explicit(schema: &Value) -> Option<&Value> {
    schema
        .get("example")
        .or_else(|| schema["examples"].get(0))
        .or_else(|| schema.get("default"))
        .or_else(|| schema.get("const"))
        .or_else(|| schema["enum"].get(0))
}

fn generate(
    doc: &Value,
    src: &Value,
    depth: usize,
    nodes: &mut usize,
    bytes: &mut usize,
) -> Option<Value> {
    if depth >= 8 || *nodes == 0 || *bytes == 0 {
        return None;
    }
    *nodes -= 1;
    let s = reference(doc, src)?;
    if let Some(v) = explicit(s) {
        let len = v.to_string().len();
        if len > *bytes {
            *bytes = 0;
            return None;
        }
        *bytes -= len;
        return Some(v.clone());
    }
    if let Some(choice) = s["oneOf"].get(0).or_else(|| s["anyOf"].get(0)) {
        return generate(doc, choice, depth + 1, nodes, bytes);
    }
    if s["properties"].is_object() || s["allOf"].is_array() {
        let mut map = Map::new();
        for base in array(&s["allOf"]) {
            if *nodes == 0 || *bytes == 0 {
                break;
            }
            if let Some(Value::Object(fields)) = generate(doc, base, depth + 1, nodes, bytes) {
                map.extend(fields);
            }
        }
        for (key, field) in s["properties"].as_object().into_iter().flatten() {
            if *nodes == 0 || *bytes == 0 {
                break;
            }
            if field["readOnly"] == true {
                continue;
            }
            *bytes = bytes.checked_sub(key.len())?;
            if let Some(v) = generate(doc, field, depth + 1, nodes, bytes) {
                map.insert(key.clone(), v);
            }
        }
        return Some(Value::Object(map));
    }
    match text(&s["type"]) {
        "object" => Some(json!({})),
        "array" => Some(Value::Array(
            generate(doc, &s["items"], depth + 1, nodes, bytes)
                .into_iter()
                .collect(),
        )),
        "integer" | "number" => Some(json!(0)),
        "boolean" => Some(json!(false)),
        "string" => Some(json!("")),
        _ => None,
    }
}
