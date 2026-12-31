use super::*;
use std::io::Read;

pub(super) fn load() -> Result<Option<String>, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("导入测试数据")
        .add_filter("CSV 或 JSON", &["csv", "json"])
        .pick_file()
    else {
        return Ok(None);
    };
    let mut input = String::new();
    std::fs::File::open(path)
        .map_err(|_| "无法打开所选文件")?
        .take(8 * 1024 * 1024 + 1)
        .read_to_string(&mut input)
        .map_err(|_| "请使用 UTF-8 编码的 CSV 或 JSON 文件")?;
    if input.len() > 8 * 1024 * 1024 {
        return Err("数据集请限制在 8 MiB 内".into());
    }
    runner::dataset(&input)?;
    Ok(Some(input))
}

pub(super) fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    auto: &mut Automation,
    scene: &Scenario,
    project: &Project,
) {
    let x = area.x;
    let y = area.y + 15.;
    let right = area.right();
    let linked = !scene.dataset_id.is_empty();
    let active = project
        .datasets
        .iter()
        .enumerate()
        .find(|(_, d)| linked && d.id == scene.dataset_id);
    let mut choices = vec![("场景内嵌数据".into(), view(Action::Bind(None)))];
    choices.extend(project.datasets.iter().enumerate().map(|(i, d)| {
        (
            format!("{}   ·   {} 行", d.name, d.rows.len()),
            view(Action::Bind(Some(i))),
        )
    }));
    choices.push(("新建测试数据（静态）".into(), view(Action::NewDataset)));
    ui.text(r(x, y, 62., 34.), "数据来源", 13., MUTED, false);
    let picker = r(x + 70., y, (area.w - 256.).min(358.), 34.);
    ui.fill(picker, if ui.hover(picker) { PALE } else { BACK }, 10.);
    ui.border(picker, LINE, 10.);
    let name = if linked {
        active.map_or("引用已失效", |(_, d)| d.name.as_str())
    } else {
        "场景内嵌数据"
    };
    ui.icon(
        r(picker.x + 11., y + 9., 16., 16.),
        if linked { "database" } else { "file" },
        if linked { BLUE } else { ACCENT },
    );
    ui.text(
        r(picker.x + 36., y, picker.w - 63., 34.),
        name,
        13.3,
        INK,
        true,
    );
    ui.icon(r(picker.right() - 25., y + 9., 16., 16.), "down", MUTED);
    ui.hit(picker, A::Select(choices));
    let body = r(x, y + 51., area.w, area.h - 66.);
    if let Some((index, data)) = active {
        ui.button(
            r(right - 139., y, 139., 34.),
            "编辑静态数据",
            "edit",
            false,
            view(Action::Dataset(index)),
        );
        let error = auto
            .drafts
            .get(&Source::Dataset(data.id.clone()))
            .and_then(|d| d.error.as_ref());
        let (note, color) = if error.is_some() {
            (
                "当前静态数据格式有误，请先修正。下表显示最近有效内容。".into(),
                RED,
            )
        } else if data.rows.is_empty() {
            ("引用的静态数据为空，运行前请先添加数据。".into(), RED)
        } else {
            match auto.flow.planned(project, scene) {
                Ok(max) => (
                    format!(
                        "共 {} 行，最多发送 {max} 次请求。编辑数据会影响所有引用它的场景。",
                        data.rows.len()
                    ),
                    MUTED,
                ),
                Err(message) => (message, RED),
            }
        };
        ui.text(r(x, body.y, area.w, 24.), &note, 13., color, false);
        grid::table(
            ui,
            r(x, body.y + 32., area.w, body.h - 45.),
            auto,
            &data.rows,
        );
    } else if linked {
        empty(
            ui,
            body,
            "alert",
            "引用的测试数据不存在",
            "请在上方选择新的数据来源，原有内嵌数据仍保留。",
            None,
        );
    } else {
        if !scene.data.is_empty() {
            ui.button(
                r(right - 148., y, 148., 34.),
                "另存为静态数据",
                "database",
                false,
                view(Action::Promote),
            );
        }
        editor(ui, body, auto, Source::Scene(scene.id.clone()), &scene.data);
    }
}

pub(super) fn standalone(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    auto: &mut Automation,
    p: &Project,
    data: &Dataset,
    running: bool,
) {
    let x = area.x + MARGIN;
    let y = area.y + 14.;
    let right = area.right() - MARGIN;
    let w = right - x;
    ui.fill(r(x, y, 34., 34.), BLUE.alpha(0.09), 10.);
    ui.icon(r(x + 7., y + 7., 20., 20.), "database", BLUE);
    ui.text(r(x + 44., y, 163., 34.), "测试数据（静态）", 16., INK, true);
    let used = p
        .scenarios
        .iter()
        .filter(|s| s.dataset_id == data.id)
        .count();
    let mut choices = Vec::new();
    for (i, scene) in p.scenarios.iter().enumerate() {
        if scene.dataset_id == data.id {
            choices.push((format!("已引用  ·  {}", scene.name), A::Scene(i)));
        } else if scene.dataset_id.is_empty() && !data.rows.is_empty() {
            choices.push((
                format!("用于  ·  {}", scene.name),
                view(Action::UseInScene(i)),
            ));
        }
    }
    if !choices.is_empty() {
        let pos = right - 237. - if running { 94. } else { 0. };
        ui.button(
            r(pos, y, 135., 34.),
            &format!("引用场景  {used}"),
            "link",
            false,
            A::Select(choices),
        );
    }
    if running {
        ui.button(r(right - 185., y, 83., 34.), "停止", "stop", false, A::Run);
    }
    ui.button(r(right - 88., y, 88., 34.), "保存", "save", true, A::Save);
    ui.line(area.x, y + 47., area.w);
    let top = y + 63.;
    ui.text(r(x, top, 64., 34.), "数据名称", 13., MUTED, false);
    let name = r(x + 71., top, (w - 152.).min(326.), 34.);
    ui.fill(name, BACK, 10.);
    ui.border(name, LINE, 10.);
    ui.input(
        name,
        F::Auto(Field::DatasetName),
        &data.name,
        "填写测试数据名称",
        false,
        false,
    );
    ui.tool(
        r(name.right() + 8., top + 2., 30., 30.),
        "more",
        A::Select(vec![
            ("复制测试数据".into(), view(Action::Duplicate)),
            ("删除测试数据…".into(), view(Action::AskDelete)),
        ]),
        "测试数据操作",
    );
    if auto.delete_target.as_ref() == Some(&Source::Dataset(data.id.clone())) {
        let block = r(x, top + 49., w, 58.);
        ui.fill(block, RED.alpha(0.06), 12.);
        let message = if used > 0 {
            format!("已有 {used} 个场景引用此数据，请先在场景中切换数据来源。")
        } else {
            "确定删除这份静态测试数据？".into()
        };
        ui.text(
            r(x + 12., block.y, w - 206., block.h),
            &message,
            13.,
            INK,
            true,
        );
        let end = if used > 0 { right - 88. } else { right - 187. };
        ui.button(
            r(end, block.y + 12., 77., 34.),
            "取消",
            "",
            false,
            view(Action::CancelDelete),
        );
        if used == 0 {
            ui.button(
                r(right - 99., block.y + 12., 86., 34.),
                "删除",
                "trash",
                true,
                view(Action::ConfirmDelete),
            );
        }
        return;
    }
    let block = r(x, top + 55., w, area.bottom() - top - 55.);
    editor(
        ui,
        block,
        auto,
        Source::Dataset(data.id.clone()),
        &data.rows,
    );
}

fn editor(ui: &mut Ui<'_, '_>, area: Rect, auto: &mut Automation, key: Source, rows: &[Vars]) {
    let x = area.x;
    let y = area.y;
    let right = area.right();
    let shared = matches!(key, Source::Dataset(_));
    let invalid = auto.drafts.get(&key).is_some_and(|d| d.error.is_some());
    let bar = r(x, y, 180., 33.);
    ui.fill(bar, BACK, 12.);
    let active = usize::from(auto.table);
    let pill = ui.slide(
        "automation-table",
        r(3. + 87. * active as f32, 3., 87., 27.),
    );
    ui.glass(r(x + pill.x, y + pill.y, pill.w, pill.h), 10.);
    for (i, label) in ["源数据", "表格编辑"].iter().enumerate() {
        let b = r(x + 3. + 87. * i as f32, y + 3., 87., 27.);
        ui.center(
            b,
            label,
            12.5,
            if i == active { ACCENT } else { MUTED },
            i == active,
        );
        if i != active {
            ui.hit(b, view(Action::ToggleTable));
        }
    }
    if auto.table && rows.iter().any(|r| !r.is_empty()) {
        ui.button(
            r(x + 192., y, 110., 33.),
            "添加一行",
            "plus",
            false,
            view(Action::NewRow),
        );
    }
    ui.button(
        r(right - 226., y, 111., 33.),
        "导入文件",
        "upload",
        false,
        view(Action::ImportData),
    );
    let (label, icon, action) = if invalid {
        ("撤销错误", "refresh", Action::RevertData)
    } else {
        ("转 JSON", "braces", Action::FormatJson)
    };
    ui.button(
        r(right - 107., y, 107., 33.),
        label,
        icon,
        false,
        view(action),
    );
    let note = if auto.table {
        "点击单元格编辑数据。表格修改会转换为 JSON，新增列或删除行请切换至源数据。"
    } else if shared {
        "粘贴含表头的 CSV 或 JSON 对象数组。修改将同步到所有引用此数据的场景。"
    } else {
        "支持带表头的 CSV 或 JSON 对象数组。每行执行一轮，留空使用环境变量执行一轮。"
    };
    ui.text(r(x, y + 43., area.w, 24.), note, 12.8, MUTED, false);
    let content = r(x, y + 77., area.w, (area.h - 155.).max(45.));
    if auto.table {
        grid::table(ui, content, auto, rows);
    } else {
        let draft = auto.drafts.entry(key.clone()).or_insert_with(|| Draft {
            text: if rows.is_empty() {
                String::new()
            } else {
                grid::as_text(rows)
            },
            error: None,
        });
        ui.fill(content, BACK.alpha(0.8), 12.);
        ui.border(content, if invalid { RED.alpha(0.6) } else { LINE }, 12.);
        let field = if shared {
            Field::DatasetRows
        } else {
            Field::Data
        };
        ui.input(
            content.inset(5., 5.),
            F::Auto(field),
            &draft.text,
            "sku,qty,expectedTotal",
            true,
            false,
        );
    }
    let top = content.bottom() + 9.;
    let (message, color, icon) =
        if let Some(error) = auto.drafts.get(&key).and_then(|d| d.error.as_ref()) {
            (error.clone(), RED, "alert")
        } else if !rows.is_empty() {
            (
                format!("已识别 {} 行测试数据", rows.len()),
                GREEN,
                "check_circle",
            )
        } else if shared {
            ("尚无数据，添加数据行后可供场景引用".into(), MUTED, "info")
        } else {
            ("使用当前环境的变量，执行一轮".into(), GREEN, "check_circle")
        };
    ui.icon(r(x, top + 5., 16., 16.), icon, color);
    ui.text(
        r(x + 23., top, area.w - 24., 26.),
        &message,
        13.,
        color,
        true,
    );
    ui.text(
        r(x, top + 30., area.w, 24.),
        "用 {{列名}} 引用本行变量。请将私密值放在环境中，不要直接粘贴到数据表。",
        12.3,
        SOFT,
        false,
    );
}
