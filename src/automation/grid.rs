use super::*;

pub(super) fn table(ui: &mut Ui<'_, '_>, area: Rect, auto: &mut Automation, rows: &[Vars]) {
    const H: f32 = 33.;
    let x = area.x;
    let y = area.y;
    let right = area.right();
    let columns = auto.columns.get_or_insert_with(|| {
        rows.iter()
            .flat_map(|row| row.keys())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect()
    });
    if columns.is_empty() {
        ui.fill(area, BACK, 12.);
        ui.center(area, "暂无可预览的列", 13., MUTED, false);
        return;
    }
    let count = (((area.w - 126.) / 134.).floor() as usize)
        .clamp(1, 9)
        .min(columns.len());
    let start = auto.column.min(columns.len() - 1);
    let end = (start + count).min(columns.len());
    let width = (area.w - 126.) / count as f32;
    ui.fill(r(x, y, area.w, H), BACK, 9.);
    ui.center(r(x, y, 50., H), "行", 12., MUTED, true);
    for (i, key) in columns[start..end].iter().enumerate() {
        ui.text(
            r(x + 52. + i as f32 * width, y, width - 8., H),
            key,
            12.5,
            INK,
            true,
        );
    }
    if start > 0 {
        ui.tool(
            r(right - 66., y + 2., 28., 28.),
            "left",
            view(Action::Column(start.saturating_sub(count))),
            "上一组列",
        );
    }
    if end < columns.len() {
        ui.tool(
            r(right - 33., y + 2., 28., 28.),
            "right",
            view(Action::Column(end)),
            "下一组列",
        );
    }
    let body = r(x, y + H, area.w, (area.h - H).max(0.));
    let total = rows.len() as f32 * H;
    auto.offset = auto.offset.clamp(0., (total - body.h).max(0.));
    let prev = ui.clip;
    ui.clip = prev.intersect(body);
    let first = (auto.offset / H).floor() as usize;
    for (row_index, row) in rows.iter().enumerate().skip(first) {
        let top = body.y + row_index as f32 * H - auto.offset;
        if top >= body.bottom() {
            break;
        }
        let hit = r(x, top, area.w, H);
        if ui.hover(hit) {
            ui.fill(hit, PALE.alpha(0.62), 7.);
        }
        ui.center(
            r(x, top, 50., H),
            &(row_index + 1).to_string(),
            12.,
            SOFT,
            false,
        );
        for (i, key) in columns[start..end].iter().enumerate() {
            let value = row.get(key).map_or("", String::as_str);
            let cell = r(x + 52. + i as f32 * width, top, width - 8., H);
            if auto.table && !value.contains(['\r', '\n']) {
                let input = r(cell.x - 7., cell.y + 1., cell.w, cell.h - 2.);
                if ui.hover(input) {
                    ui.border(input, ACCENT.alpha(0.27), 7.);
                }
                ui.input(
                    input,
                    F::Auto(Field::Cell(row_index, start + i)),
                    value,
                    "—",
                    false,
                    false,
                );
            } else {
                ui.mono(
                    cell,
                    if value.is_empty() { "—" } else { value },
                    12.3,
                    INK,
                    false,
                );
                if auto.table && ui.hover(cell) {
                    ui.io.hint = "请切换到源数据编辑多行字段".into();
                }
            }
        }
        ui.line(x, top + H - 1., area.w - 7.);
    }
    ui.clip = prev;
    ui.scrollbar(body, total, auto.offset);
}

const MAX_BYTES: usize = 8 * 1024 * 1024;
const TOO_LARGE: &str = "表格转为 JSON 后超过 8 MiB，未应用本次更改，请缩短内容或撤销错误";

pub(super) fn as_text(rows: &[Vars]) -> String {
    let pretty = serde_json::to_string_pretty(rows).unwrap_or_default();
    if pretty.len() > MAX_BYTES {
        serde_json::to_string(rows).unwrap_or_default()
    } else {
        pretty
    }
}

// Linked tables are read-only here. Only a dataset's own editor or a scene's
// private inline data accepts cell mutations.
fn editable<'a>(auto: &Automation, p: &'a mut Project) -> Option<(Source, &'a mut Vec<Vars>)> {
    match auto.page {
        1 if auto.table => {
            let scene = p.scenarios.get_mut(auto.scene)?;
            if !scene.dataset_id.is_empty() {
                return None;
            }
            Some((Source::Scene(scene.id.clone()), &mut scene.data))
        }
        3 if auto.table => {
            let dataset = p.datasets.get_mut(auto.dataset)?;
            Some((Source::Dataset(dataset.id.clone()), &mut dataset.rows))
        }
        _ => None,
    }
}

fn bytes(value: &impl serde::Serialize) -> usize {
    serde_json::to_vec(value).map_or(MAX_BYTES + 1, |v| v.len())
}

// Avoid reserializing every row at each keystroke. Keep exactly the compact
// JSON size for this table and update only the edited row's contribution.
pub(super) fn edit(
    auto: &mut Automation,
    p: &mut Project,
    row: usize,
    column: usize,
    value: String,
) {
    let Some((source, rows)) = editable(auto, p) else {
        return;
    };
    let Some(key) = auto.columns.as_ref().and_then(|v| v.get(column)) else {
        return;
    };
    let total = *auto.table_size.get_or_insert_with(|| bytes(rows));
    let Some(record) = rows.get_mut(row) else {
        return;
    };
    let old_size = bytes(record);
    let before = record.insert(key.clone(), value);
    let next = total.saturating_sub(old_size) + bytes(record);
    if next > MAX_BYTES {
        if let Some(old) = before {
            record.insert(key.clone(), old);
        } else {
            record.remove(key);
        }
        auto.drafts.insert(
            source,
            Draft {
                text: as_text(rows),
                error: Some(TOO_LARGE.into()),
            },
        );
        return;
    }
    auto.table_size = Some(next);
    auto.drafts.remove(&source);
}

pub(super) fn add_row(auto: &mut Automation, p: &mut Project) -> Result<(), String> {
    let (source, rows) = editable(auto, p).ok_or("请先打开表格编辑")?;
    if auto.drafts.get(&source).is_some_and(|d| d.error.is_some()) {
        return Err("请先修复表格错误".into());
    }
    if rows.len() >= 10_000 {
        return Err("数据集最多 10,000 行".into());
    }
    let columns = auto
        .columns
        .as_ref()
        .filter(|v| !v.is_empty())
        .ok_or("请先在源数据中填写列名和首行数据")?;
    let new = columns
        .iter()
        .map(|key| (key.clone(), String::new()))
        .collect::<Vars>();
    let total = *auto.table_size.get_or_insert_with(|| bytes(rows));
    let next = total + usize::from(!rows.is_empty()) + bytes(&new);
    if next > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    rows.push(new);
    auto.drafts.remove(&source);
    auto.table_size = Some(next);
    auto.offset = f32::MAX;
    Ok(())
}
