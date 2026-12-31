use super::*;
use apikit_core::store;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    Query,
    Headers,
    Cookies,
    Pre,
    Form,
}

impl Table {
    pub(super) fn rows<'a>(self, req: &'a Request, query: &'a [Row]) -> &'a [Row] {
        match self {
            Self::Query => query,
            Self::Headers => &req.headers,
            Self::Cookies => &req.cookies,
            Self::Pre => &req.pre,
            Self::Form => &req.form,
        }
    }

    pub(super) fn rows_mut<'a>(
        self,
        req: &'a mut Request,
        query: &'a mut Vec<Row>,
    ) -> &'a mut Vec<Row> {
        match self {
            Self::Query => query,
            Self::Headers => &mut req.headers,
            Self::Cookies => &mut req.cookies,
            Self::Pre => &mut req.pre,
            Self::Form => &mut req.form,
        }
    }

    pub(super) fn sync(self, req: &mut Request, query: &[Row]) {
        if self == Self::Query {
            http::set_request_query(req, query);
        }
    }

    fn masked(self, row: &Row) -> bool {
        self == Self::Cookies
            || row.secret
            || store::sensitive(&row.key)
            || (self == Self::Query && row.key.eq_ignore_ascii_case("key"))
    }

    fn title(self) -> &'static str {
        match self {
            Self::Query => "Query 参数",
            Self::Headers => "请求头",
            Self::Cookies => "请求 Cookie",
            Self::Pre => "发送前赋值",
            Self::Form => "表单参数",
        }
    }
}

pub(super) fn height(len: usize) -> f32 {
    TITLE + HEAD + ROW * (len + 1) as f32 + 10.
}

fn batch_button(ui: &mut Ui<'_, '_>, rect: Rect, table: Table) {
    let btn = r(rect.right() - 90., rect.y + 6., 90., 30.);
    if ui.hover(btn) {
        ui.fill(btn, PALE, 8.);
    }
    ui.icon(r(btn.x + 8., btn.y + 7., 16., 16.), "list", ACCENT);
    ui.text(
        r(btn.x + 30., btn.y, 60., 30.),
        "批量编辑",
        13.,
        ACCENT,
        false,
    );
    ui.hit(btn, A::Req(Action::Bulk(table)));
}

pub(super) fn draw(ui: &mut Ui<'_, '_>, rect: Rect, table: Table, req: &Request, query: &[Row]) {
    let rows = table.rows(req, query);
    let multipart = table == Table::Form && req.body_kind == "multipart";
    let x = rect.x;
    let top = rect.y;
    if top + TITLE >= ui.clip.y {
        title(ui, rect, table.title());
        if table == Table::Pre {
            ui.text(r(x + 102., top, 62., TITLE), "等待", 12.5, MUTED, false);
            edit_box(
                ui,
                r(x + 136., top + 6., 83., 30.),
                Field::Wait,
                &req.wait_ms.to_string(),
                "0",
                false,
                false,
            );
            let (hint, color) = ms_hint(
                ui,
                Field::Wait,
                req.wait_ms,
                if rect.w < 540. {
                    "ms  ·  仅本次生效"
                } else {
                    "ms     按顺序赋值，仅对本次请求生效"
                },
            );
            ui.text(
                r(x + 226., top, (rect.w - 320.).max(0.), TITLE),
                hint,
                12.,
                color,
                false,
            );
        }
        batch_button(ui, rect, table);
    }
    let y = rect.y + TITLE;
    let span = HEAD + ROW * (rows.len() + 1) as f32;
    let bounds = r(x, y, rect.w, span);
    let left = x + 37.;
    let value = (left + (rect.w - 75.) * 0.30).round();
    let desc = (left + (rect.w - 75.) * 0.73).round();
    let end = rect.right() - 39.;

    if y + HEAD >= ui.clip.y {
        ui.fill(r(x, y, rect.w, HEAD), PAPER, 8.);
        ui.fill(r(x, y + HEAD * 0.5, rect.w, HEAD * 0.5), PAPER, 0.);
        if !rows.is_empty() {
            check(
                ui,
                r(x, y, 37., HEAD),
                rows.iter().all(|row| row.enabled),
                Action::ToggleAll(table),
            );
        }
        let labels = match table {
            Table::Headers => ["Header 名称", "值", "说明"],
            Table::Pre => ["变量名", "变量值", "说明"],
            Table::Cookies => ["Cookie 名称", "值", "说明"],
            _ => ["参数名", "参数值", "说明"],
        };
        for ((start, stop), label) in [(left, value), (value, desc), (desc, end)]
            .into_iter()
            .zip(labels)
        {
            ui.text(
                r(start + 10., y, (stop - start - 12.).max(0.), HEAD),
                label,
                12.5,
                MUTED,
                false,
            );
        }
        ui.line(x, y + HEAD, rect.w);
    }
    let start = y + HEAD;
    let first = ((ui.clip.y - start) / ROW).floor().max(0.) as usize;
    let end_exclusive =
        (((ui.clip.bottom() - start) / ROW).ceil().max(0.) as usize).min(rows.len() + 1);
    let blank = Row::new("", "");
    for i in first..end_exclusive {
        let new_row = i == rows.len();
        let row = rows.get(i).unwrap_or(&blank);
        let ry = start + ROW * i as f32;
        let full = r(x, ry, rect.w, ROW);
        let hot = ui.hover(full);
        if hot {
            ui.fill(full.inset(1., 1.), ACCENT.alpha(0.035), 6.);
        }
        if !new_row {
            check(
                ui,
                r(x, ry, 37., ROW),
                row.enabled,
                Action::Toggle(table, i),
            );
        } else {
            ui.icon(
                r(x + 11., ry + 9., 16., 16.),
                "plus",
                if hot { ACCENT } else { SOFT },
            );
            ui.hit(
                r(x, ry, 37., ROW),
                A::Focus(F::Req(Field::Cell(table, i, Column::Key))),
            );
        }
        let field = |col| F::Req(Field::Cell(table, i, col));
        let key_hint = if new_row {
            match table {
                Table::Pre => "添加变量",
                Table::Headers => "添加请求头",
                Table::Cookies => "添加 Cookie",
                Table::Form if multipart && rect.w < 565. => "添加",
                _ => "添加参数",
            }
        } else {
            "名称"
        };
        let item = |a: f32, b: f32| r(a + 2., ry + 2., (b - a - 4.).max(0.), ROW - 4.);
        let type_width = if multipart {
            if rect.w < 500. { 56. } else { 70. }
        } else {
            0.
        };
        ui.input(
            item(left, value - type_width),
            field(Column::Key),
            &row.key,
            key_hint,
            false,
            false,
        );
        if multipart {
            let type_btn = r(value - type_width, ry + 4., type_width - 4., ROW - 8.);
            if ui.hover(type_btn) {
                ui.fill(type_btn, PALE, 6.);
            }
            ui.text(
                type_btn.inset(5., 0.),
                if row.file { "文件" } else { "文本" },
                12.,
                MUTED,
                false,
            );
            ui.icon(r(value - 23., ry + 10., 14., 14.), "down", SOFT);
            ui.hit(
                type_btn,
                A::Select(vec![
                    ("文本".into(), A::Req(Action::SetFile(i, false))),
                    ("文件".into(), A::Req(Action::SetFile(i, true))),
                ]),
            );
        }
        if row.file {
            let value_rect = item(value, desc);
            let (label, ink) = if row.value.is_empty() {
                ("选择文件…", ACCENT)
            } else {
                (
                    std::path::Path::new(&row.value)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("重选文件…"),
                    INK,
                )
            };
            ui.icon(r(value + 10., ry + 9., 16., 16.), "upload", ACCENT);
            ui.text(
                r(value + 34., ry, (desc - value - 40.).max(0.), ROW),
                label,
                13.,
                ink,
                false,
            );
            ui.hit(value_rect, A::Req(Action::File(Some(i))));
        } else {
            let masked = table.masked(row);
            let placeholder = if row.value == store::PRIVATE {
                "重新输入私密值"
            } else if !new_row {
                "输入值"
            } else {
                ""
            };
            let input_value = if row.value == store::PRIVATE {
                ""
            } else {
                &row.value
            };
            let trailing = if masked && !new_row { 22. } else { 0. };
            ui.input(
                item(value, desc - trailing),
                field(Column::Value),
                input_value,
                placeholder,
                false,
                masked,
            );
            if trailing > 0. {
                ui.icon(r(desc - 23., ry + 9., 15., 15.), "lock", SOFT);
            }
        }
        ui.input(
            item(desc, end),
            field(Column::Description),
            &row.description,
            if new_row { "" } else { "可选" },
            false,
            false,
        );
        if !row.enabled {
            ui.fill(
                r(left, ry + 1., (end - left).max(0.), ROW - 2.),
                PAPER.alpha(0.42),
                3.,
            );
        }
        if !new_row {
            let mut options = Vec::with_capacity(4);
            if i > 0 {
                options.push(("上移".into(), A::Req(Action::Move(table, i, true))));
            }
            if i + 1 < rows.len() {
                options.push(("下移".into(), A::Req(Action::Move(table, i, false))));
            }
            if !row.file
                && !matches!(table, Table::Query | Table::Cookies)
                && !store::sensitive(&row.key)
            {
                let name = if row.secret {
                    "取消私密标记"
                } else {
                    "标记为私密值"
                };
                options.push((name.into(), A::Req(Action::Secret(table, i))));
            }
            options.push(("删除此行".into(), A::Req(Action::Remove(table, i))));
            ui.tool(
                r(end + 5., ry + 3., 28., 28.),
                "more",
                A::Select(options),
                "行操作",
            );
            ui.line(x + 1., ry + ROW, rect.w - 2.);
        }
    }
    for edge in [left, value, desc, end] {
        ui.fill(r(edge, y + 1., 1., span - 2.), LINE.alpha(0.8), 0.);
    }
    ui.border(bounds, LINE, 8.);
}

// Keep opaque, file and multiline values out of the bulk editor. A marker is
// bound to its original name, so a pasted marker cannot create a file upload.
fn placeholder(index: usize) -> String {
    format!("[保留原值 #{}]", index + 1)
}

fn key_label(key: &str) -> String {
    if key.is_empty()
        || key.trim() != key
        || key.contains([':', '=', '\n', '\r', '\t'])
        || key.starts_with(['#', '"'])
    {
        serde_json::Value::String(key.into()).to_string()
    } else {
        key.to_owned()
    }
}

pub fn bulk(kind: Table, req: &Request, query: &[Row]) -> String {
    kind.rows(req, query)
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let prefix = if row.enabled { "" } else { "# " };
            let value = if row.file
                || kind.masked(row)
                || row.value.contains(['\n', '\r'])
                || row.value.starts_with("[保留原值 #")
            {
                placeholder(index)
            } else {
                row.value.clone()
            };
            format!("{prefix}{}: {value}", key_label(&row.key))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_line(line: &str) -> Option<(String, &str)> {
    if line.starts_with('"') {
        let mut words = serde_json::Deserializer::from_str(line).into_iter::<String>();
        let key = words.next()?.ok()?;
        let pair = line[words.byte_offset()..]
            .trim_start()
            .strip_prefix([':', '=', '\t'])?;
        return Some((key, pair.strip_prefix(' ').unwrap_or(pair)));
    }
    let (k, v) = line.split_once([':', '=', '\t'])?;
    Some((k.trim().to_owned(), v.strip_prefix(' ').unwrap_or(v)))
}

pub fn apply_bulk(
    kind: Table,
    text: &str,
    req: &mut Request,
    query: &mut Vec<Row>,
) -> Result<(), String> {
    let old = kind.rows(req, query);
    let mut by_key: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (i, row) in old.iter().enumerate() {
        by_key.entry(row.key.as_str()).or_default().push_back(i);
    }
    let mut rows = Vec::new();
    for (line_number, line) in text.lines().enumerate() {
        let raw = line.trim_start();
        if raw.is_empty() {
            continue;
        }
        let (line, enabled) = raw
            .strip_prefix("# ")
            .map_or((raw, true), |tail| (tail, false));
        let index = line_number + 1;
        let (key, value) =
            parse_line(line).ok_or_else(|| format!("第 {index} 行格式错误，请使用 名称: 值"))?;
        let mut row = if let Some(marker) = value.strip_prefix("[保留原值 #") {
            let idx = marker
                .strip_suffix(']')
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
                .filter(|idx| *idx < old.len())
                .ok_or_else(|| format!("第 {index} 行标记无效"))?;
            let row = &old[idx];
            if row.key != key
                || !(row.file
                    || kind.masked(row)
                    || row.value.contains(['\n', '\r'])
                    || row.value.starts_with("[保留原值 #"))
            {
                return Err(format!("第 {index} 行请保留原参数名，或直接填写新值"));
            }
            let Some(queue) = by_key.get_mut(key.as_str()) else {
                return Err(stale());
            };
            let position = queue
                .iter()
                .position(|&i| i == idx)
                .ok_or_else(|| format!("第 {index} 行保留标记重复"))?;
            queue.remove(position);
            row.clone()
        } else {
            let previous = by_key
                .get_mut(key.as_str())
                .and_then(VecDeque::pop_front)
                .map(|i| &old[i]);
            if previous.is_some_and(|row| row.file) {
                return Err(format!("第 {index} 行是文件，请在表格内选择附件"));
            }
            let mut row = Row::new(key, value);
            if let Some(row_old) = previous {
                row.description = row_old.description.clone();
                row.secret = row_old.secret;
            }
            row
        };
        row.enabled = enabled;
        rows.push(row);
    }
    *kind.rows_mut(req, query) = rows;
    kind.sync(req, query);
    Ok(())
}
