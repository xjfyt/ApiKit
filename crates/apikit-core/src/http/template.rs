//! Pure expansion with different escaping rules for each field type.
use super::query::encode;
use crate::{Request, Vars, store::PRIVATE};
use reqwest::Url;
use serde_json::Value;

const MAX_EXPANDED: usize = 16 * 1024 * 1024;
const MAX_TOKENS: usize = 16384;
const MISSING_PRIVATE: &str = "私密值待重新填写，请检查鉴权、参数或环境变量";

pub(super) fn checked(s: &str) -> Result<(), String> {
    if s.contains(PRIVATE) {
        Err(MISSING_PRIVATE.into())
    } else if s.len() > MAX_EXPANDED {
        Err("请求字段超过 16 MiB，建议使用文件上传".into())
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Plain,
    Url,
    Json,
}

fn visit_json_literal(text: &str, in_string: &mut bool) {
    let mut escaped = false;
    for b in text.bytes() {
        if escaped {
            escaped = false;
        } else if b == b'\\' && *in_string {
            escaped = true;
        } else if b == b'"' {
            *in_string = !*in_string;
        }
    }
}

fn render_url(out: &mut String, v: &str, rest: &str) -> Result<(), String> {
    if out.is_empty() {
        // The leading variable usually holds a base URL, including a path prefix.
        if v.ends_with('/') && rest.starts_with('/') {
            out.push_str(&v[..v.len() - 1]);
        } else {
            out.push_str(v);
        }
    } else if out
        .split_once("://")
        .is_some_and(|(_, s)| !s.contains(['/', '?', '#']))
    {
        if v.contains(['/', '?', '#', '@', '\\']) {
            return Err("主机变量不能含路径或认证信息".into());
        }
        out.push_str(v);
    } else {
        if !out.contains(['?', '#']) && (v == "." || v == "..") {
            return Err("不能将点路径作为地址变量".into());
        }
        out.push_str(&encode(v));
    }
    Ok(())
}

struct Expansion<'a> {
    vars: &'a Vars,
    stack: Vec<String>,
    tokens: usize,
    expanded: usize,
}
impl<'a> Expansion<'a> {
    fn new(vars: &'a Vars) -> Self {
        Self {
            vars,
            stack: vec![],
            tokens: 0,
            expanded: 0,
        }
    }

    fn interpolate(&mut self, text: &str, kind: Kind) -> Result<String, String> {
        checked(text)?;
        let mut output = String::with_capacity(text.len());
        let mut quoted = false;
        let mut cursor = text;
        while let Some((literal, rest)) = cursor.split_once("{{") {
            self.tokens += 1;
            if self.tokens > MAX_TOKENS || self.stack.len() >= 24 {
                return Err("变量展开次数或嵌套深度超限".into());
            }
            let (key, tail) = rest.split_once("}}").ok_or("变量缺少结束标记 }}")?;
            let key = key.trim();
            if key == "__APIKIT_PRIVATE__" {
                return Err(MISSING_PRIVATE.into());
            }
            if key.is_empty() || key.contains(['{', '}', '\n', '\r']) || key.len() > 256 {
                return Err("变量名为空或格式错误".into());
            }
            if self.stack.iter().any(|x| x == key) {
                return Err(format!("变量循环引用：{key}"));
            }
            let raw = self
                .vars
                .get(key)
                .ok_or_else(|| format!("未定义变量：{key}"))?;
            self.stack.push(key.to_owned());
            let val = self.interpolate(raw, Kind::Plain)?;
            self.stack.pop();
            self.expanded = self.expanded.saturating_add(val.len());
            if self.expanded > MAX_EXPANDED {
                return Err("变量展开结果过大".into());
            }
            output.push_str(literal);
            match kind {
                Kind::Plain => output.push_str(&val),
                Kind::Url => render_url(&mut output, &val, tail)?,
                Kind::Json => {
                    visit_json_literal(literal, &mut quoted);
                    if quoted {
                        let serialized = Value::String(val).to_string();
                        output.push_str(&serialized[1..serialized.len() - 1]);
                    } else if serde_json::from_str::<Value>(&val).is_ok() {
                        output.push_str(&val);
                    } else {
                        output.push_str(&Value::String(val).to_string());
                    }
                }
            }
            cursor = tail;
        }
        output.push_str(cursor);
        checked(&output)?;
        Ok(output)
    }
}

/// Resolve variable references without invoking a shell or reading the process environment.
pub fn resolve(text: &str, vars: &Vars) -> Result<String, String> {
    Expansion::new(vars).interpolate(text, Kind::Plain)
}

/// Evaluate pre-request assignments sequentially, local to a single step.
pub(crate) fn prepare(req: &Request, vars: &Vars) -> Result<Vars, String> {
    let mut result = vars.clone();
    let mut total = 0;
    for row in req
        .pre
        .iter()
        .filter(|r| r.enabled && !r.key.trim().is_empty())
    {
        let value = resolve(&row.value, &result)?;
        total += value.len();
        if total > MAX_EXPANDED {
            return Err("前置变量总大小超过 16 MiB".into());
        }
        result.insert(row.key.trim().to_string(), value);
    }
    Ok(result)
}

pub(crate) fn url(text: &str, vars: &Vars) -> Result<Url, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("请输入请求地址".into());
    }
    if text.len() > 65536 {
        return Err("请求地址超过 64 KiB".into());
    }
    let expanded = Expansion::new(vars).interpolate(text, Kind::Url)?;
    let absolute = if expanded.starts_with('/') && !expanded.starts_with("//") {
        let base = vars
            .get("baseUrl")
            .ok_or("相对路径需要在环境中设置 baseUrl")?;
        format!("{}{expanded}", resolve(base, vars)?.trim_end_matches('/'))
    } else {
        expanded
    };
    if absolute.len() > 65536 || absolute.chars().any(char::is_control) {
        return Err("请求地址过长或含控制字符".into());
    }
    let mut url = Url::parse(&absolute).map_err(|_| "请求地址无效，请输入完整的 HTTP(S) 地址")?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err("仅支持 http:// 与 https:// 地址".into());
    }
    if url.password().is_some() || !url.username().is_empty() {
        return Err("请将地址内的凭据移至 Auth 中".into());
    }
    url.set_fragment(None);
    Ok(url)
}
pub(super) fn json(text: &str, vars: &Vars) -> Result<String, String> {
    let out = Expansion::new(vars).interpolate(text, Kind::Json)?;
    serde_json::from_str::<serde::de::IgnoredAny>(&out)
        .map_err(|err| format!("JSON 格式错误，第 {} 行第 {} 列", err.line(), err.column()))?;
    Ok(out)
}
