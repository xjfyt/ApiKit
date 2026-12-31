use super::*;
use apikit_core::store;

const SOURCES: &[(&str, &str)] = &[
    ("status", "状态码"),
    ("json", "JSON"),
    ("header", "响应头"),
    ("body", "响应正文"),
    ("time", "耗时 (ms)"),
];
const OPERATORS: &[(&str, &str)] = &[
    ("eq", "等于"),
    ("ne", "不等于"),
    ("gt", "大于"),
    ("lt", "小于"),
    ("contains", "包含"),
    ("exists", "存在"),
    ("type", "类型"),
    ("capture", "提取变量"),
];

fn supports(source: &str, op: &str) -> bool {
    match source {
        "json" => true,
        "status" | "time" => matches!(op, "eq" | "ne" | "lt" | "gt" | "capture"),
        "header" => op != "type",
        _ => matches!(op, "eq" | "ne" | "contains" | "capture"),
    }
}

pub(super) fn source(rule: &mut Rule, source: &str) {
    if rule.source == source {
        return;
    }
    rule.source = source.into();
    rule.path = if source == "json" {
        "$.".into()
    } else {
        String::new()
    };
    if !supports(source, &rule.op) {
        rule.op = "eq".into();
    }
    if rule.op != "capture" {
        rule.expected = match source {
            "status" => "200".into(),
            "time" => "1000".into(),
            _ => String::new(),
        };
    }
}

pub(super) fn compare(rule: &mut Rule, op: &str) {
    if op == rule.op {
        return;
    }
    if op == "capture" || op == "exists" || rule.op == "capture" {
        rule.expected.clear();
    }
    if op != "capture" && rule.op == "capture" {
        rule.capture.clear();
    }
    rule.op = op.into();
}

pub(super) fn height(len: usize) -> f32 {
    TITLE
        + if len == 0 {
            93.
        } else {
            HEAD + ROW * len as f32 + 39.
        }
}

fn dropdown(
    ui: &mut Ui<'_, '_>,
    rect: Rect,
    items: &'static [(&str, &str)],
    value: &str,
    action: impl Fn(&'static str) -> Option<Action>,
) {
    let name = items
        .iter()
        .find(|(key, _)| *key == value)
        .map_or("请选择", |(_, s)| *s);
    if ui.hover(rect) {
        ui.fill(rect, PALE, 6.);
    }
    ui.text(
        r(rect.x + 8., rect.y, (rect.w - 27.).max(0.), rect.h),
        name,
        13.,
        INK,
        false,
    );
    ui.icon(
        r(rect.right() - 19., rect.y + (rect.h - 14.) / 2., 14., 14.),
        "down",
        SOFT,
    );
    ui.hit(
        rect,
        A::Select(
            items
                .iter()
                .filter_map(|(k, name)| action(k).map(|a| ((*name).into(), A::Req(a))))
                .collect(),
        ),
    );
}

pub(super) fn draw(ui: &mut Ui<'_, '_>, area: Rect, rows: &[Rule]) {
    let x = area.x;
    let width = area.w;
    if area.y + TITLE >= ui.clip.y {
        title(ui, area, "响应断言与提取");
        for (label, capture, left) in [("添加断言", false, 207.), ("提取变量", true, 98.)] {
            let btn = r(area.right() - left, area.y + 6., 98., 30.);
            ui.button(btn, label, "plus", false, A::Req(Action::AddRule(capture)));
        }
    }
    let y = area.y + TITLE;
    if rows.is_empty() {
        let empty = r(x, y, width, 82.);
        ui.fill(empty, PAPER.alpha(0.65), 10.);
        ui.border(empty, LINE, 10.);
        ui.center(
            r(x, y + 15., width, 23.),
            "发送后自动校验响应",
            13.5,
            INK,
            true,
        );
        ui.center(
            r(x, y + 41., width, 23.),
            "可检查状态码、响应头和正文，或提取变量供后续测试步骤使用。",
            12.5,
            MUTED,
            false,
        );
        return;
    }

    let top = y + HEAD;
    let h = HEAD + ROW * rows.len() as f32;
    let first = ((ui.clip.y - top) / ROW).floor().max(0.) as usize;
    let stop = (((ui.clip.bottom() - top) / ROW).ceil().max(0.) as usize).min(rows.len());
    let inner = width - 38.;
    let path = (x + (inner * 0.175).max(89.)).round();
    let op = (x + inner * 0.452).round();
    let expected = (op + (inner * 0.178).max(86.)).round();
    let end = area.right() - 38.;
    if y + HEAD >= ui.clip.y {
        ui.fill(r(x, y, width, HEAD), PAPER, 8.);
        ui.fill(r(x, y + HEAD * 0.5, width, HEAD * 0.5), PAPER, 0.);
        for (left, right, name) in [
            (x, path, "检查对象"),
            (path, op, "字段路径 / 名称"),
            (op, expected, "操作"),
            (expected, end, "期望值 / 提取变量名"),
        ] {
            ui.text(
                r(left + 10., y, (right - left - 12.).max(0.), HEAD),
                name,
                12.5,
                MUTED,
                false,
            );
        }
        ui.line(x, y + HEAD, width);
    }

    for (i, rule) in rows.iter().enumerate().take(stop).skip(first) {
        let y = top + ROW * i as f32;
        let item = |left: f32, right: f32| {
            r(
                left + 2.,
                y + 2.,
                (right - left - 4.0_f32).max(0.),
                ROW - 4.,
            )
        };
        if ui.hover(r(x, y, width, ROW)) {
            ui.fill(
                r(x + 1., y + 1., width - 2., ROW - 2.),
                ACCENT.alpha(0.035),
                6.,
            );
        }
        dropdown(ui, item(x, path), SOURCES, &rule.source, |key| {
            Some(Action::Source(i, key))
        });
        if matches!(rule.source.as_str(), "header" | "json") {
            ui.input(
                item(path, op),
                F::Req(Field::Path(i)),
                &rule.path,
                if rule.source == "json" {
                    "$.data.id"
                } else {
                    "Content-Type"
                },
                false,
                false,
            );
        } else {
            ui.text(item(path, op).inset(8., 0.), "—", 12., SOFT, false);
        }
        dropdown(ui, item(op, expected), OPERATORS, &rule.op, |key| {
            supports(&rule.source, key).then_some(Action::Compare(i, key))
        });
        let cell = item(expected, end);
        match rule.op.as_str() {
            "exists" => ui.text(cell.inset(8., 0.), "无需填写", 12., SOFT, false),
            "capture" => {
                let key = if rule.capture.is_empty() {
                    rule.expected.as_str()
                } else {
                    &rule.capture
                };
                ui.input(
                    cell,
                    F::Req(Field::Capture(i)),
                    key,
                    "变量名，如 itemId",
                    false,
                    false,
                );
            }
            _ => {
                let hint = if rule.op == "type" {
                    "string / number / boolean"
                } else {
                    "期望值或 {{variable}}"
                };
                ui.input(
                    cell,
                    F::Req(Field::Expected(i)),
                    &rule.expected,
                    hint,
                    false,
                    store::sensitive(&rule.path),
                );
            }
        }
        let mut options = vec![];
        if i > 0 {
            options.push(("上移".into(), A::Req(Action::MoveRule(i, true))));
        }
        if i + 1 < rows.len() {
            options.push(("下移".into(), A::Req(Action::MoveRule(i, false))));
        }
        options.push(("删除此项".into(), A::Req(Action::RemoveRule(i))));
        ui.tool(
            r(end + 5., y + 3., 28., 28.),
            "more",
            A::Select(options),
            "规则操作",
        );
        if i + 1 < rows.len() {
            ui.line(x + 1., y + ROW, width - 2.);
        }
    }
    for edge in [path, op, expected, end] {
        ui.fill(r(edge, y + 1., 1., h - 2.), LINE.alpha(0.8), 0.);
    }
    ui.border(r(x, y, width, h), LINE, 8.);
    ui.text(
        r(x, y + h + 3., width, 30.),
        "JSON 路径示例   $.items[0].id     ·     字符串数字使用双引号，如 \"42\"。",
        12.,
        SOFT,
        false,
    );
}
