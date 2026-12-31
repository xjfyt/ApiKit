//! Generate self-contained, redacted client examples without touching the
//! clipboard, reading local attachments, executing code or sending a request.
//!
//! Capture [public_vars] together with the request when sending. A response
//! can then present the same target even if a user edits the original tab.
use crate::{Project, Request, Vars, http, store};
use serde_json::Value;
use std::collections::BTreeMap;

mod extra;
mod other;
mod powershell;
mod script;
mod typed;
mod wire;
use wire::{MASK, Wire, is_private};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug)]
pub struct Client {
    pub language: &'static str,
    pub library: &'static str,
    pub extension: &'static str,
    emit: fn(&Wire) -> String,
}

#[derive(Clone, Debug)]
pub struct Snippet {
    pub code: String,
    pub warnings: Vec<String>,
}

macro_rules! clients {
    ($($lang:literal, $lib:literal, $ext:literal, $render:path;)*) => {
        /// Client order is shared with the language selector and saved preferences.
        pub const CLIENTS: &[Client] = &[
            $(Client { language: $lang, library: $lib, extension: $ext, emit: $render },)*
        ];
    };
}

clients! {
    "cURL", "Bash", "sh", script::curl;
    "Python", "requests", "py", script::python;
    "JavaScript", "fetch", "js", script::fetch;
    "Node.js", "axios", "cjs", script::axios;
    "Go", "net/http", "go", typed::go;
    "Java", "HttpClient", "java", typed::java;
    "C#", "HttpClient", "cs", typed::csharp;
    "Swift", "URLSession", "swift", typed::swift;
    "PHP", "cURL", "php", other::php;
    "Rust", "reqwest", "rs", other::rust;
    "Kotlin", "OkHttp", "kt", typed::kotlin;
    "Ruby", "Net::HTTP", "rb", other::ruby;
    "HTTP", "HTTP/1.1", "http", extra::http;
    "Shell", "PowerShell", "ps1", powershell::powershell;
    "Shell", "HTTPie", "sh", extra::httpie;
    "Shell", "wget", "sh", extra::wget;
    "Python", "http.client", "py", extra::http_client;
}

/// Public snapshot of the active environment. A plain [Vars] has no secrecy
/// flags, so this step must happen before those flags are discarded.
pub fn public_vars(project: &Project) -> Vars {
    let Some(env) = project
        .environments
        .iter()
        .find(|env| env.id == project.active_env)
    else {
        return Vars::new();
    };
    let mut result = Vars::new();
    for row in &env.vars {
        if row.enabled && !row.key.is_empty() {
            let value = if row.secret || is_private(&row.key) {
                MASK.into()
            } else {
                wire::public_value(&row.value)
            };
            result.insert(row.key.clone(), value);
        }
    }
    result
}

/// Take only request fields needed by the client renderers. Do not put
/// response data, saved examples, assertion literals or attachment paths
/// in the snapshot. Any private marker must remain usable as a placeholder.
pub fn public_request(req: &Request) -> Request {
    public_request_with_models(req, &BTreeMap::new())
}

/// Use the matching project revision to resolve private fields while building
/// the snapshot. Neither the models nor the schema travel with the snippet.
pub fn public_request_with_models(req: &Request, models: &BTreeMap<String, Value>) -> Request {
    let draft = Request {
        method: req.method.clone(),
        url: req.url.clone(),
        headers: req.headers.clone(),
        cookies: req.cookies.clone(),
        pre: req.pre.clone(),
        auth_kind: req.auth_kind.clone(),
        auth_key: if req.auth_kind == "api-key" {
            req.auth_key.clone()
        } else {
            String::new()
        },
        body_kind: req.body_kind.clone(),
        request_schema: req.request_schema.clone(),
        body: if matches!(req.body_kind.as_str(), "json" | "xml" | "text") {
            req.body.clone()
        } else {
            String::new()
        },
        form: if matches!(req.body_kind.as_str(), "form" | "multipart") {
            req.form.clone()
        } else {
            vec![]
        },
        timeout_ms: req.timeout_ms,
        follow: req.follow,
        ..Request::default()
    };
    let mut safe = store::redact_for_code(draft, models);
    for rows in [
        &mut safe.headers,
        &mut safe.pre,
        &mut safe.cookies,
        &mut safe.form,
    ] {
        rows.retain(|r| r.enabled && !r.key.trim().is_empty());
        for row in rows {
            row.description.clear();
            if row.secret || is_private(&row.key) {
                row.value = MASK.into();
            }
        }
    }
    for cookie in &mut safe.cookies {
        cookie.value = MASK.into();
    }
    safe
}

/// Render a request using a snapshot from [public_vars]. Never expose raw
/// [Project::values] to a renderer because that loses custom secrecy flags.
pub fn generate(req: &Request, vars: &Vars, index: usize) -> Result<Snippet, String> {
    let client = CLIENTS.get(index).ok_or("请选择代码语言")?;
    let (wire, mut warnings) = Wire::prepare(req, vars)?;
    if wire.method == "HEAD" && wire.body.is_some() {
        return Err("HEAD 请求含正文，请移除正文后再生成代码".into());
    }
    if wire.method == "GET"
        && wire.body.is_some()
        && matches!(client.language, "JavaScript" | "Swift" | "Kotlin")
    {
        return Err("此客户端不支持带正文的 GET 请求，请选择其他语言".into());
    }
    if client.library == "HTTP/1.1" {
        if wire.method == "CONNECT" {
            return Err("CONNECT 使用独立的请求目标格式，无法生成此示例".into());
        }
        if wire.body.as_ref().is_some_and(|b| b.contains(MASK)) {
            warnings.push("替换正文中的占位符后，请按 UTF-8 字节数更新 Content-Length".into());
        }
    }
    if client.library == "HTTPie" {
        // HTTPie supports special item operators such as :@ for reading
        // a header from disk. Never allow a header to become such an item.
        if !wire.method.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err("HTTPie 的示例仅支持字母组成的方法，请改用 cURL".into());
        }
        if wire.headers.iter().any(|(key, value)| {
            key.starts_with('-')
                || value.trim_start().starts_with(['@', '='])
                || value.contains('\\')
        }) {
            return Err("请求头含 HTTPie 特殊语法，无法安全还原，请改用 cURL".into());
        }
    }
    if client.library == "wget" {
        warnings.push("请使用 GNU Wget，超时按连接和读取阶段分别生效".into());
    }
    if client.library == "PowerShell" && !wire.timeout_ms.is_multiple_of(1000) {
        warnings.push("PowerShell 的超时时间已向上取整到秒".into());
    }
    if client.language == "JavaScript" {
        if matches!(wire.method.as_str(), "CONNECT" | "TRACE" | "TRACK") {
            return Err("fetch 不支持此请求方法，请选择其他语言".into());
        }
        if wire
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        {
            warnings.push("浏览器控制 Cookie，请在支持手动设置 Cookie 的客户端中运行".into());
        }
    }
    if client.language == "Java"
        && (wire.method == "CONNECT"
            || wire.headers.iter().any(|(k, _)| {
                matches!(
                    k.to_ascii_lowercase().as_str(),
                    "connection" | "expect" | "upgrade"
                )
            }))
    {
        return Err(
            "Java HttpClient 限制 CONNECT 及 Connection、Expect、Upgrade 请求头，请选择其他语言"
                .into(),
        );
    }
    if matches!(
        client.language,
        "Java" | "Kotlin" | "Node.js" | "Python" | "JavaScript" | "Shell"
    ) && client.library != "http.client"
        && wire.headers.iter().any(|(_, v)| !v.is_ascii())
    {
        warnings.push("此客户端可能限制非 ASCII 请求头，请检查字符编码".into());
    }
    if req.follow {
        warnings.push("示例只发送首个请求，不自动跟随重定向".into());
    }
    if wire.repeated()
        && client.library != "http.client"
        && matches!(
            client.language,
            "Python" | "Node.js" | "JavaScript" | "Swift" | "Ruby" | "C#" | "Shell"
        )
    {
        warnings.push("此客户端可能合并同名请求头，需保留多行可选择 cURL".into());
    }
    Ok(Snippet {
        code: (client.emit)(&wire),
        warnings,
    })
}
