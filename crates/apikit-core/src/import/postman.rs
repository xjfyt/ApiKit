//! Import the portable, declarative subset of a Postman collection.
use super::*;

pub(super) fn convert(doc: &Value) -> Result<Draft, String> {
    if doc["info"]["schema"]
        .as_str()
        .is_some_and(|s| !s.contains("v2.1."))
    {
        return Err("仅支持 Postman Collection v2.1 JSON".into());
    }
    let mut d = Draft::new(text(&doc["info"]["name"]));
    d.project.description = description(&doc["info"]["description"]).into();
    let vars = array(&doc["variable"]).iter().map(row).collect();
    d.environment("集合变量", vars);
    items(doc, "", &doc["auth"], &mut d)?;
    Ok(d)
}

fn items(parent: &Value, folder: &str, auth: &Value, d: &mut Draft) -> Result<(), String> {
    if parent.get("event").is_some() {
        d.warn("已跳过 Postman 脚本和测试，需手动添加断言");
    }
    for entry in array(&parent["item"]) {
        let name = text(&entry["name"]);
        let auth = entry.get("auth").unwrap_or(auth);
        if entry["item"].is_array() {
            let nested = if folder.is_empty() {
                name.to_owned()
            } else {
                format!("{folder}/{name}")
            };
            if nested.len() > 4096 {
                return Err("目录名称过长".into());
            }
            items(entry, &nested, auth, d)?;
            continue;
        }
        if entry.get("event").is_some() {
            d.warn("未导入请求脚本");
        }
        let req = &entry["request"];
        let mut r = Request::new();
        r.name = name.into();
        r.folder = folder.into();
        if let Some(url) = req.as_str() {
            r.url = url.into();
        } else {
            r.method = req["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
            r.description = description(&req["description"]).into();
            r.url = request_url(&req["url"], &mut r.pre);
            r.headers = if let Some(lines) = req["header"].as_str() {
                lines
                    .lines()
                    .filter_map(|v| v.split_once(':'))
                    .map(|(k, v)| Row::new(k.trim(), v.trim()))
                    .collect()
            } else {
                array(&req["header"]).iter().map(row).collect()
            };
            body(&req["body"], &mut r, d);
        }
        if r.url.trim().is_empty() {
            d.warn("已跳过缺少 URL 的请求");
            continue;
        }
        authentication(req.get("auth").unwrap_or(auth), &mut r, d);
        r.example = text(&entry["response"][0]["body"]).into();
        d.push(r)?;
    }
    Ok(())
}

fn description(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| text(&v["content"]))
}
fn row(v: &Value) -> Row {
    let mut f = Row::new(
        text(&v["key"]),
        v.get("value")
            .filter(|v| !v.is_null())
            .map(literal)
            .unwrap_or_default(),
    );
    f.enabled = v["disabled"] != true;
    f.secret = v["type"] == "secret";
    f.description = description(&v["description"]).into();
    if v["type"] == "file" {
        f.file = true;
        f.value.clear();
    }
    f
}

fn request_url(v: &Value, vars: &mut Vec<Row>) -> String {
    if let Some(raw) = v.as_str() {
        return raw.into();
    }
    let mut url = text(&v["raw"]).to_owned();
    if url.is_empty() {
        let host = v["host"].as_str().map(str::to_owned).unwrap_or_else(|| {
            array(&v["host"])
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join(".")
        });
        if host.is_empty() {
            return String::new();
        }
        if !text(&v["protocol"]).is_empty() {
            url = format!("{}://", text(&v["protocol"]));
        }
        url.push_str(&host);
        if let Some(port) = v["port"].as_str() {
            url.push(':');
            url.push_str(port);
        }
        if let Some(path) = v["path"].as_str() {
            url.push('/');
            url.push_str(path.trim_start_matches('/'));
        } else {
            for p in array(&v["path"]) {
                url.push('/');
                url.push_str(text(p));
            }
        }
    }
    let query = array(&v["query"]);
    if !query.is_empty() && (!url.contains('?') || query.iter().any(|q| q["disabled"] == true)) {
        if let Some(end) = url.find('?') {
            url.truncate(end);
        }
        for q in query.iter().filter(|q| q["disabled"] != true) {
            // Postman's structured query values contain literal {{variables}}.
            let encoded = |s: &str| {
                url::form_urlencoded::byte_serialize(s.as_bytes())
                    .collect::<String>()
                    .replace("%7B%7B", "{{")
                    .replace("%7D%7D", "}}")
            };
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&encoded(text(&q["key"])));
            if !q["value"].is_null() {
                url.push('=');
                url.push_str(&encoded(text(&q["value"])));
            }
        }
    }
    let mut parts = url.splitn(2, '?');
    let mut out = parts
        .next()
        .unwrap_or_default()
        .split('/')
        .map(|segment| {
            if let Some(key) = segment.strip_prefix(':').filter(|name| !name.is_empty()) {
                format!("{{{{{key}}}}}")
            } else {
                segment.into()
            }
        })
        .collect::<Vec<_>>()
        .join("/");
    if let Some(query) = parts.next() {
        out.push('?');
        out.push_str(query);
    }
    vars.extend(array(&v["variable"]).iter().map(row));
    out
}

fn authentication(auth: &Value, r: &mut Request, d: &mut Draft) {
    let kind = text(&auth["type"]);
    let value = |key: &str| {
        array(&auth[kind])
            .iter()
            .find(|p| p["key"] == key)
            .map_or("", |p| text(&p["value"]))
    };
    match kind {
        "basic" => {
            r.auth_kind = "basic".into();
            r.auth_key = value("username").into();
            r.auth_value = value("password").into();
        }
        "bearer" => {
            r.auth_kind = "bearer".into();
            r.auth_value = value("token").into();
        }
        "apikey" if value("in") != "query" => {
            r.auth_kind = "api-key".into();
            r.auth_key = value("key").into();
            r.auth_value = value("value").into();
        }
        "" | "noauth" => {}
        _ => d.warn("不支持的 Postman 鉴权方式，需要手动配置"),
    }
}

fn body(body: &Value, r: &mut Request, d: &mut Draft) {
    if body["disabled"] == true {
        return;
    }
    let mode = text(&body["mode"]);
    match mode {
        "raw" => {
            r.body = text(&body["raw"]).into();
            let language = text(&body["options"]["raw"]["language"]);
            let header = r
                .headers
                .iter()
                .find(|f| f.key.eq_ignore_ascii_case("content-type"))
                .map(|f| f.value.to_ascii_lowercase())
                .unwrap_or_default();
            r.body_kind = if language == "json" || header.contains("json") {
                "json"
            } else if language == "xml" || header.contains("xml") {
                "xml"
            } else {
                "text"
            }
            .into();
        }
        "formdata" | "urlencoded" => {
            r.body_kind = if mode == "formdata" {
                "multipart"
            } else {
                "form"
            }
            .into();
            r.form = array(&body[mode]).iter().map(row).collect();
        }
        "file" => r.body_kind = "binary".into(),
        "" => {}
        _ => d.warn("跳过不支持的 Postman 正文类型"),
    }
}
