//! Convert a single static curl invocation to a draft and back.
//!
//! No subprocesses, config files, glob expansion, stdin or eager file reads.
//! File references become empty slots that must be bound by the user.
mod lex;
mod output;
#[cfg(test)]
mod tests;

use crate::{Request, Row, store};
use lex::{Word, error};
pub use output::{export, export_with_models};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::header::{HeaderName, HeaderValue};

const FORM: &str = "application/x-www-form-urlencoded";
const JSON: &str = "application/json";
const FILE_WARNING: &str = "文件引用已清空。请在 Body 里重新选择附件，确认之前不会读取文件。";

/// Parse the command without executing it. Use [parse_with_warnings] for a UI preview.
pub fn parse(input: &str) -> Result<Request, String> {
    parse_with_warnings(input).map(|(r, _)| r)
}

/// Returns the unsent draft and notices about settings requiring review.
pub fn parse_with_warnings(input: &str) -> Result<(Request, Vec<String>), String> {
    let words = lex::split(input)?;
    let templates = words.iter().any(|word| word.text.contains("{{"));
    let mut words = words.into_iter();
    let executable = words.next().ok_or("请粘贴完整的 cURL 命令")?;
    if !matches!(
        executable.text.as_str(),
        "curl" | "curl.exe" | "/usr/bin/curl" | "/usr/local/bin/curl" | "/opt/homebrew/bin/curl"
    ) {
        return Err("命令必须以 curl 开头".into());
    }
    let mut parser = Parser {
        req: Request::new(),
        ..Default::default()
    };
    if templates {
        parser.warn("请求中包含模板。发送前请检查将替换的变量及目标主机。");
    }
    let mut end = false;
    while let Some(Word { text, offset }) = words.next() {
        if !end && text == "--" {
            end = true;
            continue;
        }
        if end || !text.starts_with('-') {
            parser.url(text, offset)?;
            continue;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, inline) = long
                .split_once('=')
                .map_or((long, None), |(n, v)| (n, Some(v)));
            if parser.flag(name, offset)? {
                if inline.is_some() {
                    return Err(error(offset, "此选项不接收参数"));
                }
            } else {
                if !takes_value(name) {
                    return Err(unknown(name, offset));
                }
                let val = match inline {
                    Some(s) => s.to_owned(),
                    None => next_arg(&mut words, offset)?,
                };
                parser.value(name, val, offset)?;
            }
            continue;
        }
        if text == "-" {
            return Err(error(offset, "不从标准输入读取数据"));
        }
        for (i, c) in text.char_indices().skip(1) {
            let name = match c {
                'X' => "request",
                'H' => "header",
                'b' => "cookie",
                'u' => "user",
                'L' => "location",
                'd' => "data",
                'F' => "form",
                'A' => "user-agent",
                'e' => "referer",
                'G' => "get",
                'I' => "head",
                'k' => "insecure",
                'g' => "globoff",
                'm' => "max-time",
                's' => "silent",
                'S' => "show-error",
                'i' => "include",
                'v' => "verbose",
                'K' => "config",
                _ => return Err(unknown(&c.to_string(), offset + i)),
            };
            if !parser.flag(name, offset + i)? {
                let suffix = &text[i + 1..]; // All supported short options are ASCII.
                let val = if suffix.is_empty() {
                    next_arg(&mut words, offset + i)?
                } else {
                    suffix.to_owned()
                };
                parser.value(name, val, offset + i)?;
                break;
            }
        }
    }
    parser.finish()
}

fn next_arg(it: &mut impl Iterator<Item = Word>, at: usize) -> Result<String, String> {
    it.next()
        .map(|w| w.text)
        .ok_or_else(|| error(at, "选项缺少参数"))
}

fn unknown(name: &str, at: usize) -> String {
    let name = if name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        if name.len() == 1 {
            format!("-{name}")
        } else {
            format!("--{name}")
        }
    } else {
        String::new()
    };
    error(at, &format!("不支持的选项 {name}，请检查后移除"))
}

fn takes_value(key: &str) -> bool {
    matches!(
        key,
        "url"
            | "request"
            | "header"
            | "cookie"
            | "user"
            | "user-agent"
            | "referer"
            | "max-time"
            | "data"
            | "data-ascii"
            | "data-raw"
            | "data-binary"
            | "data-urlencode"
            | "json"
            | "form"
            | "form-string"
    )
}

#[derive(Default)]
struct Parser {
    req: Request,
    warnings: Vec<String>,
    data: Option<String>,
    method: Option<String>,
    get: bool,
    head: bool,
    json: bool,
    compressed: bool,
    file: bool,
}

impl Parser {
    fn warn(&mut self, msg: &str) {
        if !self.warnings.iter().any(|w| w == msg) {
            self.warnings.push(msg.into())
        }
    }

    fn flag(&mut self, name: &str, at: usize) -> Result<bool, String> {
        match name {
            "get" => self.get = true,
            "head" => self.head = true,
            "location" => self.req.follow = true,
            "compressed" => self.compressed = true,
            "globoff" | "basic" => {}
            "insecure" => self.warn("忽略 -k。ApiKit 会继续验证 HTTPS 证书。"),
            "silent" | "show-error" | "include" | "show-headers" | "verbose" | "no-buffer"
            | "progress-bar" | "no-progress-meter" => {
                self.warn("命令行输出选项不影响请求，已忽略。")
            }
            "next" => return Err(error(at, "请每次只导入一个请求，不能使用 --next")),
            "config" => return Err(error(at, "不读取外部配置文件")),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn url(&mut self, url: String, at: usize) -> Result<(), String> {
        if !self.req.url.is_empty() {
            return Err(error(at, "仅支持一个 URL，请将含空格的参数放在引号中"));
        }
        if url.is_empty() || url.chars().any(char::is_control) || url.contains('\\') {
            return Err(error(at, "URL 为空或包含无效字符"));
        }
        // A request template can have a base address supplied by an ApiKit environment.
        if url.starts_with("{{") {
            if !url.contains("}}") {
                return Err(error(at, "前缀变量没有闭合"));
            }
        } else {
            let parsed =
                url::Url::parse(&url).map_err(|_| error(at, "请输入完整的 HTTP 或 HTTPS 地址"))?;
            if !matches!(parsed.scheme(), "http" | "https")
                || parsed.host().is_none()
                || !url
                    .to_ascii_lowercase()
                    .starts_with(&format!("{}://", parsed.scheme()))
            {
                return Err(error(at, "仅支持完整的 HTTP 或 HTTPS 地址"));
            }
            if !parsed.username().is_empty() || parsed.password().is_some() {
                return Err(error(at, "请把地址中的身份信息移至 -u 或 Auth 面板"));
            }
        }
        self.req.url = url;
        Ok(())
    }

    fn value(&mut self, name: &str, val: String, at: usize) -> Result<(), String> {
        match name {
            "url" => self.url(val, at)?,
            "request" => {
                let method = val.to_ascii_uppercase();
                if !matches!(
                    method.as_str(),
                    "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
                ) {
                    return Err(error(at, "不支持此请求方法"));
                }
                if self.method.replace(method).is_some() {
                    self.warn("重复指定了请求方法，使用最后一个 -X。");
                }
            }
            "max-time" => {
                let seconds = val
                    .parse::<f64>()
                    .map_err(|_| error(at, "超时时间应为正数（秒）"))?;
                if !(0.001..=86400.).contains(&seconds) {
                    return Err(error(at, "超时范围为 0.001 到 86400 秒"));
                }
                self.req.timeout_ms = (seconds * 1000.).round() as u64;
            }
            "header" => {
                if val.starts_with('@') {
                    return Err(error(at, "不支持从文件导入请求头，请粘贴请求头原文"));
                }
                let (key, value) = if let Some((k, v)) = val.split_once(':') {
                    if v.trim_matches([' ', '\t']).is_empty() {
                        return Err(error(at, "不能模拟删除默认头，发送空值请使用 -H '名称;'"));
                    }
                    (k, v.trim_start_matches([' ', '\t']))
                } else if let Some(k) = val.strip_suffix(';') {
                    (k, "")
                } else {
                    return Err(error(at, "请求头需要 名称: 值"));
                };
                self.header(key, value, at)?;
            }
            "cookie" => {
                if val.is_empty() || !val.contains('=') {
                    return Err(error(at, "Cookie 仅支持显式的 名称=值，不读取文件"));
                }
                for pair in val.split(';').map(str::trim).filter(|p| !p.is_empty()) {
                    if self.req.cookies.len() >= 1024 {
                        return Err(error(at, "Cookie 数量超限"));
                    }
                    let (key, v) = pair
                        .split_once('=')
                        .ok_or_else(|| error(at, "Cookie 格式应为 名称=值"))?;
                    let key = key.trim();
                    if !valid_header(key, v) {
                        return Err(error(at, "不合法的 Cookie 名称或值"));
                    }
                    let mut row = Row::new(key, v);
                    row.secret = true;
                    self.req.cookies.push(row);
                }
            }
            "user" => {
                let (user, password) = val
                    .split_once(':')
                    .ok_or_else(|| error(at, "-u 需要 用户名:密码，不会请求交互输入"))?;
                self.req.auth_kind = "basic".into();
                self.req.auth_key = user.to_owned();
                self.req.auth_value = password.to_owned();
            }
            "user-agent" => self.header("User-Agent", &val, at)?,
            "referer" => {
                if val.ends_with(";auto") {
                    return Err(error(at, "不支持自动生成 Referer"));
                }
                self.header("Referer", &val, at)?
            }
            "form" | "form-string" => self.form(&val, name == "form-string", at)?,
            _ => self.data(name, val, at)?,
        }
        Ok(())
    }

    fn header(&mut self, key: &str, value: &str, at: usize) -> Result<(), String> {
        if !valid_header(key, value) {
            return Err(error(at, "请求头名称或值无效，请检查换行与控制字符"));
        }
        if matches!(
            key.to_ascii_lowercase().as_str(),
            "content-length" | "transfer-encoding" | "host"
        ) {
            self.warn("Host、传输编码和正文长度由 HTTP 客户端确定。");
            return Ok(());
        }
        let mut row = Row::new(key, value);
        if key.eq_ignore_ascii_case("accept-encoding") && !value.is_empty() {
            // Chromium may advertise zstd even when the local client cannot decode it.
            let supported = value
                .split(',')
                .map(str::trim)
                .filter(|s| {
                    let codec = s
                        .split(';')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase();
                    matches!(codec.as_str(), "gzip" | "deflate" | "br" | "identity")
                })
                .collect::<Vec<_>>();
            if supported.len() != value.split(',').count() {
                self.warn("已移除客户端无法解码的压缩格式。");
                row.value = if supported.is_empty() {
                    "identity".into()
                } else {
                    supported.join(", ")
                };
            }
        }
        row.secret = store::sensitive(key) || key.eq_ignore_ascii_case("cookie");
        self.req.headers.push(row);
        Ok(())
    }

    fn form(&mut self, val: &str, literal: bool, at: usize) -> Result<(), String> {
        let (key, value) = val
            .split_once('=')
            .ok_or_else(|| error(at, "表单字段需要 名称=值"))?;
        if key.is_empty() || key.chars().any(char::is_control) {
            return Err(error(at, "无效的表单字段名"));
        }
        let mut row = Row::new(key, "");
        row.secret = store::sensitive(key);
        if !literal && value.starts_with('@') {
            row.file = true;
            self.warn(FILE_WARNING);
            if value.contains([';', ',']) {
                self.warn("请核对附件的数量、文件名和媒体类型，额外的文件选项不会保留。")
            }
        } else {
            if !literal && (value.starts_with('<') || value.contains(';') || value.starts_with('"'))
            {
                return Err(error(
                    at,
                    "复杂表单暂不支持，请用 --form-string 传入普通文本",
                ));
            }
            row.value = value.into();
        }
        self.req.form.push(row);
        Ok(())
    }

    fn data(&mut self, key: &str, val: String, at: usize) -> Result<(), String> {
        if self.file {
            return Err(error(at, "不支持合并文件与其他数据"));
        }
        if key == "data-urlencode" {
            let (prefix, content) = if let Some((k, v)) = val.split_once('=') {
                if k.contains('@') {
                    return Err(error(at, "不能从文件读取 URL 编码字段"));
                }
                (
                    if k.is_empty() {
                        String::new()
                    } else {
                        format!("{k}=")
                    },
                    v,
                )
            } else {
                if val.contains('@') {
                    return Err(error(at, "不能从文件读取 URL 编码字段"));
                }
                (String::new(), val.as_str())
            };
            // curl leaves the field name alone and encodes only the value.
            const SET: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
                .remove(b'-')
                .remove(b'.')
                .remove(b'_')
                .remove(b'~');
            let encoded = utf8_percent_encode(content, SET)
                .to_string()
                .replace("%20", "+");
            self.append(format!("{prefix}{encoded}"), false);
        } else if key != "data-raw" && val.starts_with('@') {
            if self.data.is_some() {
                return Err(error(at, "不支持合并文件与其他数据"));
            }
            self.file = true;
            self.json = key == "json";
            self.warn(FILE_WARNING);
            if matches!(key, "data" | "data-ascii") {
                self.warn("文件将作为二进制附件发送，若需按 -d 去除换行，请粘贴处理后的文本。");
            }
        } else {
            self.json |= key == "json";
            self.append(val, key == "json");
        }
        Ok(())
    }

    fn append(&mut self, data: String, json: bool) {
        let joined = self.data.get_or_insert_with(String::new);
        if !json && !joined.is_empty() {
            joined.push('&')
        }
        joined.push_str(&data);
    }

    fn header_value(&self, name: &str) -> Option<&str> {
        self.req
            .headers
            .iter()
            .find(|r| r.key.eq_ignore_ascii_case(name))
            .map(|r| r.value.as_str())
    }

    fn finish(mut self) -> Result<(Request, Vec<String>), String> {
        if self.req.url.is_empty() {
            return Err("缺少请求 URL".into());
        }
        if self.req.auth_kind == "basic" && self.header_value("authorization").is_some() {
            return Err("请在 -u 和 Authorization 请求头之间选择一种鉴权方式".into());
        }
        if !self.req.cookies.is_empty() && self.header_value("cookie").is_some() {
            return Err("请在 -b 和 Cookie 请求头之间选择一种 Cookie 来源".into());
        }
        if !self.req.form.is_empty() && (self.data.is_some() || self.file || self.get) {
            return Err("不能把 -F 与 -d 或 -G 混合使用".into());
        }
        if self.compressed && self.header_value("accept-encoding").is_none() {
            self.req
                .headers
                .push(Row::new("Accept-Encoding", "gzip, deflate, br"));
        }
        if self.json && self.header_value("accept").is_none() {
            self.req.headers.push(Row::new("Accept", JSON));
        }
        if self.req.headers.len() + self.req.cookies.len() > 1024 {
            return Err("请求头及 Cookie 数量超限".into());
        }
        if self.get {
            if self.file {
                return Err("-G 无法从文件读取查询参数，请粘贴文本".into());
            }
            if let Some(query) = self.data.take().filter(|s| !s.is_empty()) {
                if query.contains('#') || query.chars().any(char::is_control) {
                    return Err("-G 查询数据包含未编码的字符，请使用 --data-urlencode".into());
                }
                let url = &self.req.url;
                let (path, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
                let separator = if !path.contains('?') {
                    "?"
                } else if path.ends_with('?') {
                    ""
                } else {
                    "&"
                };
                self.req.url = format!("{path}{separator}{query}{fragment}");
            }
        }
        if !self.req.form.is_empty() {
            self.req.body_kind = "multipart".into();
            if self.header_value("content-type").is_some() {
                self.req
                    .headers
                    .retain(|row| !row.key.eq_ignore_ascii_case("content-type"));
                self.warn("multipart 的 Content-Type 与 boundary 将由客户端生成。");
            }
        } else if self.data.is_some() || self.file {
            if self.header_value("content-type").is_none() {
                self.req.headers.push(Row::new(
                    "Content-Type",
                    if self.json { JSON } else { FORM },
                ));
            }
            if self.file {
                self.req.body_kind = "binary".into();
            } else {
                let data = self.data.take().unwrap_or_default();
                let media = self
                    .header_value("content-type")
                    .unwrap_or_default()
                    .split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                if media == FORM
                    && let Some(rows) = canonical_form(&data)
                {
                    self.req.body_kind = "form".into();
                    self.req.form = rows;
                } else {
                    self.req.body_kind = if media == JSON || media.ends_with("+json") {
                        "json"
                    } else if matches!(media.as_str(), "text/xml" | "application/xml")
                        || media.ends_with("+xml")
                    {
                        "xml"
                    } else {
                        "text"
                    }
                    .into();
                    self.req.body = data;
                }
            }
        }
        let body = self.req.body_kind != "none";
        let inferred = if self.head {
            "HEAD"
        } else if body {
            "POST"
        } else {
            "GET"
        };
        self.req.method = self.method.take().unwrap_or_else(|| inferred.into());
        if self.head && self.req.method != "HEAD" || self.req.method == "HEAD" && body {
            return Err("HEAD 与指定的方法或正文冲突，请检查 -I、-X 与 -d".into());
        }
        if self.req.method == "GET" && body {
            self.warn("-X GET 仍会携带正文。若要将数据追加到地址，请使用 -G。");
        }
        if self.req.auth_kind != "none"
            || !self.req.cookies.is_empty()
            || self
                .req
                .headers
                .iter()
                .chain(&self.req.form)
                .any(|r| r.secret)
        {
            self.warn("导入内容包含私密字段，请确认发送目标。");
        }
        self.req.name = "cURL 导入".into();
        Ok((self.req, self.warnings))
    }
}

fn valid_header(k: &str, v: &str) -> bool {
    HeaderName::from_bytes(k.as_bytes()).is_ok() && HeaderValue::from_bytes(v.as_bytes()).is_ok()
}

// Only show editable columns when rebuilding them would produce the exact
// bytes. Signatures may distinguish "%20" from "+" or lowercase escapes.
fn canonical_form(data: &str) -> Option<Vec<Row>> {
    if data.is_empty()
        || data.len() > 256 * 1024
        || data.bytes().filter(|b| *b == b'&').count() > 2047
    {
        return None;
    }
    let rows: Vec<_> = url::form_urlencoded::parse(data.as_bytes())
        .map(|(k, v)| {
            let mut row = Row::new(k, v);
            row.secret = store::sensitive(&row.key);
            row
        })
        .collect();
    // A literal percent-encoded "{{name}}" must not start referring to the
    // user's environment merely because a row editor could display it.
    if rows.iter().any(|r| {
        r.key.is_empty()
            || r.key.contains("{{")
            || (r.value.contains("{{") && r.value != store::PRIVATE)
    }) {
        return None;
    }
    (encode_form(&rows) == data).then_some(rows)
}

fn encode_form(rows: &[Row]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(
            rows.iter()
                .filter(|r| r.enabled)
                .map(|r| (&r.key, &r.value)),
        )
        .finish()
}
