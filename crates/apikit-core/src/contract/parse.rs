//! Bound allocations and reject ambiguous object members before relying on
//! serde_json::Value, which normally keeps just the last of duplicate keys.
use super::{Value, number};

pub(super) fn json(raw: &str, label: &str) -> Result<Value, String> {
    let invalid = || format!("{label}不是有效的 JSON");
    let mut depth = 0;
    let mut nodes = 0;
    let mut fields = 0;
    let mut string = false;
    let mut input = raw.bytes().enumerate().peekable();
    while let Some((start, byte)) = input.next() {
        match byte {
            b'"' => string = !string,
            b'\\' if string => {
                input.next();
            }
            _ if string => {}
            b'[' | b'{' => {
                depth += 1;
                if depth > 64 {
                    return Err(format!("{label}嵌套超过 64 层"));
                }
                nodes += 1;
            }
            b']' | b'}' => depth -= 1,
            b':' => fields += 1,
            b',' => nodes += 1,
            b'-' | b'0'..=b'9' => {
                while input
                    .next_if(|(_, c)| matches!(c, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'))
                    .is_some()
                {}
                let end = input.peek().map_or(raw.len(), |(i, _)| *i);
                if !number::exact(&raw[start..end]) {
                    return Err(format!("{label}中有无效或超出精度的数值"));
                }
            }
            _ => {}
        }
        if depth < 0 {
            return Err(invalid());
        }
        if nodes > 100_000 {
            return Err(format!("{label}过于复杂，无法校验"));
        }
    }
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| format!("{}（第 {} 行，第 {} 列）", invalid(), e.line(), e.column()))?;
    if fields != members(&value) {
        return Err(format!("{label}中有重名字段，无法校验"));
    }
    Ok(value)
}

fn members(value: &Value) -> usize {
    match value {
        Value::Object(m) => m.len() + m.values().map(members).sum::<usize>(),
        Value::Array(a) => a.iter().map(members).sum(),
        _ => 0,
    }
}
