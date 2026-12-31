//! Browser and desktop HTTP boundary, without a network listener.
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use std::path::Path;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:8787";
const ORIGIN: &str = "http://127.0.0.1:8787";

#[tokio::test]
async fn only_bundled_assets_are_served_from_the_configured_host() {
    let app = apikit_server::router(Path::new(":memory:"), ORIGIN).unwrap();
    for (path, host, code) in [
        ("/", HOST, StatusCode::OK),
        ("/app.js", HOST, StatusCode::OK),
        ("/state.js", HOST, StatusCode::OK),
        ("/schema.js", HOST, StatusCode::OK),
        ("/schema.css", HOST, StatusCode::OK),
        ("/completion.js", HOST, StatusCode::OK),
        ("/automation-rules.js", HOST, StatusCode::OK),
        ("/automation-trend.js", HOST, StatusCode::OK),
        ("/automation-graph.js", HOST, StatusCode::OK),
        ("/automation-graph.css", HOST, StatusCode::OK),
        ("/automation-flow.js", HOST, StatusCode::OK),
        ("/contract-doc.js", HOST, StatusCode::OK),
        ("/clients/rust.png", HOST, StatusCode::OK),
        ("/package.json", HOST, StatusCode::NOT_FOUND),
        ("/api/status", "other.invalid", StatusCode::FORBIDDEN),
        ("/auth/oidc/start", HOST, StatusCode::FORBIDDEN),
    ] {
        let request = Request::get(path)
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), code, "{path}");
        let h = response.headers();
        assert!(!h.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
        assert!(h.contains_key(header::CONTENT_SECURITY_POLICY));
        assert_eq!(h[header::CACHE_CONTROL], "no-store");
    }
}

#[tokio::test]
async fn desktop_signin_is_never_a_browser_shortcut() {
    let app = apikit_server::router(Path::new(":memory:"), ORIGIN).unwrap();
    for (origin, client, cookie, status) in [
        (Some(ORIGIN), true, false, StatusCode::FORBIDDEN),
        (None, true, true, StatusCode::FORBIDDEN),
        (None, false, false, StatusCode::FORBIDDEN),
        (
            Some("https://example.invalid"),
            false,
            false,
            StatusCode::FORBIDDEN,
        ),
        (Some(ORIGIN), false, false, StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let mut builder = Request::post("/api/login")
            .header(header::HOST, HOST)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(origin) = origin {
            builder = builder.header(header::ORIGIN, origin);
        }
        if client {
            builder = builder.header("x-apikit-client", "desktop");
        }
        if cookie {
            builder = builder.header(header::COOKIE, "apikit_session=unused");
        }
        let request = builder.body(Body::from("{}")).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        assert!(!response.headers().contains_key(header::SET_COOKIE));
    }
}

#[tokio::test]
async fn identity_endpoints_do_not_need_the_large_project_body_limit() {
    let app = apikit_server::router(Path::new(":memory:"), ORIGIN).unwrap();
    let request = Request::post("/api/login")
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(" ".repeat(16 * 1024 + 1)))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
}
