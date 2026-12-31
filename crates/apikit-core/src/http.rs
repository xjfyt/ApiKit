//! Shared async HTTP transport for the UI, test runner and command line.
//! Reuse connections, never credentials: session data lives outside the client.
mod jar;
mod query;
mod receive;
mod request;
mod template;
#[cfg(test)]
mod tests;
mod timing;

pub use jar::Jar;
pub use query::{edit_url, query_rows, request_query, set_query, set_request_query};
pub use template::resolve;
pub(crate) use template::{json as resolve_json, prepare, url as resolve_url};
pub use timing::Timing;

use crate::{Request, Response, Row, Vars, runner, store};
use receive::{Progress, Receiver};
use reqwest::{Client, Method, Url, header::LOCATION};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_TEXT: usize = 8 * 1024 * 1024;

/// Add timing instrumentation only. The caller owns DNS, redirect, proxy and TLS policy.
pub fn measured_client_builder() -> reqwest::ClientBuilder {
    Client::builder().connector_layer(timing::ConnectLayer)
}

pub(crate) fn client_builder() -> reqwest::ClientBuilder {
    measured_client_builder()
        .dns_resolver(Arc::new(timing::SystemResolver))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .pool_idle_timeout(Duration::from_secs(60))
        .pool_max_idle_per_host(4)
}

/// Evaluate the same step-local assignments for callers with their own transport.
pub fn step_variables(req: &Request, vars: &Vars) -> Result<Vars, String> {
    prepare(req, vars)
}

/// Build a message for inspection without sending it, using a prepared variable
/// scope. Only body types which are constructed entirely in memory are allowed.
/// No desktop network configuration, file uploads or process credentials apply.
pub async fn build_in_memory(
    req: &Request,
    vars: &Vars,
    jar: &Jar,
) -> Result<reqwest::Request, String> {
    if !matches!(
        req.body_kind.as_str(),
        "" | "none" | "json" | "text" | "xml" | "form"
    ) || req.form.iter().any(|r| r.file)
    {
        return Err("在线调试仅支持无正文、JSON、文本、XML 和普通表单，不支持文件".into());
    }
    let url = resolve_url(&req.url, vars)?;
    let method = Method::from_bytes(req.method.trim().to_ascii_uppercase().as_bytes())
        .map_err(|_| "请求方法无效")?;
    // reqwest requires a client even for constructing a message. This one
    // performs no I/O and never leaves this function.
    static BUILDER: std::sync::LazyLock<Result<Client, reqwest::Error>> =
        std::sync::LazyLock::new(|| {
            Client::builder()
                .no_proxy()
                .tls_built_in_root_certs(false)
                .build()
        });
    let builder = BUILDER.as_ref().map_err(|_| "无法初始化请求构造器")?;
    request::build(builder, req, vars, jar, &method, &url, true).await
}

/// A display-only URL and header summary. Never include a resolved path or
/// query from variables whose original secrecy flags may no longer be known.
pub fn message_preview(req: &Request, msg: &reqwest::Request) -> (String, String) {
    let url = msg.url();
    let visible = if req.url.contains("{{") || req.url.trim_start().starts_with('/') {
        format!("{}/••••••", url.origin().ascii_serialization())
    } else {
        request::visible_url(url, req)
    };
    let summary = request::summary(msg, req, false, &visible);
    (visible, summary)
}

/// Receive one exchange on a caller-provided transport. The response byte
/// limit is enforced before buffering, decoding SSE, or assembling model output.
/// The caller sets its own deadline and decides which requests to send.
pub async fn receive_bounded(
    incoming: impl Future<Output = Result<reqwest::Response, reqwest::Error>>,
    jar: &Jar,
    url: &Url,
    start: Instant,
    byte_limit: usize,
) -> Response {
    let mut receiver = Receiver::new(None);
    receiver.start = Some(start);
    let result = timing::track(async {
        let response = incoming.await.map_err(network_error);
        timing::capture(&mut receiver.out.timing, response.is_ok());
        let response = response?;
        let head_ms = millis(start);
        jar.update(url, response.headers());
        read_response(&mut receiver, response, head_ms, byte_limit).await
    })
    .await;
    receiver.finish(result.err())
}

/// Send a single isolated request without carrying cookies between invocations.
pub async fn execute(req: &Request, vars: &Vars, cancel: CancellationToken) -> Response {
    execute_step(req, vars, cancel, Arc::new(Jar::default())).await
}

/// Execute with access to local project models, including nested references.
pub async fn execute_with_models(
    req: &Request,
    vars: &Vars,
    cancel: CancellationToken,
    models: &BTreeMap<String, Value>,
) -> Response {
    execute_checked(req, vars, cancel, Arc::new(Jar::default()), None, models).await
}

/// Send with a cookie jar scoped to one project/environment or a single scenario row.
pub async fn execute_step(
    req: &Request,
    vars: &Vars,
    cancel: CancellationToken,
    jar: Arc<Jar>,
) -> Response {
    execute_checked(req, vars, cancel, jar, None, &BTreeMap::new()).await
}

/// Execute a request and publish bounded, coalesced event-stream previews.
/// Only the final response owns the downloaded bytes and assertion results.
/// The callback runs on the I/O task and should replace any pending preview.
pub async fn execute_live(
    req: &Request,
    vars: &Vars,
    cancel: CancellationToken,
    jar: Arc<Jar>,
    progress: impl Fn(Response) + Send + Sync,
) -> Response {
    execute_live_with_models(req, vars, cancel, jar, &BTreeMap::new(), progress).await
}

/// Model definitions belong to the send-time project snapshot. Only check the
/// completed response, never a partially delivered JSON or event stream.
pub async fn execute_live_with_models(
    req: &Request,
    vars: &Vars,
    cancel: CancellationToken,
    jar: Arc<Jar>,
    models: &BTreeMap<String, Value>,
    progress: impl Fn(Response) + Send + Sync,
) -> Response {
    execute_checked(req, vars, cancel, jar, Some(&progress), models).await
}

async fn execute_checked(
    req: &Request,
    vars: &Vars,
    cancel: CancellationToken,
    jar: Arc<Jar>,
    progress: Option<&Progress<'_>>,
    models: &BTreeMap<String, Value>,
) -> Response {
    if cancel.is_cancelled() {
        return Response {
            error: "请求已取消".into(),
            ..Default::default()
        };
    }
    let scope;
    let vars = if req.pre.is_empty() {
        vars
    } else {
        scope = match prepare(req, vars) {
            Ok(vars) => vars,
            Err(error) => {
                return Response {
                    error,
                    ..Default::default()
                };
            }
        };
        &scope
    };
    for rule in &req.rules {
        if !matches!(rule.op.as_str(), "exists" | "capture")
            && let Err(error) = resolve(&rule.expected, vars)
        {
            return Response {
                error,
                ..Default::default()
            };
        }
    }
    let mut out = transfer(req, vars, cancel, jar, progress).await;
    if out.error.is_empty() && !req.rules.is_empty() {
        out.checks = runner::evaluate(&out, &req.rules, vars).0;
    }
    if let Some(check) = crate::contract::check(req, &out, models) {
        out.checks.push(check);
    }
    out
}

// Scenario steps already own a resolved scope and handle capture/validation
// themselves. Do not clone a potentially large request body or evaluate twice.
pub(crate) async fn execute_prepared(
    req: &Request,
    vars: &Vars,
    cancel: CancellationToken,
    jar: Arc<Jar>,
) -> Response {
    transfer(req, vars, cancel, jar, None).await
}

async fn transfer(
    req: &Request,
    vars: &Vars,
    cancel: CancellationToken,
    jar: Arc<Jar>,
    progress: Option<&Progress<'_>>,
) -> Response {
    let mut receiver = Receiver::new(progress);
    let timeout = Duration::from_millis(if req.timeout_ms == 0 {
        30000
    } else {
        req.timeout_ms.min(86400000)
    });
    let result = timing::track(async {
        let run = async {
            if req.wait_ms != 0 {
                if req.wait_ms > 86400000 {
                    return Err("等待时间不能超过一天".into());
                }
                tokio::time::sleep(Duration::from_millis(req.wait_ms)).await;
            }
            tokio::time::timeout(timeout, send(req, vars, &jar, &mut receiver))
                .await
                .map_err(|_| format!("请求超时（{} ms）", timeout.as_millis()))?
        };
        let result = tokio::select! {
            biased;
            ()=cancel.cancelled()=>Err("请求已取消".to_owned()),
            result=run=>result,
        };
        timing::capture(&mut receiver.out.timing, receiver.out.status != 0);
        result
    })
    .await;
    receiver.finish(result.err())
}

fn millis(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}
fn network_error(err: reqwest::Error) -> String {
    // Do not persist or display raw library errors, which can contain URLs.
    if err.is_timeout() {
        return "请求超时".into();
    }
    if err.is_connect() {
        use std::error::Error;
        let mut cause = err.source();
        while let Some(e) = cause {
            let diagnostic = e.to_string().to_ascii_lowercase();
            if diagnostic.contains("certificate") || diagnostic.contains("tls") {
                return "TLS 连接失败，请检查服务器证书与域名".into();
            }
            if diagnostic.contains("dns") {
                return "DNS 解析失败，请检查主机名与网络".into();
            }
            cause = e.source();
        }
        return "连接失败，请检查服务器地址、端口或网络".into();
    }
    if err.is_decode() {
        return "响应解码失败，已停止接收".into();
    }
    if err.is_body() {
        return "传输中断，请检查网络或上传文件".into();
    }
    "请求传输失败，请检查地址和请求内容".into()
}

fn next_url(
    url: &Url,
    status: u16,
    location: Option<&reqwest::header::HeaderValue>,
) -> Result<Option<Url>, String> {
    if !matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Some(location) = location else {
        return Ok(None);
    };
    let mut next = location
        .to_str()
        .ok()
        .and_then(|s| url.join(s).ok())
        .ok_or("重定向地址无效")?;
    if url.origin() != next.origin() || !next.username().is_empty() || next.password().is_some() {
        return Err("已阻止跨源或包含凭据的重定向，请检查 Location 后单独请求".into());
    }
    next.set_fragment(None);
    Ok(Some(next))
}

async fn send(
    req: &Request,
    vars: &Vars,
    jar: &Jar,
    receiver: &mut Receiver<'_>,
) -> Result<(), String> {
    let mut url = resolve_url(&req.url, vars)?;
    let mut method = Method::from_bytes(req.method.trim().to_ascii_uppercase().as_bytes())
        .map_err(|_| "请求方法无效")?;
    let pool = crate::network::client(&url).await?;
    let mut with_body = true;
    let out = &mut receiver.out;
    for hop in 0..=5 {
        let msg = request::build(&pool, req, vars, jar, &method, &url, with_body).await?;
        out.final_url = request::visible_url(&url, req);
        let summary = request::summary(&msg, req, with_body, &out.final_url);
        if hop > 0 {
            out.actual.push_str("\n\n");
        }
        out.actual.push_str(&summary);
        // One clock for all hops. Explicit waits and local validation do not
        // inflate reception times, even on cancellation before the first send.
        let start = *receiver.start.get_or_insert_with(Instant::now);
        let resp = pool.execute(msg).await.map_err(network_error)?;
        let head_ms = millis(start);
        jar.update(&url, resp.headers());
        let status = resp.status().as_u16();
        if req.follow
            && let Some(next) = next_url(&url, status, resp.headers().get(LOCATION))?
        {
            if hop == 5 {
                return Err("超过 5 次重定向，已停止".into());
            }
            if (status == 303 && method != Method::HEAD)
                || (matches!(status, 301 | 302) && method == Method::POST)
            {
                method = Method::GET;
                with_body = false;
            } else if with_body && matches!(req.body_kind.as_str(), "binary" | "multipart") {
                return Err("重定向需要重新上传附件，已停止，请手动检查目标地址".into());
            }
            url = next;
            out.timing.redirects += 1;
            out.timing.redirect_ms = millis(start);
            continue;
        }
        timing::capture(&mut out.timing, true);
        return read_response(receiver, resp, head_ms, MAX_BYTES).await;
    }
    Err("重定向循环".into())
}

async fn read_response(
    receiver: &mut Receiver<'_>,
    resp: reqwest::Response,
    head_ms: u64,
    byte_limit: usize,
) -> Result<(), String> {
    receiver.out.status = resp.status().as_u16();
    receiver.out.head_ms = head_ms;
    receiver.out.headers = resp
        .headers()
        .iter()
        .map(|(name, val)| {
            let mut row = Row::new(name.as_str(), String::from_utf8_lossy(val.as_bytes()));
            row.secret = store::sensitive(name.as_str());
            row
        })
        .collect();
    receiver.read(resp, byte_limit).await
}

fn decode(out: &mut Response, ct: &str) {
    let charset = ct
        .split(';')
        .skip(1)
        .filter_map(|s| s.trim().split_once('='))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("charset"))
        .and_then(|(_, v)| encoding_rs::Encoding::for_label(v.trim().trim_matches('"').as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    out.truncated |= out.bytes.len() > MAX_TEXT;
    let sample = &out.bytes[..out.bytes.len().min(MAX_TEXT)];
    out.body = charset.decode(sample).0.into_owned();
}
