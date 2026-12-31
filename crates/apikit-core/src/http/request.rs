use super::{Jar, resolve, template};
use crate::{Request, Vars, store};
use base64::Engine;
use reqwest::{Body, Client, Method, RequestBuilder, Url, header::*, multipart};
use std::{fmt::Write, path::Path};

const MAX_HEADER_BYTES: usize = 256 * 1024;
const MAX_FIELDS: usize = 4096;

fn count_header(total: &mut usize, key: &str, value: &str) -> Result<(), String> {
    *total += key.len() + value.len() + 4;
    if *total > MAX_HEADER_BYTES {
        return Err("请求头与 Cookie 总计不能超过 256 KiB".into());
    }
    Ok(())
}

fn set_auth(headers: &mut HeaderMap, req: &Request, vars: &Vars) -> Result<(), String> {
    let (name, value) = match req.auth_kind.as_str() {
        "" | "none" => return Ok(()),
        "basic" => {
            let user = resolve(&req.auth_key, vars)?;
            if user.contains(':') {
                return Err("Basic 用户名不能包含冒号".into());
            }
            let pair = format!("{user}:{}", resolve(&req.auth_value, vars)?);
            let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
            (AUTHORIZATION, format!("Basic {encoded}"))
        }
        "bearer" => {
            let token = resolve(&req.auth_value, vars)?;
            if token.trim().is_empty() {
                return Err("请填写 Bearer Token".into());
            }
            (AUTHORIZATION, format!("Bearer {token}"))
        }
        "api-key" => {
            let key = resolve(&req.auth_key, vars)?;
            let name = HeaderName::from_bytes(key.trim().as_bytes())
                .map_err(|_| "API Key 请求头名称无效")?;
            if matches!(
                name,
                CONTENT_LENGTH | TRANSFER_ENCODING | HOST | COOKIE | CONTENT_TYPE
            ) {
                return Err("请选择用于鉴权的请求头".into());
            }
            let value = resolve(&req.auth_value, vars)?;
            if value.is_empty() {
                return Err("请填写 API Key 值".into());
            }
            (name, value)
        }
        _ => return Err("不支持该鉴权类型".into()),
    };
    if headers.contains_key(&name) {
        return Err("Headers 和 Auth 设置了重复的鉴权头，请只保留一个来源".into());
    }
    let mut h = HeaderValue::from_str(&value).map_err(|_| "鉴权值含无效字符")?;
    h.set_sensitive(true);
    headers.insert(name, h);
    Ok(())
}

fn input_headers(
    req: &Request,
    vars: &Vars,
    jar: &Jar,
    url: &Url,
    with_body: bool,
) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    let mut cookies = vec![];
    let mut bytes = 0;
    if req.headers.len() + req.cookies.len() > 1024 {
        return Err("请求头及 Cookie 数量超限".into());
    }
    for (index, row) in req.headers.iter().enumerate() {
        if !row.enabled || row.key.trim().is_empty() {
            continue;
        }
        let key = resolve(&row.key, vars)?;
        let name = HeaderName::from_bytes(key.trim().as_bytes())
            .map_err(|_| format!("第 {} 行请求头名称无效", index + 1))?;
        if name == CONTENT_LENGTH
            || name == HOST
            || (name == CONTENT_TYPE && (!with_body || req.body_kind == "multipart"))
        {
            continue; // transport owns authority, actual length and multipart boundaries
        }
        if name == TRANSFER_ENCODING {
            return Err("传输编码由客户端自动设置，请移除 Transfer-Encoding".into());
        }
        let val = resolve(&row.value, vars)?;
        count_header(&mut bytes, &key, &val)?;
        let mut field = HeaderValue::from_str(&val)
            .map_err(|_| format!("第 {} 行请求头含换行或其他无效字符", index + 1))?;
        if name == COOKIE {
            cookies.extend(
                val.split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            );
            continue;
        }
        field.set_sensitive(row.secret || store::sensitive(&key) || row.value.contains("{{"));
        headers.append(name, field);
    }
    for row in req
        .cookies
        .iter()
        .filter(|r| r.enabled && !r.key.trim().is_empty())
    {
        let k = resolve(row.key.trim(), vars)?;
        let value = resolve(&row.value, vars)?;
        count_header(&mut bytes, &k, &value)?;
        if HeaderName::from_bytes(k.as_bytes()).is_err() || value.contains(';') {
            return Err("Cookie 名称或值无效".into());
        }
        cookies.push(format!("{k}={value}"));
    }
    jar.apply(url, &mut cookies);
    if !cookies.is_empty() {
        let mut value = HeaderValue::from_str(&cookies.join("; ")).map_err(|_| "Cookie 值无效")?;
        value.set_sensitive(true);
        headers.insert(COOKIE, value);
    }
    set_auth(&mut headers, req, vars)?;
    let mut total = 0;
    for (k, v) in &headers {
        total += k.as_str().len() + v.as_bytes().len() + 4;
    }
    if total > MAX_HEADER_BYTES {
        return Err("请求头与 Cookie 总计不能超过 256 KiB".into());
    }
    headers
        .entry(USER_AGENT)
        .or_insert(HeaderValue::from_static(concat!(
            "ApiKit/",
            env!("CARGO_PKG_VERSION")
        )));
    headers
        .entry(ACCEPT)
        .or_insert(HeaderValue::from_static("*/*"));
    Ok(headers)
}

// File paths must be explicitly selected in this client. A response capture
// or an imported variable cannot point an upload at a different local file.
async fn file(path: &str) -> Result<(Body, u64, String), String> {
    template::checked(path)?;
    if path.trim().is_empty() || path.contains("{{") {
        return Err("请重新选择上传文件".into());
    }
    let p = Path::new(path);
    let filename = p
        .file_name()
        .ok_or("文件名无效")?
        .to_string_lossy()
        .into_owned();
    let error = "无法读取上传文件，请重新选择";
    if !tokio::fs::metadata(p).await.map_err(|_| error)?.is_file() {
        return Err(error.into());
    }
    let file = tokio::fs::File::open(p).await.map_err(|_| error)?;
    let meta = file.metadata().await.map_err(|_| error)?;
    if !meta.is_file() {
        return Err(error.into());
    }
    Ok((Body::from(file), meta.len(), filename))
}

async fn attach(
    mut b: RequestBuilder,
    req: &Request,
    vars: &Vars,
    headers: &mut HeaderMap,
) -> Result<RequestBuilder, String> {
    let mut form_bytes = 0;
    let mut field = |v: &str| -> Result<String, String> {
        let v = resolve(v, vars)?;
        form_bytes += v.len();
        if form_bytes > 16 * 1024 * 1024 {
            return Err("表单文本不能超过 16 MiB".into());
        }
        Ok(v)
    };
    if matches!(req.body_kind.as_str(), "form" | "multipart") && req.form.len() > MAX_FIELDS {
        return Err("表单最多允许 4096 个字段".into());
    }
    let mt = match req.body_kind.as_str() {
        "none" | "" => return Ok(b),
        "json" => {
            b = b.body(template::json(&req.body, vars)?);
            "application/json"
        }
        "xml" | "text" => {
            b = b.body(resolve(&req.body, vars)?);
            if req.body_kind == "xml" {
                "application/xml"
            } else {
                "text/plain; charset=utf-8"
            }
        }
        "form" => {
            let mut data = vec![];
            for row in req.form.iter().filter(|r| r.enabled && !r.key.is_empty()) {
                if row.file {
                    return Err("含文件的表单请使用 multipart".into());
                }
                data.push((field(&row.key)?, field(&row.value)?));
            }
            b = b.form(&data);
            "application/x-www-form-urlencoded"
        }
        "multipart" => {
            let mut form = multipart::Form::new();
            let mut count = 0;
            let mut files = 0;
            for row in req.form.iter().filter(|r| r.enabled && !r.key.is_empty()) {
                let k = field(&row.key)?;
                if row.file {
                    files += 1;
                    if files > 64 {
                        return Err("一次最多上传 64 个文件".into());
                    }
                    let (body, len, name) = file(&row.value).await?;
                    let part = multipart::Part::stream_with_length(body, len)
                        .file_name(name)
                        .mime_str("application/octet-stream")
                        .map_err(|_| "附件类型无效")?;
                    form = form.part(k, part);
                } else {
                    form = form.text(k, field(&row.value)?);
                }
                count += 1;
            }
            if count == 0 {
                return Err("请添加至少一个 multipart 字段".into());
            }
            return Ok(b.multipart(form));
        }
        "binary" => {
            let (body, len, _) = file(&req.body).await?;
            headers.insert(CONTENT_LENGTH, HeaderValue::from(len));
            b = b.body(body);
            "application/octet-stream"
        }
        _ => return Err("不支持该请求体类型".into()),
    };
    headers
        .entry(CONTENT_TYPE)
        .or_insert(HeaderValue::from_static(mt));
    Ok(b)
}

pub(super) async fn build(
    pool: &Client,
    req: &Request,
    vars: &Vars,
    jar: &Jar,
    method: &Method,
    url: &Url,
    with_body: bool,
) -> Result<reqwest::Request, String> {
    let mut headers = input_headers(req, vars, jar, url, with_body)?;
    let mut b = pool.request(method.clone(), url.clone());
    if with_body {
        b = attach(b, req, vars, &mut headers).await?;
    }
    b.headers(headers)
        .build()
        .map_err(|_| "无法构建请求，请检查参数".into())
}

pub(super) fn visible_url(url: &Url, req: &Request) -> String {
    let masked = store::redact(&Request {
        url: url.to_string(),
        ..Default::default()
    });
    if req
        .url
        .split("{{")
        .skip(1)
        .filter_map(|s| s.split_once("}}"))
        .any(|(name, _)| {
            store::sensitive(name.trim())
                || req
                    .pre
                    .iter()
                    .any(|r| r.enabled && r.secret && r.key == name.trim())
        })
    {
        return format!("{}/••••••", url.origin().ascii_serialization());
    }
    masked.url.replace(store::PRIVATE, "••••••")
}

pub(super) fn summary(
    msg: &reqwest::Request,
    req: &Request,
    with_body: bool,
    target: &str,
) -> String {
    let mut out = format!("{} {target}\n", msg.method());
    for (key, v) in msg.headers() {
        let value = if v.is_sensitive() || store::sensitive(key.as_str()) {
            "••••••"
        } else {
            v.to_str().unwrap_or("[非 ASCII 值]")
        };
        let _ = writeln!(out, "{key}: {value}");
    }
    if with_body {
        match req.body_kind.as_str() {
            "json" | "xml" | "text" => {
                if req.body.len() > 8192 || req.body.contains("{{") {
                    let size = msg.body().and_then(Body::as_bytes).map_or(0, |b| b.len());
                    let _ = write!(out, "\n[{} · {size} B]", req.body_kind);
                } else {
                    let safe = store::redact(&Request {
                        body: req.body.clone(),
                        request_schema: req.request_schema.clone(),
                        ..Default::default()
                    });
                    out.push('\n');
                    out.push_str(&safe.body.replace(store::PRIVATE, "••••••"));
                }
            }
            "form" | "multipart" => {
                let n = req
                    .form
                    .iter()
                    .filter(|r| r.enabled && !r.key.is_empty())
                    .count();
                let _ = write!(out, "\n[{} · {n} 个字段]", req.body_kind);
            }
            "binary" => out.push_str("\n[二进制附件]"),
            _ => (),
        }
    }
    out
}
