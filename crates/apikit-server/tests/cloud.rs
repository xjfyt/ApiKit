//! Exercise the same HTTP paths as the browser and desktop clients against
//! ephemeral loopback listeners and a fresh, dedicated SQLite database.
use reqwest::{
    Client, Method, RequestBuilder, Response, StatusCode,
    header::{COOKIE, ORIGIN, SET_COOKIE},
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tempfile::TempDir;
use tokio::net::TcpListener;

#[path = "cloud/audit.rs"]
mod audit;
#[path = "cloud/delta.rs"]
mod delta;
#[path = "cloud/members.rs"]
mod members;

const PASSWORD: &str = "local-test-password";

fn credentials(name: &str) -> Value {
    json!({"username": name, "password": PASSWORD})
}

fn database() -> TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/qa");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

async fn serve(db: &TempDir, test: impl AsyncFnOnce(&Api)) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let app = apikit_server::router(&db.path().join("test.sqlite3"), &origin).unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap()
    });
    let api = Api {
        origin,
        client: Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap(),
        cookie: None,
        csrf: None,
        token: None,
    };
    test(&api).await;
    stop.send(()).unwrap();
    server.await.unwrap();
}

#[derive(Clone)]
struct Api {
    origin: String,
    client: Client,
    cookie: Option<String>,
    csrf: Option<String>,
    token: Option<String>,
}

impl Api {
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let mut request = self
            .client
            .request(method, format!("{}/api/{path}", self.origin));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        if let Some(cookie) = &self.cookie {
            request = request.header(COOKIE, cookie).header(ORIGIN, &self.origin);
        }
        if let Some(csrf) = &self.csrf {
            request = request.header("x-csrf-token", csrf);
        }
        request
    }

    fn post(&self, path: &str, body: Value) -> RequestBuilder {
        self.request(Method::POST, path).json(&body)
    }

    fn put(&self, path: &str, body: Value) -> RequestBuilder {
        self.request(Method::PUT, path).json(&body)
    }

    async fn get(&self, path: &str) -> Value {
        success(self.request(Method::GET, path)).await
    }

    async fn browser(&self, path: &str, body: Value) -> Self {
        let response = self
            .post(path, body)
            .header(ORIGIN, &self.origin)
            .send()
            .await
            .unwrap();
        let raw = response.headers()[SET_COOKIE].to_str().unwrap();
        assert!(raw.to_ascii_lowercase().contains("httponly"));
        assert!(raw.to_ascii_lowercase().contains("samesite="));
        let cookie = raw.split(';').next().unwrap().to_string();
        let result = decode(response, true).await;
        assert!(result.get("token").is_none());
        let csrf = result["csrf"].as_str().unwrap().to_string();
        assert!(!csrf.is_empty());
        let web = Self {
            cookie: Some(cookie),
            csrf: Some(csrf),
            ..self.clone()
        };
        assert_eq!(web.get("me").await["user"], result["user"]);
        web
    }

    fn desktop_request(&self, path: &str, body: Value) -> RequestBuilder {
        self.post(path, body).header("x-apikit-client", "desktop")
    }

    async fn desktop(&self, path: &str, body: Value) -> Self {
        let response = self.desktop_request(path, body).send().await.unwrap();
        assert!(!response.headers().contains_key(SET_COOKIE));
        let result = decode(response, true).await;
        let token = result["token"].as_str().unwrap().to_string();
        assert!(!token.is_empty());
        let desktop = Self {
            token: Some(token),
            ..self.clone()
        };
        assert_eq!(desktop.get("me").await["user"], result["user"]);
        desktop
    }
}

async fn decode(response: Response, ok: bool) -> Value {
    let status = response.status();
    let value = response.json::<Value>().await.unwrap();
    assert_eq!(status.is_success(), ok, "HTTP {status}: {value}");
    if !ok {
        assert!(status.is_client_error(), "HTTP {status}: {value}");
        assert!(!value["error"].as_str().unwrap().is_empty());
    }
    value
}

async fn success(request: RequestBuilder) -> Value {
    decode(request.send().await.unwrap(), true).await
}

async fn denied(request: RequestBuilder) -> StatusCode {
    let response = request.send().await.unwrap();
    let status = response.status();
    decode(response, false).await;
    status
}

#[tokio::test]
async fn bootstrap_cookie_csrf_pairing_and_logout() {
    let db = database();
    let open_public =
        || apikit_server::router(&db.path().join("test.sqlite3"), "https://cloud.invalid");
    assert!(open_public().is_err());
    serve(&db, async |api| {
        assert_eq!(api.get("status").await["bootstrap"], true);
        let web = api.browser("bootstrap", credentials("admin")).await;
        let me = web.get("me").await;
        assert_eq!(me["user"]["admin"], true);
        assert_eq!(me["csrf"], web.csrf.as_deref().unwrap());
        assert_eq!(api.get("status").await["bootstrap"], false);
        assert_eq!(api.get("status").await["sso"], false);
        denied(api.desktop_request("bootstrap", credentials("second"))).await;
        let mut missing_csrf = web.clone();
        missing_csrf.csrf = None;
        denied(missing_csrf.post("pair", json!({}))).await;
        denied(
            api.post("pair", json!({}))
                .header(COOKIE, web.cookie.as_deref().unwrap())
                .header("x-csrf-token", web.csrf.as_deref().unwrap())
                .header(ORIGIN, "https://other.invalid"),
        )
        .await;

        let old = success(web.post("pair", json!({}))).await;
        let pair = success(web.post("pair", json!({}))).await;
        assert_eq!(pair["expires_in"], 300);
        denied(api.desktop_request("pair/exchange", json!({"code":old["code"]}))).await;
        let body = json!({"code":pair["code"]});
        let desktop = api.desktop("pair/exchange", body.clone()).await;
        assert_eq!(desktop.get("me").await["user"], me["user"]);
        denied(api.desktop_request("pair/exchange", body)).await;
        success(web.post("logout", json!({}))).await;
        assert_eq!(
            denied(web.request(Method::GET, "me")).await,
            StatusCode::UNAUTHORIZED
        );
        success(desktop.post("logout", json!({}))).await;
        assert_eq!(
            denied(desktop.request(Method::GET, "me")).await,
            StatusCode::UNAUTHORIZED
        );
    })
    .await;
    assert!(open_public().is_ok());
}

#[tokio::test]
async fn admin_changes_revoke_sessions_and_unused_pairing_codes() {
    serve(&database(), async |api| {
        let admin = api.desktop("bootstrap", credentials("admin")).await;
        let admin_id = admin.get("me").await["user"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let me = format!("users/{admin_id}");
        denied(admin.put(&me, json!({"disabled":true}))).await;
        denied(admin.put(&me, json!({"admin":false}))).await;
        let created = success(admin.post("users", credentials("member"))).await;
        let user = &created["user"];
        assert_eq!(user["admin"], false);
        assert!(user.get("password").is_none());
        let target = format!("users/{}", user["id"].as_str().unwrap());
        let member = api.desktop("login", credentials("member")).await;
        denied(member.post("users", credentials("extra"))).await;
        denied(member.put(&target, json!({"admin":true}))).await;
        assert_eq!(
            admin.get("users").await["users"].as_array().unwrap().len(),
            2
        );

        let new_credentials = json!({"username":"member","password":"new-test-password"});
        success(admin.put(&target, json!({"password":new_credentials["password"]}))).await;
        denied(member.request(Method::GET, "me")).await;
        denied(api.desktop_request("login", credentials("member"))).await;
        let web = api.browser("login", new_credentials.clone()).await;
        let pair = success(web.post("pair", json!({}))).await;
        success(admin.put(&target, json!({"disabled":true}))).await;
        denied(api.desktop_request("login", new_credentials.clone())).await;
        success(admin.put(&target, json!({"disabled":false}))).await;
        // Reactivating an account must not revive old sessions or unused codes.
        denied(web.request(Method::GET, "me")).await;
        denied(api.desktop_request("pair/exchange", json!({"code":pair["code"]}))).await;
        api.desktop("login", new_credentials).await;
    })
    .await;
}

fn project(name: &str) -> Value {
    json!({
        "id":"local-id", "name":name,
        "environments":[{"id":"local", "name":"仅本地"}], "active_env":"local",
        "requests":[{"id":"list", "name":"列表", "url":"https://example.invalid/items", "method":"GET"}]
    })
}

async fn verify_editor_tools(editor: &Api, path: &str, first: &Value) {
    let import = format!("{path}/import-curl");
    let codegen = format!("{path}/codegen");
    let execute = format!("{path}/execute");
    let curl = json!({"text":"curl https://example.invalid/imported"});
    let imported = success(editor.post(&import, curl)).await;
    let snippet = json!({"request":imported["request"],"index":0});
    let generated = success(editor.post(&codegen, snippet.clone())).await;
    assert!(
        generated["code"]
            .as_str()
            .unwrap()
            .contains("example.invalid/imported")
    );

    let local = json!({"request":{"id":"local","method":"GET","url":"http://127.0.0.1:1/"}});
    denied(editor.post(&execute, local.clone())).await;
    for (tool, mut body) in [(execute, local), (codegen, snippet)] {
        body["version"] = json!(-1);
        assert_eq!(denied(editor.post(&tool, body)).await, StatusCode::CONFLICT);
    }
    let validate = format!("{path}/validate-schema");
    let mut sample =
        json!({"version":first["version"], "schema":r#"{"type":"array"}"#, "body":"[]"});
    assert_eq!(
        success(editor.post(&validate, sample.clone())).await["valid"],
        true
    );
    sample["version"] = json!(-1);
    assert_eq!(
        denied(editor.post(&validate, sample)).await,
        StatusCode::CONFLICT
    );
    let mut invalid = first["project"].clone();
    invalid["requests"][0]["url"] = json!("http://localhost/");
    let update = json!({"version":first["version"],"project":invalid});
    assert_eq!(
        denied(editor.put(path, update)).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(editor.get(path).await["version"], first["version"]);
}

#[tokio::test]
async fn validates_unsaved_examples_against_versioned_models_without_saving_the_input() {
    serve(&database(), async |api| {
        let admin = api.browser("bootstrap", credentials("admin")).await;
        let mut fixture = project("示例校验");
        fixture["models"] = json!({"Line":{"type":"object","required":["qty"],"properties":{
            "qty":{"type":"integer"},"pin":{"writeOnly":true}
        }}});
        let saved = success(admin.post("projects", json!({"project":fixture}))).await;
        let path = format!("projects/{}", saved["id"].as_str().unwrap());
        let route = format!("{path}/validate-schema");
        let mut input = json!({
            "version":saved["version"],
            "schema":r##"{"$ref":"#/components/schemas/Line"}"##,
            "body":r#"{"qty":3}"#
        });
        assert_eq!(
            success(admin.post(&route, input.clone())).await["valid"],
            true
        );
        input["body"] = json!(r#"{"qty":"value-not-for-disclosure"}"#);
        let rejected = success(admin.post(&route, input)).await;
        assert_eq!(rejected["valid"], false);
        assert!(!rejected.to_string().contains("value-not-for-disclosure"));
        let snippet = json!({
            "version":saved["version"],"index":0,
            "request":{"url":"https://example.invalid/items","method":"POST","body_kind":"json",
                "request_schema":r##"{"$ref":"#/components/schemas/Line"}"##,
                "body":r#"{"qty":3,"pin":"value-not-for-disclosure"}"#}
        });
        let generated = success(admin.post(&format!("{path}/codegen"), snippet)).await;
        let code = generated["code"].as_str().unwrap();
        assert!(code.contains("qty") && code.contains("REPLACE_WITH_PRIVATE_VALUE"));
        assert!(!code.contains("value-not-for-disclosure"));
        let current = admin.get(&path).await;
        assert_eq!(current["version"], saved["version"]);
        assert_eq!(current["project"], saved["project"]);
    })
    .await
}

#[tokio::test]
async fn membership_controls_visibility_updates_execution_and_history() {
    serve(&database(), async |api| {
        let admin = api.browser("bootstrap", credentials("admin")).await;
        let created = success(admin.post("users", credentials("owner"))).await;
        let owner = api.desktop("login", credentials("owner")).await;
        let first = success(owner.post("projects", json!({"project":project("示例")}))).await;
        assert_eq!(first["role"], "owner");
        assert_ne!(first["id"], "local-id");
        assert_eq!(first["project"]["environments"], json!([]));
        let path = format!("projects/{}", first["id"].as_str().unwrap());
        let members = format!("{path}/members");
        let history = format!("{path}/versions");
        let original = format!("{history}/{}", first["version"]);
        let admin_record = &admin.get("me").await["user"];
        let admin_path = format!("{members}/{}", admin_record["id"].as_str().unwrap());
        let owner_path = format!("{members}/{}", created["user"]["id"].as_str().unwrap());

        assert_eq!(admin.get("projects").await["projects"], json!([]));
        assert_eq!(
            denied(admin.request(Method::GET, &path)).await,
            StatusCode::NOT_FOUND
        );
        denied(admin.request(Method::GET, &original)).await;
        denied(owner.request(Method::DELETE, &owner_path)).await;
        assert_eq!(
            owner.get("users").await["users"].as_array().unwrap().len(),
            2
        );
        success(owner.put(&admin_path, json!({"role":"viewer"}))).await;
        assert_eq!(
            owner.get(&members).await["members"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(admin.get("projects").await["projects"][0]["role"], "viewer");
        assert_eq!(admin.get(&path).await["project"], first["project"]);
        let update = json!({"version":first["version"],"project":project("修订")});
        assert_eq!(
            denied(admin.put(&path, update.clone())).await,
            StatusCode::FORBIDDEN
        );
        denied(admin.put(&admin_path, json!({"role":"editor"}))).await;
        let execute = format!("{path}/execute");
        let codegen = format!("{path}/codegen");
        let snippet = json!({"request": first["project"]["requests"][0], "index":0});
        let local = json!({"request":{"id":"local","method":"GET","url":"http://127.0.0.1:1/" }});
        assert_eq!(
            denied(admin.post(&execute, local)).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            denied(admin.post(&codegen, snippet)).await,
            StatusCode::FORBIDDEN
        );

        let validate = format!("{path}/validate-schema");
        let sample = json!({"version":first["version"],"schema":"{}","body":"{}"});
        assert_eq!(
            denied(admin.post(&validate, sample)).await,
            StatusCode::FORBIDDEN
        );
        success(owner.put(&admin_path, json!({"role":"editor"}))).await;
        denied(admin.request(Method::DELETE, &owner_path)).await;
        verify_editor_tools(&admin, &path, &first).await;
        let second = success(admin.put(&path, update)).await;
        assert_eq!(second["role"], "editor");
        assert_eq!(second["name"], "修订");
        let versions = &owner.get(&history).await["versions"];
        assert_eq!(versions.as_array().unwrap().len(), 2);
        assert_eq!(versions[0]["version"], second["version"]);
        assert_eq!(versions[0]["username"], "admin");
        assert_eq!(versions[1]["username"], "owner");
        let old = owner.get(&original).await;
        assert_eq!(old["project"], first["project"]);
        let restored = success(owner.put(
            &path,
            json!({"version":second["version"], "project":old["project"]}),
        ))
        .await;
        assert_eq!(restored["project"], first["project"]);
        assert_ne!(restored["version"], first["version"]);
        success(owner.request(Method::DELETE, &admin_path)).await;
        denied(admin.request(Method::GET, &history)).await;
        denied(admin.request(Method::GET, &original)).await;
        denied(admin.request(Method::GET, &path)).await;
    })
    .await;
}

#[tokio::test]
async fn concurrent_updates_across_two_servers_have_one_winner() {
    let db = database();
    serve(&db, async |api| {
        let owner = api.desktop("bootstrap", credentials("admin")).await;
        let first = success(owner.post("projects", json!({"project":project("初稿")}))).await;
        let path = format!("projects/{}", first["id"].as_str().unwrap());
        serve(&db, async |other| {
            let peer = other.desktop("login", credentials("admin")).await;
            let update = |name| json!({"version":first["version"], "project":project(name)});
            let (a, b) = tokio::join!(
                owner.put(&path, update("桌面编辑")).send(),
                peer.put(&path, update("网页编辑")).send()
            );
            let (a, b) = (a.unwrap(), b.unwrap());
            let (winner, loser) = if a.status().is_success() {
                (a, b)
            } else {
                (b, a)
            };
            assert_eq!(loser.status(), StatusCode::CONFLICT);
            decode(loser, false).await;
            let saved = decode(winner, true).await;
            assert_eq!(owner.get(&path).await, saved);
            assert_eq!(peer.get(&path).await, saved);
            let versions = owner.get(&format!("{path}/versions")).await;
            assert_eq!(versions["versions"].as_array().unwrap().len(), 2);
        })
        .await;
    })
    .await;
}

#[test]
fn rejects_non_server_databases_without_modifying_them() {
    let db = database();
    let path = db.path().join("other.sqlite3");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE workspace(name TEXT);")
        .unwrap();
    let original = std::fs::read(&path).unwrap();
    assert!(apikit_server::router(&path, "http://127.0.0.1:8787").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[tokio::test]
async fn expired_pair_codes_and_sessions_fail_without_sleeping() {
    let directory = database();
    serve(&directory, async |api| {
        let web = api.browser("bootstrap", credentials("owner")).await;
        let db = rusqlite::Connection::open(directory.path().join("test.sqlite3")).unwrap();
        let pair = success(web.post("pair", json!({}))).await;
        db.execute("UPDATE pairs SET expires=0", []).unwrap();
        assert_eq!(
            denied(api.desktop_request("pair/exchange", json!({"code": pair["code"]}))).await,
            StatusCode::UNAUTHORIZED
        );
        db.execute("UPDATE sessions SET expires=0", []).unwrap();
        assert_eq!(
            denied(web.request(Method::GET, "me")).await,
            StatusCode::UNAUTHORIZED
        );
    })
    .await;
}
