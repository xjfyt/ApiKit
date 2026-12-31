//! Socket.IO v5 over the Engine.IO v4 WebSocket transport, default namespace.
//! Only application events are sent. ACKs and binary metadata are display-only.
use serde::Deserialize;
use serde_json::value::RawValue;
use std::time::Duration;

const INVALID: &str = "Socket.IO 数据包格式无效";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Packet {
    Connected,
    Closed,
    Ping(String),
    Event(String),
    Info(String),
}

/// The server sets the cadence. Do not allow the two millisecond fields to
/// overflow when the transport converts this budget to a deadline.
pub(super) fn handshake(input: &str) -> Result<Duration, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Open {
        sid: String,
        ping_interval: u32,
        ping_timeout: u32,
    }
    let invalid = "Engine.IO 握手无效，请检查服务地址和协议版本";
    let payload = input
        .strip_prefix('0')
        .filter(|s| s.starts_with('{'))
        .ok_or(invalid)?;
    let open: Open = serde_json::from_str(payload).map_err(|_| invalid)?;
    if open.sid.trim().is_empty() || open.ping_interval == 0 || open.ping_timeout == 0 {
        return Err(invalid.into());
    }
    Ok(Duration::from_millis(
        u64::from(open.ping_interval) + u64::from(open.ping_timeout),
    ))
}

fn valid_event(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.chars().any(char::is_control)
        && !matches!(
            name,
            "connect"
                | "connect_error"
                | "disconnect"
                | "disconnecting"
                | "newListener"
                | "removeListener"
        )
}

/// Preserve the user's original JSON (including large numeric IDs) and quote
/// free text. An array is one argument, never an implicit argument list.
pub(super) fn encode(event: &str, body: &str) -> Result<String, String> {
    if !valid_event(event) {
        return Err("请输入有效的 Socket.IO 事件名，避开保留名称和控制字符".into());
    }
    let name = serde_json::to_string(event).map_err(|_| INVALID)?;
    if body.is_empty() {
        return Ok(format!("42[{name}]"));
    }
    if let Ok(raw) = serde_json::from_str::<&RawValue>(body) {
        return Ok(format!("42[{name},{}]", raw.get()));
    }
    Ok(format!(
        "42[{name},{}]",
        serde_json::to_string(body).map_err(|_| INVALID)?
    ))
}

/// Neither the handshake session ID nor any data sent with a connection
/// refusal is surfaced to the log.
pub(super) fn packet(input: &str) -> Result<Packet, String> {
    #[derive(Deserialize)]
    struct Connected {
        sid: String,
    }
    match input {
        "1" => return Ok(Packet::Closed),
        "6" => return Ok(Packet::Info("Engine.IO 空操作".into())),
        _ => {}
    }
    if let Some(payload) = input.strip_prefix('2') {
        return Ok(Packet::Ping(format!("3{payload}")));
    }
    if input.starts_with('3') {
        return Ok(Packet::Info("Engine.IO Pong".into()));
    }
    let (kind, mut data) = input.split_at_checked(2).ok_or(INVALID)?;
    let binary = matches!(kind, "45" | "46");
    if binary {
        let (count, rest) = data.split_once('-').ok_or(INVALID)?;
        if !count.bytes().all(|b| b.is_ascii_digit()) || count.parse::<u32>().unwrap_or(0) == 0 {
            return Err(INVALID.into());
        }
        data = rest;
    }
    // Accept an explicit root namespace as well as the usual omitted one.
    if data.starts_with('/') {
        data = data
            .strip_prefix("/,")
            .ok_or("仅支持 Socket.IO 默认命名空间")?;
    }
    match kind {
        "40" if data.starts_with('{') => {
            let connected: Connected = serde_json::from_str(data).map_err(|_| INVALID)?;
            if connected.sid.trim().is_empty() {
                return Err(INVALID.into());
            }
            Ok(Packet::Connected)
        }
        "41" if data.is_empty() => Ok(Packet::Closed),
        "44" => Err("Socket.IO 服务拒绝连接，请检查权限和配置".into()),
        "42" | "43" | "45" | "46" => event_data(data, matches!(kind, "43" | "46"), binary),
        _ => Err(INVALID.into()),
    }
}

fn event_data(data: &str, ack: bool, binary: bool) -> Result<Packet, String> {
    let (id, payload) = data.split_at(data.find('[').ok_or(INVALID)?);
    if (ack || !id.is_empty())
        && (!id.bytes().all(|b| b.is_ascii_digit()) || id.parse::<u64>().is_err())
    {
        return Err(INVALID.into());
    }
    let args: Vec<&RawValue> = serde_json::from_str(payload).map_err(|_| INVALID)?;
    if ack {
        return Ok(Packet::Info(format!("ACK #{id} {payload}")));
    }
    let (first, args) = args.split_first().ok_or(INVALID)?;
    let name: String = serde_json::from_str(first.get()).map_err(|_| INVALID)?;
    if !valid_event(&name) {
        return Err(INVALID.into());
    }
    let line = match args {
        [] => name,
        [value] => format!("{name} {}", value.get()),
        many => format!(
            "{name} {}",
            serde_json::to_string(many).map_err(|_| INVALID)?
        ),
    };
    if binary {
        Ok(Packet::Info(format!("二进制事件 · {line}")))
    } else {
        Ok(Packet::Event(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_and_heartbeat_are_distinct() {
        let open = r#"0{"sid":"abc","upgrades":[],"pingInterval":25000,"pingTimeout":20000}"#;
        assert_eq!(handshake(open).unwrap(), Duration::from_secs(45));
        assert_eq!(packet("2probe").unwrap(), Packet::Ping("3probe".into()));
        assert_eq!(packet("2").unwrap(), Packet::Ping("3".into()));
        assert_eq!(packet(r#"40{"sid":"xyz"}"#).unwrap(), Packet::Connected);
        assert_eq!(packet("1").unwrap(), Packet::Closed);
        assert_eq!(packet("41").unwrap(), Packet::Closed);
        for text in [
            "0{}",
            r#"0{"sid":"","pingInterval":12,"pingTimeout":10}"#,
            r#"0{"sid":"abc","pingInterval":0,"pingTimeout":10}"#,
            r#"0{"sid":"abc","pingInterval":1,"pingTimeout":-10}"#,
            r#"0{"sid":"abc","pingInterval":1,"pingTimeout":18446744073709551615}"#,
        ] {
            assert!(handshake(text).is_err());
        }
    }

    #[test]
    fn event_names_and_argument_boundaries_round_trip() {
        for (name, body, displayed) in [
            ("ready", "", "ready"),
            ("报价", r#"{"cents":1990}"#, r#"报价 {"cents":1990}"#),
            (
                "order",
                "184467440737095516170",
                "order 184467440737095516170",
            ),
            ("notify", "hello", r#"notify "hello""#),
            ("say", "a\nb", r#"say "a\nb""#),
            ("items", "[1,2]", "items [1,2]"),
            ("event", "null", "event null"),
        ] {
            let wire = encode(name, body).unwrap();
            assert_eq!(packet(&wire).unwrap(), Packet::Event(displayed.into()));
        }
        for name in [
            "",
            " ",
            "connect",
            "disconnecting",
            "newListener",
            "line\nbreak",
        ] {
            assert!(encode(name, "").is_err());
        }
    }

    #[test]
    fn decode_multivalue_events_binary_metadata_and_acknowledgments() {
        assert_eq!(
            packet(r#"42/,12["quote",1,true]"#).unwrap(),
            Packet::Event("quote [1,true]".into())
        );
        assert_eq!(packet("4312[]").unwrap(), Packet::Info("ACK #12 []".into()));
        let header = r#"451-["image",{"_placeholder":true,"num":0}]"#;
        assert!(matches!(packet(header).unwrap(), Packet::Info(v) if v.contains("image")));
    }

    #[test]
    fn invalid_or_foreign_packets_never_echo_data() {
        for text in [
            "",
            "😃",
            "4😃",
            "40{}",
            "41secret",
            "42[]",
            "42{}",
            "42[null]",
            r#"42/chat,["secret"]"#,
            r#"42["connect","secret"]"#,
            r#"42["secret"]trailing"#,
            r#"42+1["secret"]"#,
            r#"43["secret"]"#,
            r#"44{"message":"secret"}"#,
            r#"45-["secret"]"#,
        ] {
            assert!(!packet(text).unwrap_err().contains("secret"));
        }
    }
}
