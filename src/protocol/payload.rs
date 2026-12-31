use super::*;
use apikit_core::{Request, Row};
use serde_json::{Value, json};

fn object(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    let value = serde_json::from_str::<Value>(text)
        .map_err(|e| format!("JSON 格式错误，第 {} 行第 {} 列", e.line(), e.column()))?;
    if !value.is_object() {
        return Err("请填写 JSON 对象，例如 {}，不能使用数组或标量".into());
    }
    Ok(value)
}

fn pretty(value: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(value).map_err(|_| "无法生成 JSON 内容".into())
}

pub(super) fn format_object(text: &str) -> Result<String, String> {
    pretty(&object(text)?)
}

fn endpoint(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() || input.len() > 65536 || input.chars().any(char::is_control) {
        return Err("请填写有效的接口地址".into());
    }
    // Relative and variable URLs are bound by the debugger at send time.
    if input.starts_with("{{") || (input.starts_with('/') && !input.starts_with("//")) {
        return Ok(input.into());
    }
    let lower = input.get(..8).unwrap_or(input).to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err("请使用 HTTP(S) 地址、相对路径或环境变量".into());
    }
    if !input.contains("{{") {
        let url = url::Url::parse(input).map_err(|_| "请检查接口地址")?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err("请在调试页设置鉴权，地址中不能包含凭据".into());
        }
    }
    Ok(input.into())
}

fn graphql(g: &GraphQl, request: &mut Request) -> Result<Value, String> {
    request.url = endpoint(&g.endpoint)?;
    if g.document.trim().is_empty() {
        return Err("请先输入 GraphQL 文档".into());
    }
    request.headers.push(Row::new(
        "Accept",
        "application/graphql-response+json, application/json",
    ));
    request.name = "GraphQL".into();
    let mut body = json!({"query": g.document});
    let operation = g.operation.trim();
    if !operation.is_empty() {
        if !operation
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
        {
            return Err("操作名仅支持英文字母、数字和下划线，不能以数字开头".into());
        }
        body["operationName"] = json!(operation);
        request.name = format!("GraphQL · {operation}");
    }
    if !g.variables.trim().is_empty() {
        body["variables"] = object(&g.variables)?;
    }
    Ok(body)
}

fn params(rpc: &Rpc) -> Result<Value, String> {
    let input = &rpc.params[rpc.method as usize];
    let name = input.name.trim();
    match rpc.method {
        Method::Initialize => Ok(json!({
            "protocolVersion": rpc.version,
            "capabilities": {},
            "clientInfo": {"name": "apikit", "version": env!("CARGO_PKG_VERSION")}
        })),
        Method::Ready => Ok(Value::Null),
        Method::Tools | Method::Resources | Method::Prompts => {
            if input.cursor.is_empty() {
                Ok(json!({}))
            } else {
                Ok(json!({"cursor": input.cursor}))
            }
        }
        Method::Read => {
            if name.is_empty() {
                return Err("请输入资源 URI".into());
            }
            Ok(json!({"uri": name}))
        }
        Method::Call | Method::Get => {
            if name.is_empty() {
                return Err("请填写工具或提示词名称".into());
            }
            let args = object(&input.arguments)?;
            if rpc.method == Method::Get
                && args
                    .as_object()
                    .is_some_and(|m| m.values().any(|v| !v.is_string()))
            {
                return Err("提示词参数的值必须是字符串".into());
            }
            Ok(json!({"name": name, "arguments": args}))
        }
    }
}

fn mcp(rpc: &Rpc, request: &mut Request) -> Result<Value, String> {
    request.url = endpoint(&rpc.endpoint)?;
    request.name = format!("MCP · {}", rpc.method.key());
    request
        .headers
        .push(Row::new("Accept", "application/json, text/event-stream"));
    if rpc.method != Method::Initialize {
        request
            .headers
            .push(Row::new("MCP-Protocol-Version", rpc.version));
        if !rpc.session.is_empty() {
            if !rpc.session.bytes().all(|b| b.is_ascii_graphic()) {
                return Err("会话 ID 仅支持可见 ASCII 字符，不能包含空格或换行".into());
            }
            let mut session = Row::new("MCP-Session-Id", &rpc.session);
            session.secret = true;
            request.headers.push(session);
        }
    }
    let mut message = json!({"jsonrpc":"2.0", "method":rpc.method.key()});
    if rpc.method != Method::Ready {
        message["id"] = json!(request.id);
        message["params"] = params(rpc)?;
    }
    Ok(message)
}

pub(super) fn build(w: &Work) -> Result<Request, String> {
    let mut req = crate::library::new_request(w);
    req.method = "POST".into();
    req.body_kind = "json".into();
    req.headers
        .push(Row::new("Content-Type", "application/json"));
    let message = if w.protocol.mcp {
        mcp(&w.protocol.rpc, &mut req)?
    } else {
        graphql(&w.protocol.graphql, &mut req)?
    };
    req.body = pretty(&message)?;
    Ok(req)
}
