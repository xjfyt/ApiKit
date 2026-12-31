use crate::Vars;
use serde_json::Value;
use std::collections::BTreeSet;

// Keep accidental spreadsheet pastes from queuing an unbounded number of requests.
const MAX_ROWS: usize = 10_000;

/// Parse UTF-8 CSV with a header, one JSON object or an array of objects.
/// A blank editor denotes a single run with no overrides. Reject a header with no
/// rows rather than silently sending one request with environment defaults.
pub fn dataset(input: &str) -> Result<Vec<Vars>, String> {
    let input = input.trim_start_matches('\u{feff}');
    if input.trim().is_empty() {
        return Ok(vec![]);
    }
    if input.len() > 8 * 1024 * 1024 {
        return Err("数据集请限制在 8 MiB 内".into());
    }

    if input.trim_start().starts_with(['[', '{']) {
        let json: Value = serde_json::from_str(input)
            .map_err(|e| format!("JSON 格式错误，第 {} 行第 {} 列", e.line(), e.column()))?;
        let rows = match json {
            Value::Array(rows) => rows,
            obj => vec![obj],
        };
        if rows.is_empty() || rows.len() > MAX_ROWS {
            return Err(format!("数据集需要 1 至 {MAX_ROWS} 行"));
        }
        return rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let Value::Object(obj) = row else {
                    return Err(format!("第 {} 条数据必须是 JSON 对象", i + 1));
                };
                let mut fields = Vars::new();
                for (key, value) in obj {
                    let name = key.trim();
                    if name.is_empty() || fields.contains_key(name) {
                        return Err(format!("第 {} 条数据的字段名为空或重复", i + 1));
                    }
                    fields.insert(
                        name.to_owned(),
                        match value {
                            Value::String(s) => s,
                            v => v.to_string(),
                        },
                    );
                }
                Ok(fields)
            })
            .collect();
    }

    let mut reader = csv::Reader::from_reader(input.as_bytes());
    let header = reader
        .headers()
        .map_err(|_| "无法读取 CSV 表头")?
        .iter()
        .map(str::trim)
        .map(String::from)
        .collect::<Vec<_>>();
    if header.iter().any(String::is_empty)
        || header.iter().collect::<BTreeSet<_>>().len() != header.len()
    {
        return Err("CSV 列名不能为空或重复".into());
    }
    let mut rows = Vec::new();
    for row in reader.records() {
        let row = row.map_err(|e| {
            format!(
                "CSV 第 {} 行格式或列数不匹配",
                e.position().map_or(rows.len() + 2, |p| p.line() as usize)
            )
        })?;
        if rows.len() == MAX_ROWS {
            return Err(format!("数据集最多 {MAX_ROWS} 行"));
        }
        rows.push(
            header
                .iter()
                .cloned()
                .zip(row.iter().map(String::from))
                .collect(),
        );
    }
    if rows.is_empty() {
        return Err("CSV 表头下方至少需要一行数据".into());
    }
    Ok(rows)
}
