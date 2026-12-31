//! Shared transport projection. Match HTTP template and encoding rules, but
//! deliberately exclude local files, the cookie jar and real credentials.
use super::{Request, Vars, http, public_request, store};
use reqwest::{
    Method,
    header::{HeaderName, HeaderValue},
};
use std::{collections::HashSet, fmt::Write};

pub(super) const MASK: &str = "REPLACE_WITH_PRIVATE_VALUE";
const LIMIT: usize = 512 * 1024;
const TOO_LARGE: &str = "示例请求内容超过 512 KiB，请先缩小正文或参数";
const ATTACHMENT: &str = "请求含本地附件，无法安全生成完整示例，请在目标客户端中手动绑定文件";

pub(super) struct Wire {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_ms: u64,
}

pub(super) fn is_private(name: &str) -> bool {
    store::sensitive(name.trim()) || name.trim().eq_ignore_ascii_case("key")
}

fn marker(value: &str) -> String {
    value.replace(store::PRIVATE, MASK)
}

pub(super) fn public_value(value: &str) -> String {
    if value.trim_start().starts_with(['{', '[']) && !value.trim_start().starts_with("{{") {
        return marker(
            &store::redact(&Request {
                body: value.into(),
                ..Default::default()
            })
            .body,
        );
    }
    if value.contains("://") {
        return marker(
            &store::redact(&Request {
                url: value.into(),
                ..Default::default()
            })
            .url,
        );
    }
    marker(value)
}

fn plain(value: &str, vars: &Vars) -> Result<String, String> {
    http::resolve(&marker(value), vars)
}

fn headers(req: &Request, vars: &Vars) -> Result<Vec<(String, String)>, String> {
    let mut headers = vec![];
    let mut cookies = vec![];
    let mut total = 0;
    for row in &req.headers {
        let name = plain(&row.key, vars)?.trim().to_owned();
        if name.contains(MASK) {
            return Err("请使用公开的请求头名称".into());
        }
        let key = HeaderName::from_bytes(name.as_bytes()).map_err(|_| "请求头名称无效")?;
        match key.as_str() {
            "content-length" | "host" => continue,
            "content-type" if req.body_kind == "multipart" => continue,
            "transfer-encoding" => return Err("请移除由客户端自动设置的 Transfer-Encoding".into()),
            "cookie" => {
                cookies.push(MASK.to_owned());
                continue;
            }
            _ => {}
        }
        let value = if row.secret || is_private(&name) {
            MASK.to_owned()
        } else {
            public_value(&plain(&row.value, vars)?)
        };
        HeaderValue::from_str(&value).map_err(|_| "请求头内容含换行或无效字符")?;
        total += name.len() + value.len();
        if total > LIMIT {
            return Err(TOO_LARGE.into());
        }
        headers.push((name, value));
    }
    for row in &req.cookies {
        let key = plain(row.key.trim(), vars)?;
        HeaderName::from_bytes(key.as_bytes()).map_err(|_| "Cookie 名称无效")?;
        total += key.len() + MASK.len();
        if total > LIMIT {
            return Err(TOO_LARGE.into());
        }
        cookies.push(format!("{key}={MASK}"));
    }
    if !cookies.is_empty() {
        headers.push(("Cookie".into(), cookies.join("; ")));
    }
    let (name, value) = match req.auth_kind.as_str() {
        "none" | "" => return Ok(headers),
        "basic" => ("Authorization".to_owned(), format!("Basic {MASK}")),
        "bearer" => ("Authorization".to_owned(), format!("Bearer {MASK}")),
        "api-key" => {
            let name = plain(&req.auth_key, vars)?.trim().to_owned();
            let key =
                HeaderName::from_bytes(name.as_bytes()).map_err(|_| "API Key 请求头名称无效")?;
            if matches!(
                key.as_str(),
                "content-length" | "transfer-encoding" | "host" | "cookie" | "content-type"
            ) {
                return Err("API Key 请求头名称无效".into());
            }
            (name, MASK.into())
        }
        _ => return Err("不支持该鉴权类型".into()),
    };
    if headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(&name)) {
        return Err("Headers 和 Auth 设置了重复的鉴权头".into());
    }
    headers.push((name, value));
    Ok(headers)
}

fn form(req: &Request, vars: &Vars) -> Result<(String, String), String> {
    let mut parts = vec![];
    let mut size = 0;
    for row in &req.form {
        if row.file {
            return Err(ATTACHMENT.into());
        }
        let name = plain(&row.key, vars)?;
        let value = if row.secret || is_private(&name) {
            MASK.to_owned()
        } else {
            public_value(&plain(&row.value, vars)?)
        };
        size += name.len() + value.len();
        if size > LIMIT {
            return Err(TOO_LARGE.into());
        }
        parts.push((name, value));
    }
    if req.body_kind == "form" {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(parts)
            .finish();
        return Ok((body, "application/x-www-form-urlencoded".into()));
    }
    if parts.is_empty() {
        return Err("请至少填写一个表单字段".into());
    }
    // A deterministic MIME boundary keeps previews stable when changing
    // language. Never let user-provided text terminate another form part.
    const BOUNDARY: &str = "ApiKitBoundary0b5bb48040034d35";
    let mut body = String::new();
    for (name, value) in parts {
        if name.chars().any(char::is_control) || value.contains(BOUNDARY) {
            return Err("multipart 字段包含无效字符或分隔符".into());
        }
        let name = name.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = write!(
            body,
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        );
    }
    let _ = write!(body, "--{BOUNDARY}--\r\n");
    Ok((body, format!("multipart/form-data; boundary={BOUNDARY}")))
}

fn body(req: &Request, vars: &Vars) -> Result<Option<(String, String)>, String> {
    let (raw, mime) = match req.body_kind.as_str() {
        "none" | "" => return Ok(None),
        "binary" => return Err(ATTACHMENT.into()),
        "form" | "multipart" => return form(req, vars).map(Some),
        "json" if req.body == store::PRIVATE => (format!("\"{MASK}\""), "application/json"),
        "json" => (
            http::resolve_json(&marker(&req.body), vars)?,
            "application/json",
        ),
        "xml" => (plain(&req.body, vars)?, "application/xml"),
        "text" => (plain(&req.body, vars)?, "text/plain; charset=utf-8"),
        _ => return Err("不支持该正文格式".into()),
    };
    if raw.len() > LIMIT {
        return Err(TOO_LARGE.into());
    }
    // Repeat filtering after expansion: an innocuous template may turn
    // into a sensitive key, a JSON object or a URL with embedded credentials.
    let safe = store::redact(&Request {
        body: raw,
        body_kind: req.body_kind.clone(),
        headers: req.headers.clone(),
        ..Default::default()
    });
    Ok(Some((marker(&safe.body), mime.into())))
}

impl Wire {
    pub(super) fn prepare(req: &Request, vars: &Vars) -> Result<(Self, Vec<String>), String> {
        if req.body.len() > LIMIT
            || req.headers.len() + req.cookies.len() > 1024
            || req.form.len() > 4096
        {
            return Err("请求数据过大，请缩小请求内容后再生成代码".into());
        }
        let mut req = public_request(req);
        let method = req.method.trim().to_ascii_uppercase();
        Method::from_bytes(method.as_bytes()).map_err(|_| "请求方法无效")?;
        let mut values = Vars::new();
        for (k, v) in vars {
            let value = if is_private(k) {
                MASK.to_owned()
            } else {
                public_value(v)
            };
            values.insert(k.clone(), value);
        }
        for row in &mut req.pre {
            row.value = public_value(&row.value);
        }
        let vars = if req.pre.is_empty() {
            values
        } else {
            http::prepare(&req, &values)?
        };
        let url = http::resolve_url(&marker(&req.url), &vars)?;
        let url = public_value(url.as_str());
        let mut headers = headers(&req, &vars)?;
        let body = if let Some((data, mime)) = body(&req, &vars)? {
            if data.contains('\0') {
                return Err("正文含空字节，请使用目标语言的二进制上传接口".into());
            }
            if !headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            {
                headers.push(("Content-Type".into(), mime));
            }
            Some(data)
        } else {
            None
        };
        if url.len()
            + headers
                .iter()
                .map(|(k, v)| k.len() + v.len())
                .sum::<usize>()
            + body.as_ref().map_or(0, String::len)
            > LIMIT
        {
            return Err(TOO_LARGE.into());
        }
        let timeout_ms = if req.timeout_ms == 0 {
            30_000
        } else {
            req.timeout_ms.min(86_400_000)
        };
        let mut warnings = vec![];
        if url.contains(MASK)
            || headers
                .iter()
                .any(|(k, v)| k.contains(MASK) || v.contains(MASK))
            || body.as_ref().is_some_and(|s| s.contains(MASK))
        {
            warnings.push("已隐藏私密值，运行前请替换 REPLACE_WITH_PRIVATE_VALUE".into());
        }
        Ok((
            Self {
                method,
                url,
                headers,
                body,
                timeout_ms,
            },
            warnings,
        ))
    }

    pub(super) fn repeated(&self) -> bool {
        let mut seen = HashSet::new();
        self.headers
            .iter()
            .any(|(name, _)| !seen.insert(name.to_ascii_lowercase()))
    }
}
