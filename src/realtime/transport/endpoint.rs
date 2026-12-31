//! Build a fresh handshake for each connection. No saved cookies, inherited
//! HTTP credentials, custom certificate material or proxy settings are used.
use tokio_tungstenite::tungstenite::{
    client::IntoClientRequest,
    handshake::client::Request,
    http::{HeaderName, HeaderValue},
};
use url::Url;

pub(super) fn request(input: &str, headers: &str, socket_io: bool) -> Result<Request, String> {
    let input = input.trim();
    let bad_url = "地址无效，请检查主机、端口、空格或特殊字符";
    if input.len() > 8192
        || input.contains(['#', '\\'])
        || input.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(bad_url.into());
    }
    let mut url = Url::parse(input).map_err(|_| bad_url)?;
    let scheme = match (url.scheme(), socket_io) {
        ("ws", _) | ("http", true) => "ws",
        ("wss", _) | ("https", true) => "wss",
        (_, true) => return Err("Socket.IO 地址须以 http、https、ws 或 wss 开头".into()),
        _ => return Err("WebSocket 地址须以 ws:// 或 wss:// 开头".into()),
    };
    let (prefix, rest) = input.split_once("://").ok_or(bad_url)?;
    if !prefix.eq_ignore_ascii_case(url.scheme()) {
        return Err(bad_url.into());
    }
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    if authority.is_empty()
        || authority.contains('@')
        || authority.ends_with(':')
        || !url.has_host()
        || url.port() == Some(0)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("请指定有效主机与端口，鉴权信息请放在请求头中".into());
    }
    if socket_io {
        url.set_scheme(scheme).map_err(|_| bad_url)?;
        if url.path() == "/" {
            url.set_path("/socket.io/");
        }
        // Preserve the raw encoding and order of application query parameters.
        // Never reuse a pasted Engine.IO session id or polling transport.
        let query = url
            .query()
            .unwrap_or_default()
            .split('&')
            .filter(|pair| {
                url::form_urlencoded::parse(pair.as_bytes())
                    .next()
                    .is_some_and(|(key, _)| {
                        !matches!(key.as_ref(), "EIO" | "transport" | "sid" | "b64")
                    })
            })
            .collect::<Vec<_>>()
            .join("&");
        url.set_query((!query.is_empty()).then_some(&query));
        url.query_pairs_mut()
            .append_pair("EIO", "4")
            .append_pair("transport", "websocket");
    }
    let mut request = url.as_str().into_client_request().map_err(|_| bad_url)?;
    if headers.len() > 16 * 1024 {
        return Err("握手请求头不能超过 16 KiB".into());
    }
    let mut count = 0;
    for (i, line) in headers.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        count += 1;
        if count > 32 {
            return Err("握手请求头不能超过 32 项".into());
        }
        let invalid = || format!("请求头第 {} 行无效，请按「名称: 值」填写", i + 1);
        if line.contains('\r') {
            return Err(invalid());
        }
        let (key, raw) = line.split_once(':').ok_or_else(invalid)?;
        let key = HeaderName::from_bytes(key.trim().as_bytes()).map_err(|_| invalid())?;
        let name = key.as_str();
        if !socket_io && name == "sec-websocket-protocol" {
            // User-selected subprotocols must be HTTP tokens. Tungstenite
            // checks that the server selects one of the advertised names.
            let mut seen = std::collections::HashSet::new();
            for token in raw.split(',').map(str::trim) {
                if HeaderName::from_bytes(token.as_bytes()).is_err() || !seen.insert(token) {
                    return Err(format!("第 {} 行的子协议名称无效或重复", i + 1));
                }
            }
        } else if matches!(
            name,
            "host"
                | "connection"
                | "upgrade"
                | "content-length"
                | "transfer-encoding"
                | "keep-alive"
                | "te"
                | "trailer"
                | "expect"
        ) || name.starts_with("sec-websocket-")
            || name.starts_with("proxy-")
        {
            return Err(format!("第 {} 行为握手或传输保留请求头，请移除", i + 1));
        }
        if request.headers().contains_key(&key) {
            return Err(format!("第 {} 行请求头重复，请合并后再连接", i + 1));
        }
        let mut value = HeaderValue::from_str(raw.trim()).map_err(|_| invalid())?;
        value.to_str().map_err(|_| invalid())?;
        value.set_sensitive(true);
        request.headers_mut().insert(key, value);
    }
    Ok(request)
}
