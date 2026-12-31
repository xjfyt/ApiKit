//! Resolve a request against a fixed set of templates, preferring the route
//! with the most literal segments. Equal-specificity overlaps are ambiguous.
use super::{Bytes, Rejection, Route};
use std::{borrow::Cow, cmp::Reverse};

pub(super) fn supported(method: &str) -> bool {
    matches!(
        method,
        "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS"
    )
}

pub(super) struct Entry {
    pub id: String,
    pub path: String,
    pub body: Bytes,
    pub status: u16,
    pub delay_ms: u64,
    method: String,
    pattern: Pattern,
}

pub(super) struct Pattern {
    fixed: usize,
    // A missing literal matches exactly one non-empty path segment.
    parts: Vec<Option<String>>,
}

fn literal(raw: &str) -> Option<Cow<'_, str>> {
    let decoded = if raw.contains('%') {
        let mut bytes = Vec::with_capacity(raw.len());
        let mut chars = raw.bytes();
        while let Some(b) = chars.next() {
            bytes.push(if b == b'%' {
                let high = (chars.next()? as char).to_digit(16)?;
                let low = (chars.next()? as char).to_digit(16)?;
                (high * 16 + low) as u8
            } else {
                b
            });
        }
        Cow::Owned(String::from_utf8(bytes).ok()?)
    } else {
        Cow::Borrowed(raw)
    };
    if matches!(decoded.as_ref(), "." | "..")
        || decoded.contains(['/', '\\'])
        || decoded.contains(char::is_control)
    {
        return None;
    }
    Some(decoded)
}

fn segment(raw: &str) -> Result<Option<String>, String> {
    let placeholder = raw
        .strip_prefix(':')
        .or_else(|| raw.strip_prefix("{{")?.strip_suffix("}}"))
        .or_else(|| raw.strip_prefix('{')?.strip_suffix('}'));
    if let Some(name) = placeholder {
        if name.is_empty() || name.len() > 256 || name.contains(['{', '}', ':']) {
            return Err("路径变量名无效".into());
        }
        return Ok(None);
    }
    if raw.contains(['{', '}']) {
        return Err("路径变量需独占一段".into());
    }
    literal(raw)
        .map(|part| Some(part.into_owned()))
        .ok_or_else(|| "路径编码无效".into())
}

impl Pattern {
    pub(super) fn parse(path: &str) -> Result<Self, String> {
        if !path.starts_with('/')
            || path.len() > 2048
            || path.contains("//")
            || path.contains(['?', '#', '\\', '@'])
            || path.contains(char::is_whitespace)
            || path.contains(char::is_control)
        {
            return Err("路径须从 / 开始，最多 2,048 字节，不含查询或片段".into());
        }
        let parts = path[1..]
            .split('/')
            .map(segment)
            .collect::<Result<Vec<_>, _>>()?;
        let fixed = parts.iter().filter(|s| s.is_some()).count();
        Ok(Self { fixed, parts })
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.fixed == other.fixed
            && self.parts.len() == other.parts.len()
            && self
                .parts
                .iter()
                .zip(&other.parts)
                .all(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => a == b,
                    (None, Some(s)) | (Some(s), None) => !s.is_empty(),
                    (None, None) => true,
                })
    }

    fn matches(&self, path: &[Cow<'_, str>]) -> bool {
        self.parts.len() == path.len()
            && self.parts.iter().zip(path).all(|(part, s)| match part {
                Some(value) => value == s,
                None => !s.is_empty(),
            })
    }
}

pub(super) fn patterns(routes: &[Route]) -> Result<Vec<Pattern>, String> {
    if routes.is_empty() || routes.len() > 128 {
        return Err("请选择 1 至 128 个接口".into());
    }
    let mut patterns = Vec::with_capacity(routes.len());
    let mut total = 0;
    for (i, route) in routes.iter().enumerate() {
        if !supported(&route.method) {
            return Err("不支持此请求方法".into());
        }
        if !(200..=599).contains(&route.status) || route.delay_ms > 10_000 {
            return Err("状态码应为 200 至 599，延迟最多 10,000 ms".into());
        }
        if route.body.len() > 256 * 1024 {
            return Err("单个响应示例最多 256 KiB".into());
        }
        total += route.body.len();
        if total > 4 * 1024 * 1024 {
            return Err("响应示例合计最多 4 MiB".into());
        }
        let empty = matches!(route.status, 204 | 205 | 304) || route.method == "HEAD";
        if !empty && serde_json::from_str::<&serde_json::value::RawValue>(&route.body).is_err() {
            return Err(format!("第 {} 条响应需为有效 JSON", i + 1));
        }
        let pattern = Pattern::parse(&route.path)?;
        for (j, earlier) in patterns.iter().enumerate() {
            if routes[j].method == route.method && pattern.overlaps(earlier) {
                return Err(format!(
                    "第 {}、{} 条路由冲突，请调整方法或路径",
                    j + 1,
                    i + 1
                ));
            }
        }
        patterns.push(pattern);
    }
    Ok(patterns)
}

pub(super) struct Table(Vec<Entry>);

impl Table {
    pub fn new(routes: Vec<Route>) -> Result<Self, String> {
        let mut entries = patterns(&routes)?
            .into_iter()
            .zip(routes)
            .map(|(pattern, r)| Entry {
                id: r.id,
                method: r.method,
                path: r.path,
                status: r.status,
                delay_ms: r.delay_ms,
                body: Bytes::from(r.body),
                pattern,
            })
            .collect::<Vec<_>>();
        entries.sort_unstable_by_key(|e| Reverse(e.pattern.fixed));
        Ok(Self(entries))
    }

    /// Filling every parameter with the same number means each higher-priority
    /// route can shadow at most one candidate, so this search is bounded.
    pub fn sample_path(&self, route: &Route) -> String {
        let mut path = String::with_capacity(route.path.len());
        for i in 1..=self.0.len() {
            let value = i.to_string();
            path.clear();
            for part in route.path.split('/').skip(1) {
                path.push('/');
                path.push_str(if part.starts_with([':', '{']) {
                    &value
                } else {
                    part
                });
            }
            if self
                .find(&route.method, &path)
                .is_ok_and(|hit| hit.path == route.path)
            {
                break;
            }
        }
        path
    }

    pub fn find(&self, method: &str, raw: &str) -> Result<&Entry, Rejection> {
        if raw.len() > 8192 {
            return Err(Rejection::new(414, br#"{"error":"path too long"}"#));
        }
        let Some(parts) = raw
            .strip_prefix('/')
            .and_then(|p| p.split('/').map(literal).collect::<Option<Vec<_>>>())
        else {
            return Err(Rejection::new(400, br#"{"error":"invalid path"}"#));
        };
        let mut allowed = Vec::new();
        for entry in &self.0 {
            if entry.pattern.matches(&parts) {
                if entry.method == method {
                    return Ok(entry);
                }
                let name = entry.method.as_str();
                if !allowed.contains(&name) {
                    allowed.push(name);
                }
            }
        }
        if allowed.is_empty() {
            Err(Rejection::new(404, br#"{"error":"no matching route"}"#))
        } else {
            allowed.sort_unstable();
            Err(Rejection {
                status: 405,
                body: br#"{"error":"method not allowed"}"#,
                allow: Some(allowed.join(", ")),
            })
        }
    }
}
