//! Desktop-only preferences. The default HTTP and MCP clients are direct.
//! Only a desktop session can install a profile. Requests and imported projects
//! never supply PEM files or proxy URLs to the transport.
use reqwest::{Certificate, Client, Identity, Proxy, Url};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, RwLock},
};
use tokio::sync::OnceCell;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Direct,
    System,
    Custom,
}

/// Local settings store paths only. Validate and normalize *before* saving.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mode: Mode,
    pub endpoint: String,
    pub origin: String,
    pub ca: Option<PathBuf>,
    pub identity: Option<PathBuf>,
}

fn origin(input: &str, tls_only: bool) -> Result<String, String> {
    let message = if tls_only {
        "请输入 HTTPS 目标地址，仅包含协议、主机和可选端口"
    } else {
        "请输入 HTTP 或 HTTPS 代理地址，仅包含协议、主机和可选端口"
    };
    let raw = input.trim();
    // Reject credentials or path syntax even when the URL parser would
    // normalize it away (e.g. "/path/.."). Never include the input in errors.
    let (_, address) = raw.split_once("://").ok_or(message)?;
    let authority = address.strip_suffix('/').unwrap_or(address);
    if authority.is_empty()
        || authority.contains(['@', '/', '?', '#', '\\', '*', '%'])
        || authority.ends_with(':')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(message.into());
    }
    let url = Url::parse(raw).map_err(|_| message)?;
    if !(url.scheme() == "https" || !tls_only && url.scheme() == "http")
        || !url.has_host()
        || url.port() == Some(0)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(message.into());
    }
    Ok(url.origin().ascii_serialization())
}

impl Config {
    pub fn normalized(mut self) -> Result<Self, String> {
        if self.mode == Mode::Custom {
            self.endpoint = origin(&self.endpoint, false)?;
        } else {
            self.endpoint.clear();
        }
        if self.ca.is_some() || self.identity.is_some() {
            self.origin = origin(&self.origin, true)?;
        } else if !self.origin.trim().is_empty() {
            return Err("请选择 CA 或客户端证书，或清空目标地址".into());
        } else {
            self.origin.clear();
        }
        for path in self.ca.iter().chain(&self.identity) {
            if !path.is_absolute() || path.to_str().is_none() {
                return Err("请重新选择有效的本机 PEM 文件".into());
            }
        }
        Ok(self)
    }

    /// Validate certificate material when the user applies a change. A
    /// restored profile reads files lazily, only for its intended origin.
    pub fn validate(&self) -> Result<(), String> {
        let conf = self.clone().normalized()?;
        if !conf.origin.is_empty() {
            build(&conf, Route::Certificate)?;
        }
        if conf.mode == Mode::Custom {
            Proxy::all(&conf.endpoint).map_err(|_| "代理地址无效")?;
        }
        Ok(())
    }

    /// Swap entire pools so no old connections survive a preference change.
    /// Invalid restored settings block sending until the user corrects them.
    pub fn install(&self) {
        let next = self.clone().normalized().map(|config| {
            Arc::new(Pools {
                config,
                ..Pools::default()
            })
        });
        *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = next;
    }

    fn route(&self, url: &Url) -> Route {
        if !self.origin.is_empty() && self.origin == url.origin().ascii_serialization() {
            // The client contains a single-origin identity and trust bundle.
            // An HTTPS proxy must never see or benefit from these credentials.
            return Route::Certificate;
        }
        if self.mode == Mode::Direct || loopback(url) {
            Route::Direct
        } else {
            Route::Proxy
        }
    }
}

fn loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v| v.is_loopback())
        }
        Some(url::Host::Domain(host)) => {
            let domain = host.trim_end_matches('.');
            domain == "localhost" || domain.ends_with(".localhost")
        }
        None => false,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Route {
    Direct,
    Proxy,
    Certificate,
}

#[derive(Default)]
struct Pools {
    config: Config,
    clients: [OnceCell<Client>; 3],
}

static ACTIVE: LazyLock<RwLock<Result<Arc<Pools>, String>>> =
    LazyLock::new(|| RwLock::new(Ok(Arc::new(Pools::default()))));

pub(crate) async fn client(url: &Url) -> Result<Client, String> {
    let pools = ACTIVE.read().unwrap_or_else(|e| e.into_inner()).clone()?;
    let route = pools.config.route(url);
    pools.clients[route as usize]
        .get_or_try_init(|| async {
            let config = pools.config.clone();
            tokio::task::spawn_blocking(move || build(&config, route))
                .await
                .map_err(|_| "网络服务启动失败")?
        })
        .await
        .cloned()
}

fn pem(path: &Path) -> Result<Vec<u8>, String> {
    const MAX: u64 = 2 * 1024 * 1024;
    let message = "无法读取证书，请重新选择本机 PEM 文件";
    let metadata = std::fs::metadata(path).map_err(|_| message)?;
    if !metadata.is_file() || !(1..=MAX).contains(&metadata.len()) {
        return Err("请选择不超过 2 MiB 的非空 PEM 文件".into());
    }
    let mut buf = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX + 1).read_to_end(&mut buf))
        .map_err(|_| message)?;
    if buf.len() as u64 > MAX {
        return Err(message.into());
    }
    Ok(buf)
}

fn build(conf: &Config, route: Route) -> Result<Client, String> {
    let mut builder = crate::http::client_builder();
    match route {
        Route::Direct => builder = builder.no_proxy(),
        Route::Proxy if conf.mode == Mode::Custom => {
            builder = builder.proxy(Proxy::all(&conf.endpoint).map_err(|_| "代理地址无效")?);
        }
        Route::Proxy => {} // reqwest resolves environment/system settings.
        Route::Certificate => {
            builder = builder.no_proxy().https_only(true);
            if let Some(path) = &conf.ca {
                let roots = Certificate::from_pem_bundle(&pem(path)?)
                    .map_err(|_| "无法读取 CA 证书，请检查 PEM 文件")?;
                if roots.is_empty() {
                    return Err("未找到 CA 证书，请检查 PEM 文件".into());
                }
                for cert in roots {
                    builder = builder.add_root_certificate(cert);
                }
            }
            if let Some(path) = &conf.identity {
                let identity = Identity::from_pem(&pem(path)?)
                    .map_err(|_| "客户端 PEM 需要包含证书链和对应的未加密私钥")?;
                builder = builder.identity(identity);
            }
        }
    }
    builder
        .build()
        .map_err(|_| "网络服务初始化失败，请检查代理与证书设置".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_origin_is_saved() {
        let mut conf = Config {
            mode: Mode::Custom,
            endpoint: " HTTPS://Proxy.Example:443/ ".into(),
            ..Default::default()
        };
        assert_eq!(
            conf.clone().normalized().unwrap().endpoint,
            "https://proxy.example"
        );
        for endpoint in [
            "https://name:value@proxy.example",
            "http://proxy.example/key/..",
            "http://proxy.example:80?token=value",
            "http://proxy.example#id",
            "http://proxy.example:0",
            "socks5://localhost:80",
            "http://*.example",
            "https://proxy\\other",
        ] {
            conf.endpoint = endpoint.into();
            assert!(conf.clone().normalized().is_err());
        }
        conf.mode = Mode::System;
        assert_eq!(conf.normalized().unwrap().endpoint, "");
    }

    #[test]
    fn certificate_scope_and_proxy_exclusions_are_disjoint() {
        let mut conf = Config {
            mode: Mode::System,
            origin: "https://api.example".into(),
            ..Default::default()
        };
        let route = |conf: &Config, raw| conf.route(&Url::parse(raw).unwrap());
        assert_eq!(
            route(&conf, "https://api.example:443/items"),
            Route::Certificate
        );
        for url in [
            "https://api.example:9443/",
            "http://api.example",
            "https://other.api.example",
            "https://api.example.example",
            "https://localhost.example",
        ] {
            assert_eq!(route(&conf, url), Route::Proxy);
        }
        for url in [
            "https://localhost.:443",
            "https://service.localhost",
            "http://127.0.0.1:8080",
            "http://127.5.8.9",
            "http://[::1]:80",
            "http://[::ffff:127.0.0.1]",
        ] {
            assert_eq!(route(&conf, url), Route::Direct);
        }
        conf.mode = Mode::Direct;
        assert_eq!(route(&conf, "https://service.example"), Route::Direct);
    }

    #[test]
    fn rejects_invalid_identity_and_empty_roots_before_sending() {
        let fake = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(fake.path(), b"invalid material").unwrap();
        let mut conf = Config {
            origin: "http://shop.example".into(),
            identity: Some(fake.path().to_owned()),
            ..Default::default()
        };
        assert!(conf.clone().normalized().is_err());
        conf.origin = "https://shop.example".into();
        assert!(conf.validate().is_err());
        conf.ca = conf.identity.take();
        assert!(conf.validate().is_err());
    }

    #[tokio::test]
    async fn local_proxy_receives_the_absolute_request_target() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let conf = Config {
            mode: Mode::Custom,
            endpoint: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let target = Url::parse("http://sample.invalid/items/42?format=json").unwrap();
        let route = conf.route(&target);
        assert_eq!(route, Route::Proxy);
        let pool = build(&conf, route).unwrap();
        let serve = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut conn = BufReader::new(stream);
            let mut line = String::new();
            conn.read_line(&mut line).await.unwrap();
            assert_eq!(
                line,
                "GET http://sample.invalid/items/42?format=json HTTP/1.1\r\n"
            );
            while line != "\r\n" {
                line.clear();
                assert!(conn.read_line(&mut line).await.unwrap() > 0);
            }
            conn.get_mut()
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        });
        let response = pool
            .get(target)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 204);
        serve.await.unwrap();
    }
}
