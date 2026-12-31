//! A separate, single-origin transport for project sync. The request debugger's
//! redirects, proxies, client certificates and cookies never apply here.
use super::{Document, Item, Project, Session};
use reqwest::{RequestBuilder, Url};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::HashSet, net::Ipv4Addr, time::Duration};

// The server caps snapshots at 8 MiB. Allow the surrounding metadata as well.
const DOC_SIZE: usize = 8 * 1024 * 1024 + 4096;

pub(super) fn origin(address: &str) -> Result<String, String> {
    const BAD: &str = "请输入服务器地址，仅包含协议、主机和可选端口";
    let raw = address.trim();
    let (_, host) = raw.split_once("://").ok_or(BAD)?;
    let host = host.strip_suffix('/').unwrap_or(host);
    if host.is_empty()
        || host.contains(['@', '/', '?', '#', '\\', '*', '%'])
        || host.ends_with(':')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(BAD.into());
    }
    let url = Url::parse(raw).map_err(|_| BAD)?;
    if !url.has_host() || url.port() == Some(0) {
        return Err(BAD.into());
    }
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !(url.scheme() == "https" || url.scheme() == "http" && local) {
        return Err("远程服务器必须使用 HTTPS，仅本机允许 HTTP".into());
    }
    Ok(url.origin().ascii_serialization())
}

#[derive(Debug)]
pub(super) enum Error {
    Expired,
    Conflict,
    Unsupported,
    Invalid,
    Other(String),
}

impl From<Error> for String {
    fn from(error: Error) -> Self {
        match error {
            Error::Expired => "登录已过期，请重新配对".into(),
            Error::Conflict => "云端版本已更新，未覆盖远端项目。请拉取副本核对".into(),
            Error::Unsupported => "未找到云端项目或服务，请核对地址并刷新列表".into(),
            Error::Invalid => "云端数据格式异常，请核对服务器地址和版本".into(),
            Error::Other(message) => message,
        }
    }
}

fn transport(error: reqwest::Error) -> Error {
    Error::Other(
        if error.is_timeout() {
            "同步超时，请刷新列表核对云端版本"
        } else {
            "无法连接云端，请检查服务器地址、证书和网络"
        }
        .into(),
    )
}

async fn send<T: DeserializeOwned>(request: RequestBuilder, limit: usize) -> Result<T, Error> {
    let mut response = request
        .header("x-apikit-client", "desktop")
        .send()
        .await
        .map_err(transport)?;
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 => Error::Expired,
            409 => Error::Conflict,
            403 => Error::Other("当前账号无权执行该操作，请检查项目权限".into()),
            404 | 405 | 501 => Error::Unsupported,
            413 => Error::Other("项目超过服务器大小限制".into()),
            429 => Error::Other("请求过于频繁，请稍后重试".into()),
            300..=399 => Error::Other("不跟随重定向，请填写最终服务器地址".into()),
            code => Error::Other(format!("云端请求失败（HTTP {code}）")),
        });
    }
    let too_large = || Error::Other("云端响应超过大小限制".into());
    if response
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(too_large());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if chunk.len() > limit - data.len() {
            return Err(too_large());
        }
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).map_err(|_| Error::Invalid)
}

fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

fn valid(item: &Item) -> bool {
    valid_id(&item.id)
        && (item.can_write() || matches!(item.role.as_str(), "runner" | "viewer"))
        && (1..=i64::MAX as u64).contains(&item.version)
        && !item.name.trim().is_empty()
        && item.name.chars().count() <= 256
        && !item.name.chars().any(char::is_control)
}

pub(super) struct Client {
    http: reqwest::Client,
    api: String,
}

impl Client {
    pub(super) fn new(address: &str) -> Result<Self, String> {
        let api = format!("{}/api", origin(address)?);
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .resolve("localhost", (Ipv4Addr::LOCALHOST, 0).into())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| "无法创建同步客户端")?;
        Ok(Self { http, api })
    }

    pub(super) async fn pair(&self, code: &str) -> Result<Session, Error> {
        fn valid_key(value: &str, size: usize) -> bool {
            value.len() == size
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        }
        let invalid = || Error::Other("配对码无效或已过期，请在网页端重新生成".into());
        if !valid_key(code, 24) {
            return Err(invalid());
        }
        let request = self
            .http
            .post(format!("{}/pair/exchange", self.api))
            .json(&serde_json::json!({ "code": code }));
        let session: Session = send(request, 4096).await.map_err(|e| match e {
            Error::Expired => invalid(),
            other => other,
        })?;
        let name = &session.user.username;
        if !valid_key(&session.token, 43)
            || name.trim().is_empty()
            || name.chars().count() > 64
            || name.chars().any(char::is_control)
        {
            return Err(Error::Invalid);
        }
        Ok(session)
    }

    pub(super) async fn list(&self, token: &str) -> Result<Vec<Item>, Error> {
        #[derive(Deserialize)]
        struct Projects {
            projects: Vec<Item>,
        }
        let request = self
            .http
            .get(format!("{}/projects", self.api))
            .bearer_auth(token);
        let Projects { projects } = send(request, 4 * 1024 * 1024).await?;
        let mut ids = HashSet::new();
        if projects
            .iter()
            .any(|item| !valid(item) || !ids.insert(&item.id))
        {
            return Err(Error::Invalid);
        }
        Ok(projects)
    }

    pub(super) async fn logout(&self, token: &str) -> Result<(), Error> {
        #[derive(Deserialize)]
        struct Logout {
            ok: bool,
        }
        let request = self
            .http
            .post(format!("{}/logout", self.api))
            .bearer_auth(token)
            .json(&serde_json::json!({}));
        let Logout { ok } = send(request, 4096).await?;
        ok.then_some(()).ok_or(Error::Invalid)
    }

    pub(super) async fn push(
        &self,
        token: &str,
        binding: Option<(&str, u64)>,
        project: &Project,
    ) -> Result<Item, Error> {
        #[derive(Serialize)]
        struct Upload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            version: Option<u64>,
            project: &'a Project,
        }
        let (request, version) = match binding {
            Some((id, v)) if valid_id(id) && v > 0 => (
                self.http.put(format!("{}/projects/{id}", self.api)),
                Some(v),
            ),
            None => (self.http.post(format!("{}/projects", self.api)), None),
            _ => return Err(Error::Invalid),
        };
        let request = request
            .bearer_auth(token)
            .json(&Upload { version, project });
        let item: Item = send(request, DOC_SIZE).await?;
        if !valid(&item)
            || item.name != project.name
            || !item.can_write()
            || binding.is_some_and(|(id, _)| id != item.id)
            || Some(item.version) != version.unwrap_or(0).checked_add(1)
        {
            return Err(Error::Invalid);
        }
        Ok(item)
    }

    pub(super) async fn pull(&self, token: &str, id: &str) -> Result<Document, Error> {
        if !valid_id(id) {
            return Err(Error::Invalid);
        }
        let request = self
            .http
            .get(format!("{}/projects/{id}", self.api))
            .bearer_auth(token);
        let doc: Document = send(request, DOC_SIZE).await?;
        if !valid(&doc.item) || id != doc.item.id || doc.item.name != doc.project.name {
            return Err(Error::Invalid);
        }
        Ok(doc)
    }

    // Only the version number is sent. A local baseline stays inside this
    // process. On incompatible data, discard it and fetch one complete copy.
    pub(super) async fn pull_since(
        &self,
        token: &str,
        id: &str,
        version: u64,
        baseline: &Project,
    ) -> Result<(Document, bool), Error> {
        if !valid_id(id) || !(1..=i64::MAX as u64).contains(&version) {
            return Err(Error::Invalid);
        }
        let request = self
            .http
            .get(format!("{}/projects/{id}/delta?base={version}", self.api))
            .bearer_auth(token);
        match send::<Increment>(request, DOC_SIZE)
            .await
            .and_then(|v| v.decode(id, version, baseline))
        {
            Ok(result) => Ok(result),
            Err(Error::Unsupported | Error::Invalid) => Ok((self.pull(token, id).await?, false)),
            Err(error) => Err(error),
        }
    }
}

#[derive(Deserialize)]
struct Increment {
    #[serde(flatten)]
    item: Item,
    base: Option<u64>,
    project: Option<Project>,
    delta: Option<serde_json::Value>,
}

impl Increment {
    fn decode(self, id: &str, version: u64, baseline: &Project) -> Result<(Document, bool), Error> {
        let item = self.item;
        if !valid(&item) || id != item.id || item.version < version {
            return Err(Error::Invalid);
        }
        let (project, incremental) = match (self.base, self.delta, self.project) {
            (Some(v), Some(delta), None) if v == version => {
                let project = apikit_core::cloud::delta::apply(baseline, delta)
                    .map_err(|_| Error::Invalid)?;
                (project, true)
            }
            (None, None, Some(project)) => (project, false),
            _ => return Err(Error::Invalid),
        };
        if item.name != project.name || item.version == version && &project != baseline {
            return Err(Error::Invalid);
        }
        Ok((Document { item, project }, incremental))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::{BodyExt, Full};
    use hyper::{
        Request, Response,
        body::{Bytes, Incoming},
        server::conn::http1,
        service::service_fn,
    };
    use hyper_util::rt::TokioIo;
    use serde_json::{Value, json};
    use std::convert::Infallible;

    #[test]
    fn accepts_only_clean_origins_and_keeps_http_local() {
        for valid in [
            "http://localhost:8787",
            "http://[::1]",
            "http://127.0.0.1:8000",
            "https://cloud.example",
        ] {
            assert_eq!(origin(&format!("{valid}/")).unwrap(), valid);
        }
        for bad in [
            "http://api.example",
            "file://localhost",
            "http://localhost.example",
            "https://user:private@cloud.example",
            "https://cloud.example/a/..",
            "https://cloud.example?private",
            "https://cloud.example/#private",
            "https://cloud.example:0",
            "https://cloud.example\\private",
        ] {
            assert!(!origin(bad).unwrap_err().contains("private"));
        }
    }

    const ID: &str = "c6e22695-e435-498a-b92e-3bd791aef413";

    async fn reply(req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
        let (head, body) = req.into_parts();
        assert_eq!(head.headers["x-apikit-client"], "desktop");
        assert!(!head.headers.contains_key("cookie"));
        let raw = body.collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice::<Value>(&raw).unwrap_or_default();
        let mut metadata = json!({"id": ID, "name":"项目", "role":"editor", "version":2});
        let mut response = Response::builder();
        let result = if head.uri.path() == "/api/pair/exchange" {
            assert!(!head.headers.contains_key("authorization"));
            assert_eq!(body, json!({"code":"c".repeat(24)}));
            json!({"user":{"username":"测试"},"token":"t".repeat(43)})
        } else {
            let auth = head.headers["authorization"].to_str().unwrap();
            match auth {
                "Bearer expired" => {
                    response = response.status(401);
                    json!({"error":"private"})
                }
                "Bearer redirect" => {
                    response = response.status(307).header("location", "/");
                    json!({"error":"private"})
                }
                _ => {
                    assert_eq!(auth, format!("Bearer {}", "t".repeat(43)));
                    match (head.method.as_str(), head.uri.path()) {
                        ("GET", "/api/projects") => json!({"projects":[metadata]}),
                        ("POST", "/api/projects") => {
                            assert!(body.get("version").is_none());
                            metadata["version"] = json!(1);
                            metadata["role"] = json!("owner");
                            metadata
                        }
                        ("POST", "/api/logout") => json!({"ok":true}),
                        ("PUT", path) if path == format!("/api/projects/{ID}") => {
                            if body["version"] != 1 {
                                response = response.status(409);
                            }
                            assert_eq!(body["project"]["name"], "项目");
                            metadata
                        }
                        ("GET", path) if path == format!("/api/projects/{ID}") => {
                            metadata["project"] = json!({"id":"local","name":"项目"});
                            metadata
                        }
                        ("GET", path) if path == format!("/api/projects/{ID}/delta") => {
                            assert!(raw.is_empty());
                            match head.uri.query() {
                                Some("base=1") => {
                                    response = response.status(404);
                                    json!({})
                                }
                                Some("base=2") => {
                                    metadata["version"] = json!(3);
                                    metadata["base"] = json!(2);
                                    metadata["delta"] = json!({"schema":1,"source":"invalid"});
                                    metadata
                                }
                                Some("base=3") => {
                                    response = response.status(403);
                                    json!({})
                                }
                                Some("base=4") => {
                                    metadata["version"] = json!(5);
                                    metadata["role"] = json!("runner");
                                    metadata["project"] = json!({"name":"项目"});
                                    metadata
                                }
                                _ => panic!("unexpected base"),
                            }
                        }
                        _ => panic!("unexpected method or path"),
                    }
                }
            }
        };
        Ok(response
            .body(Full::new(Bytes::from(result.to_string())))
            .unwrap())
    }

    #[tokio::test]
    async fn loopback_pair_list_pull_push_conflict_and_logout() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(
                    http1::Builder::new().serve_connection(TokioIo::new(socket), service_fn(reply)),
                );
            }
        });
        let token = client.pair(&"c".repeat(24)).await.unwrap().token;
        let items = client.list(&token).await.unwrap();
        assert_eq!(items[0].id, ID);
        let doc = client.pull(&token, ID).await.unwrap();
        assert_eq!(doc.project.id, "local");
        let base = Project {
            name: "项目".into(),
            ..Default::default()
        };
        for v in [1, 2] {
            let (copy, incremental) = client.pull_since(&token, ID, v, &base).await.unwrap();
            assert!(!incremental);
            assert_eq!(copy.project, doc.project);
        }
        assert!(client.pull_since(&token, ID, 3, &base).await.is_err());
        let (copy, incremental) = client.pull_since(&token, ID, 4, &base).await.unwrap();
        assert!(!incremental);
        assert_eq!(copy.item.version, 5);
        assert_eq!(copy.item.role, "runner");
        assert!(!copy.item.can_write());
        assert_eq!(copy.project, base);
        let first = client.push(&token, None, &doc.project).await.unwrap();
        assert_eq!((first.version, first.role.as_str()), (1, "owner"));
        assert_eq!(
            client
                .push(&token, Some((ID, 1)), &doc.project)
                .await
                .unwrap()
                .version,
            2
        );
        assert!(matches!(
            client.push(&token, Some((ID, 2)), &doc.project).await,
            Err(Error::Conflict)
        ));
        assert!(matches!(client.list("expired").await, Err(Error::Expired)));
        assert!(
            matches!(client.list("redirect").await,Err(Error::Other(s)) if s.contains("重定向") && !s.contains("private"))
        );
        client.logout(&token).await.unwrap();
        server.abort();
    }
}
