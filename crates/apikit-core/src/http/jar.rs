//! Per-session, in-memory cookies. Scope is deliberately narrower than a browser:
//! cookies never cross origins, even when a Domain attribute covers subdomains.
use reqwest::{
    Url,
    header::{HeaderMap, HeaderName, SET_COOKIE},
};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub struct Jar(Mutex<Vec<Cookie>>);

struct Cookie {
    origin: String,
    path: String,
    key: String,
    value: String,
    expiry: Option<SystemTime>,
}

impl Cookie {
    fn parse(url: &Url, header: &str, now: SystemTime) -> Option<Self> {
        if header.len() > 4096 {
            return None;
        }
        let mut parts = header.split(';').map(str::trim);
        let (name, value) = parts.next()?.split_once('=')?;
        if HeaderName::from_bytes(name.as_bytes()).is_err() {
            return None;
        }
        let mut secure = false;
        let mut domain = false;
        let mut path = None;
        let mut expiry = None;
        let mut age = None;
        for opt in parts {
            let (k, v) = opt.split_once('=').unwrap_or((opt, ""));
            match k.trim().to_ascii_lowercase().as_str() {
                "secure" => secure = true,
                "domain" => {
                    domain = true;
                    let host = url.host_str()?.to_ascii_lowercase();
                    let suffix = v.trim().trim_start_matches('.').to_ascii_lowercase();
                    if suffix.is_empty()
                        || (host != suffix && !host.ends_with(&format!(".{suffix}")))
                    {
                        return None;
                    }
                }
                "path" if v.starts_with('/') => path = Some(v),
                "expires" => expiry = httpdate::parse_http_date(v).ok(),
                "max-age" => age = v.parse::<i64>().ok(),
                _ => (),
            }
        }
        if (secure && url.scheme() != "https")
            || (name.starts_with("__Secure-") && !secure)
            || (name.starts_with("__Host-") && (!secure || domain || path != Some("/")))
        {
            return None;
        }
        if let Some(age) = age {
            expiry = now.checked_add(Duration::from_secs(age.clamp(0, 400 * 86400) as u64));
        }
        let dir = url
            .path()
            .rsplit_once('/')
            .map(|(p, _)| p)
            .filter(|p| !p.is_empty())
            .unwrap_or("/");
        Some(Self {
            origin: url.origin().ascii_serialization(),
            path: path.unwrap_or(dir).into(),
            key: name.into(),
            value: value.into(),
            expiry,
        })
    }
    fn expired(&self, now: SystemTime) -> bool {
        self.expiry.is_some_and(|exp| exp <= now)
    }
    fn matches(&self, origin: &str, path: &str) -> bool {
        origin == self.origin
            && path.strip_prefix(&self.path).is_some_and(|suffix| {
                suffix.is_empty() || suffix.starts_with('/') || self.path.ends_with('/')
            })
    }
}
impl Jar {
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    pub fn len(&self) -> usize {
        let now = SystemTime::now();
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|v| !v.expired(now))
            .count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub(super) fn update(&self, url: &Url, headers: &HeaderMap) {
        if !headers.contains_key(SET_COOKIE) {
            return;
        }
        let mut cookies = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = SystemTime::now();
        cookies.retain(|v| !v.expired(now));
        for header in headers.get_all(SET_COOKIE).iter().take(128) {
            let Some(c) = header
                .to_str()
                .ok()
                .and_then(|v| Cookie::parse(url, v, now))
            else {
                continue;
            };
            cookies.retain(|v| !(v.path == c.path && v.key == c.key && v.origin == c.origin));
            if !c.expired(now) {
                if cookies.len() >= 256 {
                    cookies.remove(0);
                }
                cookies.push(c);
            }
        }
    }
    pub(super) fn apply(&self, url: &Url, pairs: &mut Vec<String>) {
        let origin = url.origin().ascii_serialization();
        let mut cookies = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = SystemTime::now();
        cookies.retain(|v| !v.expired(now));
        let mut matches: Vec<_> = cookies
            .iter()
            .filter(|c| c.matches(&origin, url.path()))
            .collect();
        matches.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        let mut total = 0;
        for c in matches {
            if pairs
                .iter()
                .any(|s| s.split_once('=').is_some_and(|(k, _)| k.trim() == c.key))
            {
                continue;
            }
            total += c.key.len() + c.value.len() + 3;
            if total > 16 * 1024 {
                break;
            }
            pairs.push(format!("{}={}", c.key, c.value));
        }
    }
}
