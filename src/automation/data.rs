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

pub(super) fn draw(ui: &mut Ui<'_, '_>, area: Rect, auto: &mut Automation, scene: &Scenario) {
    let draft = auto
        .drafts
        .entry(scene.id.clone())
        .or_insert_with(|| Draft {
            text: if scene.data.is_empty() {
                String::new()
            } else {
                serde_json::to_string_pretty(&scene.data).unwrap_or_default()
            },
            error: None,
        });
    let x = area.x;
    let y = area.y;
    let w = area.w;
    let right = area.right();
    ui.text(r(x, y + 15., w - 241., 34.), &scene.name, 16., INK, true);
    ui.button(
        r(right - 229., y + 15., 111., 33.),
        "导入文件",
        "upload",
        false,
        view(Action::ImportData),
    );
    if draft.error.is_some() {
        ui.button(
            r(right - 108., y + 15., 108., 33.),
            "撤销错误",
            "refresh",
            false,
            view(Action::RevertData),
        );
    } else {
        ui.button(
            r(right - 108., y + 15., 108., 33.),
            "转 JSON",
            "braces",
            false,
            view(Action::FormatJson),
        );
    }
    ui.text(
        r(x, y + 55., w, 25.),
        "支持带表头的 CSV 或 JSON 对象数组。每行运行一次，留空运行一轮。",
        13.,
        MUTED,
        false,
    );
    let ed = r(x, y + 94., w, (area.h - 187.).max(60.));
    ui.fill(ed, BACK.alpha(0.8), 12.);
    ui.border(
        ed,
        if draft.error.is_some() {
            RED.alpha(0.6)
        } else {
            LINE
        },
        12.,
    );
    ui.input(
        ed.inset(5., 5.),
        F::Auto(Field::Data),
        &draft.text,
        "sku,qty,expectedTotal",
        true,
        false,
    );
    let msg_y = ed.bottom() + 11.;
    let (msg, color, icon) = if let Some(err) = &draft.error {
        (err.clone(), RED, "alert")
    } else {
        let n = scene.data.len();
        let summary = if n > 0 {
            format!("已识别 {n} 行数据    ·    每轮 {} 步", scene.steps.len())
        } else {
            "使用当前环境的变量，执行一轮".into()
        };
        (summary, GREEN, "check_circle")
    };
    ui.icon(r(x, msg_y + 5., 16., 16.), icon, color);
    ui.text(r(x + 23., msg_y, w - 24., 26.), &msg, 13., color, true);
    ui.text(
        r(x, msg_y + 31., w, 24.),
        "用 {{列名}} 引用本行变量。请将私密值放在环境中，不要直接粘贴到数据表。",
        12.3,
        SOFT,
        false,
    );
}
