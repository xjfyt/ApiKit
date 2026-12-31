//! Self-hosted workspace sharing. The server owns a dedicated SQLite database
//! and exposes a finite set of in-binary web assets.
mod assets;
mod audit;
mod auth;
mod db;
mod error;
mod execute;
mod oidc;
mod projects;
mod sso;
mod users;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
pub(crate) use error::{Error, Result};
use rusqlite::Connection;
use sso::Sso;
use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::{Mutex, Semaphore};
use url::{Host, Url};
pub(crate) use users::User;

type Startup<T> = std::result::Result<T, String>;

#[derive(Clone)]
pub(crate) struct AppState {
    db: Arc<Mutex<Connection>>,
    origin: Arc<str>,
    host: Arc<str>,
    secure: bool,
    sso: Sso,
    password_slots: Arc<Semaphore>,
}

fn normalize_origin(raw: &str) -> Startup<String> {
    let invalid = "APIKIT_SERVER_ORIGIN 须为无路径的 HTTPS 地址，本机回环地址允许 HTTP";
    let url = Url::parse(raw).map_err(|_| invalid)?;
    let local = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if !(url.scheme() == "https" || local && url.scheme() == "http")
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid.into());
    }
    Ok(url.origin().ascii_serialization())
}

/// A self-contained HTTP router without OIDC. Used by local integration tests.
///
/// # Errors
/// Rejects untrusted origins, non-server databases and inaccessible paths.
pub fn router(path: &Path, origin: &str) -> Startup<Router> {
    build(path, normalize_origin(origin)?, Sso::default())
}

fn build(path: &Path, origin: String, sso: Sso) -> Startup<Router> {
    let secure = origin.starts_with("https://");
    let db = db::open(path)?;
    if secure && users::empty(&db).map_err(|e| e.to_string())? {
        return Err("请先以默认的本机回环地址创建首个管理员，再启用 HTTPS 反向代理".into());
    }
    let (_, host) = origin.split_once("://").ok_or("服务端地址无效")?;
    let state = AppState {
        db: Arc::new(Mutex::new(db)),
        host: host.into(),
        origin: origin.into(),
        secure,
        sso,
        password_slots: Arc::new(Semaphore::new(2)),
    };
    let private = auth::routes()
        .merge(users::routes())
        .merge(projects::routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_session,
        ));
    Ok(private
        .merge(users::public())
        .merge(oidc::routes())
        .merge(assets::routes())
        .layer(DefaultBodyLimit::max(10 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state))
}

fn allow(state: &AppState, req: &Request) -> bool {
    let headers = req.headers();
    // Preserve the external Host through TLS termination. Never rely on
    // untrusted forwarding headers to determine cookie or CSRF policy.
    if !headers
        .get(header::HOST)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(state.host.as_bytes()))
    {
        return false;
    }
    if !req.uri().path().starts_with("/api/") {
        return true;
    }
    let origin = headers.get(header::ORIGIN);
    if auth::desktop(headers) {
        if matches!(
            req.uri().path(),
            "/api/login" | "/api/bootstrap" | "/api/pair/exchange"
        ) && !headers
            .get("x-apikit-client")
            .is_some_and(|v| v == "desktop")
        {
            return false;
        }
        return origin.is_none() && !headers.contains_key(header::COOKIE);
    }
    match origin {
        Some(value) => value.as_bytes() == state.origin.as_bytes(),
        None => matches!(req.method(), &Method::GET | &Method::HEAD),
    }
}

async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/api/");
    let mut response = if allow(&state, &request) {
        next.run(request).await
    } else {
        Error::forbidden().into_response()
    };
    // Json/Path extractor rejections otherwise return their own plain-text
    // diagnostics. Keep the API error shape stable and omit submitted content.
    let status = response.status();
    if api
        && (status.is_client_error() || status.is_server_error())
        && !response
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|v| v == "application/json")
    {
        let message = match status {
            StatusCode::PAYLOAD_TOO_LARGE => "请求体超过上限",
            StatusCode::NOT_FOUND => "接口不存在",
            StatusCode::METHOD_NOT_ALLOWED => "不支持的请求方法",
            _ => "请检查请求格式与参数",
        };
        response = Error::new(status, message).into_response();
    }
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(concat!(
            "default-src 'self'; connect-src 'self'; img-src 'self' data: blob:; ",
            "style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; ",
            "object-src 'none'; base-uri 'none'; form-action 'self'"
        )),
    );
    response
}

/// Start the HTTP listener using the APIKIT_SERVER_* environment settings.
///
/// # Errors
/// Returns configuration, startup and listener errors without logging credentials.
pub async fn serve() -> Startup<()> {
    let addr: SocketAddr = env::var("APIKIT_SERVER_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8787".into())
        .parse()
        .map_err(|_| "APIKIT_SERVER_ADDR 须为 IP:端口")?;
    let path = env::var_os("APIKIT_SERVER_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| "apikit-server.sqlite3".into());
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("无法监听 {addr}，{e}"))?;
    let bound = listener.local_addr().map_err(|e| e.to_string())?;
    let origin = normalize_origin(
        &env::var("APIKIT_SERVER_ORIGIN").unwrap_or_else(|_| format!("http://{bound}")),
    )?;
    if !bound.ip().is_loopback() && !origin.starts_with("https://") {
        return Err("外部监听须配置 HTTPS 反向代理与 APIKIT_SERVER_ORIGIN".into());
    }
    let sso = Sso::from_env(&origin)?;
    let app = build(&path, origin.clone(), sso)?;
    println!("ApiKit Server  {origin}  (HTTP {bound})");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_origin_is_a_single_https_origin_and_local_http_is_allowed() {
        assert_eq!(
            normalize_origin("https://EXAMPLE.invalid:443/").unwrap(),
            "https://example.invalid"
        );
        for valid in [
            "http://localhost:1234",
            "http://127.0.0.1:1234",
            "http://[::1]",
        ] {
            assert!(normalize_origin(valid).is_ok());
        }
        for invalid in [
            "http://example.invalid",
            "https://user@example.invalid",
            "https://example.invalid/bad",
            "https://example.invalid/?query",
            "file:///",
        ] {
            assert!(normalize_origin(invalid).is_err());
        }
    }
}
