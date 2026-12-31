//! A single online HTTP exchange. All user-supplied names and targets are
//! checked after template expansion, including names supplied through Auth.
use super::{Destinations, MAX_BYTES, Result, denied, invalid};
use apikit_core::{Request, Response, Vars, http};
use axum::http::StatusCode;
use reqwest::header::{ACCEPT_ENCODING, HeaderValue};
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

const MAX_HEADERS: usize = 64;
const HEADER_BYTES: usize = 32 * 1024;
const MAX_TIME_MS: u64 = 30_000;

pub(super) fn validate_shape(req: &Request) -> std::result::Result<(), &'static str> {
    if req.wait_ms > 5_000 {
        return Err("在线请求的前置等待不能超过 5 秒");
    }
    if req.headers.len() + req.cookies.len() > MAX_HEADERS
        || req.form.len() > 256
        || req.pre.len() > 64
        || req.rules.len() > 64
        || req
            .rules
            .iter()
            .filter(|r| r.op == "capture" || !r.capture.is_empty())
            .count()
            > 8
    {
        return Err(
            "每个在线请求最多允许 64 个请求头和 Cookie、256 个表单项、64 个前置变量、64 个断言和 8 个提取变量",
        );
    }
    if req.body.len() > MAX_BYTES {
        return Err("在线请求正文不能超过 1 MiB");
    }
    Ok(())
}

fn controlled(name: &str) -> bool {
    matches!(
        name,
        "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "keep-alive"
            | "expect"
            | "te"
            | "upgrade"
            | "trailer"
            | "http2-settings"
            | "via"
            | "forwarded"
            | "x-real-ip"
            | "true-client-ip"
            | "x-http-method-override"
            | "x-rewrite-url"
            | "x-csrf-token"
    ) || ["proxy-", "sec-", "x-forwarded-", "x-original-", "x-apikit-"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

pub(super) async fn prepare(
    req: &Request,
    vars: &Vars,
    jar: &http::Jar,
) -> Result<reqwest::Request> {
    if vars.len() > 512
        || vars
            .iter()
            .map(|(key, val)| key.len() + val.len())
            .sum::<usize>()
            > MAX_BYTES
    {
        return Err(invalid("在线请求变量超过 512 项或 1 MiB"));
    }
    for rule in &req.rules {
        if !matches!(rule.op.as_str(), "exists" | "capture")
            && http::resolve(&rule.expected, vars).map_err(invalid)?.len() > 8192
        {
            return Err(invalid("在线断言期望值不能超过 8 KiB"));
        }
    }
    // The desktop builder normally discards Host and Content-Length. Surface
    // these as errors so users know those values will not be sent.
    for row in req.headers.iter().filter(|h| h.enabled) {
        let key = http::resolve(&row.key, vars).map_err(invalid)?;
        if controlled(&key.trim().to_ascii_lowercase()) {
            return Err(invalid("请移除由在线客户端控制的连接、代理或转发头"));
        }
    }
    let mut msg = http::build_in_memory(req, vars, jar)
        .await
        .map_err(invalid)?;
    if !matches!(
        msg.method().as_str(),
        "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS"
    ) {
        return Err(invalid("在线调试不支持此 HTTP 方法"));
    }
    if msg
        .body()
        .is_some_and(|body| body.as_bytes().is_none_or(|bytes| bytes.len() > MAX_BYTES))
    {
        return Err(invalid("在线请求展开后的正文不能超过 1 MiB"));
    }
    msg.headers_mut()
        .entry(ACCEPT_ENCODING)
        .or_insert(HeaderValue::from_static("identity"));
    let mut bytes = 0;
    for (name, value) in msg.headers() {
        if controlled(name.as_str()) {
            return Err(invalid("请移除由在线客户端控制的连接、代理或转发头"));
        }
        if name == ACCEPT_ENCODING && !value.as_bytes().eq_ignore_ascii_case(b"identity") {
            return Err(invalid(
                "在线调试仅支持 identity 响应编码，请移除 Accept-Encoding",
            ));
        }
        bytes += name.as_str().len() + value.as_bytes().len() + 4;
    }
    if bytes > HEADER_BYTES {
        return Err(invalid("在线调试请求头总计不能超过 32 KiB"));
    }
    Ok(msg)
}

pub(super) async fn send(
    destinations: &Destinations,
    req: &Request,
    vars: &Vars,
    jar: &http::Jar,
) -> Result<Response> {
    let msg = prepare(req, vars, jar).await?;
    let url = msg.url().clone();
    destinations.check(&url).map_err(denied)?;
    let (visible_url, summary) = http::message_preview(req, &msg);
    if req.wait_ms > 0 {
        sleep(Duration::from_millis(req.wait_ms)).await;
    }
    let deadline = match req.timeout_ms {
        0 => MAX_TIME_MS,
        requested => requested.min(MAX_TIME_MS),
    };
    timeout(Duration::from_millis(deadline), async {
        let start = Instant::now();
        let (client, dns_ms) = destinations.client(&url).await.map_err(denied)?;
        let mut response = http::receive_bounded(
            async { client.execute(msg).await },
            jar,
            &url,
            start,
            MAX_BYTES,
        )
        .await;
        response.timing.dns_ms = dns_ms;
        if let (Some(connect), Some(dns)) = (&mut response.timing.connect_ms, dns_ms) {
            *connect += dns;
        }
        response.final_url = visible_url;
        response.actual = summary;
        Ok(response)
    })
    .await
    .map_err(|_| {
        (
            StatusCode::GATEWAY_TIMEOUT,
            format!("在线请求超时（{deadline} ms）"),
        )
    })?
}
