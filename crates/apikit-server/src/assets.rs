//! A fixed compile-time allowlist. No URL is ever joined to a server path.
use crate::AppState;
use axum::{Router, http::header, routing::get};

pub(super) fn routes() -> Router<AppState> {
    let mut app = Router::new();
    macro_rules! web {
        ($mime:literal, $($file:literal),+ $(,)?) => {
            $(
                app = app.route(concat!("/", $file), get(|| async {
                    let data = include_str!(concat!("../../../web/", $file));
                    ([(header::CONTENT_TYPE, $mime)], data)
                }));
            )+
        };
    }
    web!("text/html; charset=utf-8", "index.html");
    web!(
        "text/css; charset=utf-8",
        "style.css",
        "request.css",
        "schema.css",
        "response.css",
        "library.css",
        "automation.css",
        "automation-graph.css",
        "access.css"
    );
    web!(
        "text/javascript; charset=utf-8",
        "app.js",
        "state.js",
        "ui.js",
        "request.js",
        "completion.js",
        "schema.js",
        "response.js",
        "library.js",
        "automation.js",
        "automation-trend.js",
        "automation-rules.js",
        "automation-graph.js",
        "automation-flow.js",
        "contract-doc.js",
        "access.js"
    );
    macro_rules! clients {
        ($($name:literal),+) => {
            $(
                app = app.route(concat!("/clients/", $name, ".png"), get(|| async {
                    let data = include_bytes!(concat!("../../../assets/clients/", $name, ".png"));
                    ([(header::CONTENT_TYPE, "image/png")], data.as_slice())
                }));
            )+
        };
    }
    clients!(
        "csharp",
        "go",
        "java-dark",
        "java",
        "javascript",
        "kotlin",
        "nodejs",
        "php",
        "python",
        "ruby",
        "rust-dark",
        "rust",
        "swift"
    );
    app.route(
        "/",
        get(|| async { axum::response::Html(include_str!("../../../web/index.html")) }),
    )
}
