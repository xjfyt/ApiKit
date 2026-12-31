//! A transport for one approved URL. No desktop proxy, cookie jar or client identity.
use apikit_core::cloud::public_host::{eligible_domain, public};
use reqwest::{
    Client,
    dns::{Addrs, Name, Resolve, Resolving},
};
use std::{
    collections::BTreeSet,
    net::SocketAddr,
    time::{Duration, Instant},
};
use tokio::{net::lookup_host, time::timeout};
use url::{Host, Url};

const CONFIG_ERROR: &str =
    "APIKIT_ONLINE_ORIGINS 需要逗号分隔的公网 HTTP(S) 来源，仅填写协议、主机和可选端口";
const DENIED: &str = "仅可访问服务端允许的公网 HTTP(S) 来源";
const DNS_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct Destinations(BTreeSet<String>);

impl Destinations {
    pub(super) fn parse(value: &str) -> Result<Self, String> {
        let mut origins = BTreeSet::new();
        if !value.trim().is_empty() {
            for entry in value.split(',').map(str::trim) {
                // Reject paths before URL parsing can normalize e.g. /api/.. to /.
                let (_, raw) = entry.split_once("://").ok_or(CONFIG_ERROR)?;
                let authority = raw.strip_suffix('/').unwrap_or(raw);
                if authority.is_empty()
                    || authority.contains(['/', '\\', '?', '#', '@', '%', '*'])
                    || authority.ends_with(':')
                    || entry.chars().any(|c| c.is_control() || c.is_whitespace())
                {
                    return Err(CONFIG_ERROR.into());
                }
                let url = Url::parse(entry).map_err(|_| CONFIG_ERROR)?;
                validate(&url).map_err(|_| CONFIG_ERROR)?;
                origins.insert(url.origin().ascii_serialization());
            }
        }
        Ok(Self(origins))
    }

    pub(super) fn allowed_origins(&self) -> Vec<String> {
        self.0.iter().cloned().collect()
    }

    pub(super) fn check(&self, url: &Url) -> Result<(), String> {
        validate(url)?;
        if self.0.is_empty() {
            return Err("网页端调试尚未启用，请联系管理员设置 APIKIT_ONLINE_ORIGINS".into());
        }
        if !self.0.contains(&url.origin().ascii_serialization()) {
            return Err(DENIED.into());
        }
        Ok(())
    }

    /// The caller sends only the original URL, preserving its authority and TLS name.
    pub(super) async fn client(&self, url: &Url) -> Result<(Client, Option<u64>), String> {
        self.check(url)?;
        let port = url.port_or_known_default().ok_or(DENIED)?;
        let (pinned, dns_ms) = match url.host().ok_or(DENIED)? {
            Host::Domain(host) => {
                let start = Instant::now();
                // An absolute name avoids resolving relative to the server's search domains.
                let result = timeout(DNS_TIMEOUT, lookup_host((format!("{host}."), port)))
                    .await
                    .map_err(|_| "公网域名解析超时")?
                    .map_err(|_| "无法解析公网域名")?;
                let pinned = Pinned::checked(host, result)?;
                (pinned, Some(start.elapsed().as_millis() as u64))
            }
            // Hyper connects directly to literal IP addresses, validated by check().
            _ => (Pinned::default(), None),
        };
        let client = apikit_core::http::measured_client_builder()
            .use_rustls_tls()
            .dns_resolver2(pinned)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(0)
            .build()
            .map_err(|_| "无法初始化网页端请求客户端")?;
        Ok((client, dns_ms))
    }
}

fn validate(url: &Url) -> Result<(), &'static str> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Err(DENIED);
    }
    match url.host() {
        Some(Host::Ipv4(ip)) if public(ip.into()) => Ok(()),
        Some(Host::Ipv6(ip)) if public(ip.into()) => Ok(()),
        Some(Host::Domain(host)) if eligible_domain(host) => Ok(()),
        _ => Err(DENIED),
    }
}

/// A single lookup, with no system DNS fallback for other hostnames.
#[derive(Default)]
struct Pinned {
    host: String,
    addresses: Vec<SocketAddr>,
}

impl Pinned {
    fn checked(host: &str, addresses: impl Iterator<Item = SocketAddr>) -> Result<Self, String> {
        let addresses: Vec<_> = addresses.take(33).collect();
        if !(1..=32).contains(&addresses.len()) || addresses.iter().any(|a| !public(a.ip())) {
            return Err(DENIED.into());
        }
        Ok(Self {
            host: host.into(),
            addresses,
        })
    }
}

impl Resolve for Pinned {
    fn resolve(&self, name: Name) -> Resolving {
        if name.as_str() != self.host || self.addresses.is_empty() {
            return Box::pin(async { Err(DENIED.into()) });
        }
        let addresses: Addrs = Box::new(self.addresses.clone().into_iter());
        Box::pin(async move { Ok(addresses) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_is_strict_and_atomic() {
        for invalid in [
            "ftp://example.com",
            "https:example.com",
            "https:///example.com",
            "https://example.com/api/..",
            "https://example.com?",
            "https://example.com#",
            "https://user@example.com",
            "https://*.example.com",
            "https://example.com:0",
            "http://localhost",
            "https://api.local",
            "https://app.internal",
            "https://example.com.",
            "http://127.0.0.1",
            "http://[::1]",
            "",
        ] {
            assert!(
                Destinations::parse(&format!("https://api.example.com,{invalid}")).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn matches_normalized_origin_only() {
        let allowed = Destinations::parse(
            "HTTPS://Api.Example.com:443/, http://example.com:8080, https://api.example.com",
        )
        .unwrap();
        assert_eq!(
            allowed.allowed_origins(),
            ["http://example.com:8080", "https://api.example.com"]
        );
        let url = Url::parse("https://api.example.com/v1?q=1").unwrap();
        assert!(Destinations::parse("").unwrap().check(&url).is_err());
        allowed.check(&url).unwrap();
        allowed
            .check(&Url::parse("http://example.com:8080/").unwrap())
            .unwrap();
        for rejected in [
            "http://api.example.com",
            "https://api.example.com:444",
            "https://other.api.example.com",
            "https://api.example.com.example.org",
            "https://user@api.example.com",
            "blob:https://api.example.com/id",
            "http://example.com",
            "file:///tmp/example",
        ] {
            assert!(
                allowed.check(&Url::parse(rejected).unwrap()).is_err(),
                "{rejected}"
            );
        }
    }

    #[tokio::test]
    async fn client_refuses_non_public_and_unlisted_targets() {
        let allowed = Destinations::parse("https://api.example.com").unwrap();
        for address in [
            "https://[::1]/",
            "https://172.32.1.2/",
            "https://127.0.0.1/",
        ] {
            assert!(allowed.client(&Url::parse(address).unwrap()).await.is_err());
        }
    }

    #[tokio::test]
    async fn pinned_lookup_is_all_or_nothing_and_never_falls_back() {
        let host = "api.example.com";
        let approved = [
            "172.32.1.2:443".parse().unwrap(),
            "[2606:1234::1]:443".parse().unwrap(),
        ];
        let local = "10.1.2.3:443".parse().unwrap();
        assert!(Pinned::checked(host, std::iter::empty()).is_err());
        assert!(Pinned::checked(host, [approved[0], local].into_iter()).is_err());
        assert!(Pinned::checked(host, std::iter::repeat_n(approved[0], 33)).is_err());
        let pinned = Pinned::checked(host, approved.into_iter()).unwrap();
        let actual: Vec<_> = pinned
            .resolve(host.parse().unwrap())
            .await
            .unwrap()
            .collect();
        assert_eq!(actual, approved);
        assert!(
            pinned
                .resolve("other.example.com".parse().unwrap())
                .await
                .is_err()
        );
    }
}
