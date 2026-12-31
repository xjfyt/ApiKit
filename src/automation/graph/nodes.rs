use super::*;
use apikit_core::Request;

pub(super) fn fit<'a>(
    ui: &mut Ui,
    title: &'a str,
    width: f32,
    size: f32,
) -> std::borrow::Cow<'a, str> {
    let line = title.split(['\r', '\n']).next().unwrap_or_default();
    folio_cpui::truncate_end(
        &line[..line.floor_char_boundary(line.len().min(1024))],
        (width - 3.).max(1.),
        |t| ui.width(t, size),
    )
}

pub(super) fn edit(ui: &mut Ui, b: Rect, i: usize, hint: &str) {
    let hover = ui.hover(b);
    let heat = ui.io.motion.heat(b, hover);
    if heat > 0. {
        ui.border(b, ACCENT.alpha(0.7 * heat), 13.);
        ui.fill(b, ACCENT.alpha(0.05 * heat), 13.);
    }
    if hover {
        ui.io.hint = hint.to_owned();
    }
    ui.hit(b, view(Action::GraphStep(i)));
}

pub(super) fn chip(
    ui: &mut Ui,
    cx: f32,
    y: f32,
    max: f32,
    title: &str,
    icon: &str,
    color: Color,
) -> Rect {
    let title = fit(ui, title, max - 48., 12.5);
    let width = (ui.width(&title, 12.5) + 48.).min(max);
    let b = r(cx - width / 2., y, width, CAP);
    ui.fill(b, WHITE, 14.);
    ui.fill(b, color.alpha(0.095), 14.);
    ui.border(b, color.alpha(0.23), 14.);
    ui.icon(r(b.x + 11., y + 6., 16., 16.), icon, color);
    ui.text(r(b.x + 32., y, b.w - 38., b.h), &title, 12.5, color, true);
    b
}

pub(super) fn terminal(ui: &mut Ui, x: f32, y: f32, start: bool, s: Spacing) {
    if y - s.gap > ui.clip.bottom() || y + CAP < ui.clip.y {
        return;
    }
    if start {
        chip(ui, x, y, 100., "开始", "play", GREEN);
    } else {
        edges::down(ui, x, y, s);
        chip(ui, x, y, 100., "结束", "stop", MUTED);
    }
}

pub(super) fn condition(opt: &StepOptions) -> String {
    // Comparison values can be private. Only show the key and operator.
    let (variable, key) = if opt.op == "groups" {
        match opt.groups.as_slice() {
            [items] if items.len() == 1 => (&items[0].variable, items[0].op.as_str()),
            [items] => return format!("满足全部 {} 条条件", items.len()),
            groups => return format!("任意一组成立   ·   {} 组", groups.len()),
        }
    } else {
        (&opt.variable, opt.op.as_str())
    };
    if variable.trim().is_empty() || variable.len() > 256 {
        return "条件待设置".into();
    }
    let label = flow::OPERATORS
        .iter()
        .find(|(op, _)| *op == key)
        .map_or("判断", |(_, label)| *label);
    let target = if flow::compare(key) { "设定值" } else { "" };
    format!("{} {label}{target}", variable.trim())
}

fn details(req: &Request, opt: &StepOptions) -> String {
    let mut items = vec![];
    if opt.repeat > 1 {
        items.push(format!("执行 {} 次", opt.repeat));
    }
    if opt.delay_ms > 0 {
        items.push(format!("等待 {} ms", opt.delay_ms));
    }
    let captures = req
        .rules
        .iter()
        .filter(|rule| !runner::capture_name(rule).is_empty())
        .count();
    let assertions = req.rules.iter().filter(|rule| rule.op != "capture").count();
    if assertions > 0 {
        items.push(format!("{assertions} 断言"));
    }
    if captures > 0 {
        items.push(format!("{captures} 提取"));
    }
    if req.validate_response {
        items.push("校验响应".to_owned());
    }
    if items.is_empty() {
        "执行 1 次".into()
    } else {
        items.join("  ·  ")
    }
}

pub(super) struct Data<'a> {
    pub project: &'a Project,
    pub scene: &'a Scenario,
    pub editor: &'a flow::Editor,
}

impl Data<'_> {
    pub fn branch(&self, ui: &mut Ui, band: Rect, row: &Row, s: Spacing) {
        let opt = &self.scene.options[row.i];
        let cx = band.x + band.w / 2.;
        let color = if opt.disabled { SOFT } else { BLUE };
        let header = chip(
            ui,
            cx,
            band.y,
            band.w - 12.,
            &condition(opt),
            "filter",
            color,
        );
        edit(ui, header, row.i, "编辑执行条件");
        let width = (band.w - 24.) / 2.;
        let left = r(band.x, band.y + s.fork, width, s.card);
        let right = r(band.right() - width, left.y, width, s.card);
        let yes = if opt.disabled { SOFT } else { GREEN };
        let no = if opt.disabled {
            SOFT
        } else {
            Color::hex(0xb46113)
        };
        let pass = edges::lane(ui, band, left.x + width / 2., yes, "IF  满足", s);
        let fail = edges::lane(
            ui,
            band,
            right.x + width / 2.,
            no,
            if row.fallback {
                "ELSE  否则"
            } else {
                "未满足"
            },
            s,
        );
        edit(ui, pass, row.i, "编辑条件成立时执行的步骤");
        self.card(ui, left, row.i, false);
        if row.fallback {
            edit(ui, fail, row.i + 1, "编辑条件不成立时执行的步骤");
            self.card(ui, right, row.i + 1, opt.disabled);
        } else {
            ui.fill(right, WHITE.alpha(0.38), 13.);
            ui.border(right, SOFT.alpha(0.35), 13.);
            ui.center(right, "跳过此步", 12.5, MUTED, false);
        }
    }

    pub fn card(&self, ui: &mut Ui, b: Rect, i: usize, inactive: bool) {
        let req = self
            .project
            .requests
            .iter()
            .find(|q| q.id == self.scene.steps[i]);
        let default = StepOptions::default();
        let opt = self.scene.options.get(i).unwrap_or(&default);
        let error = self.editor.issue(self.scene, i);
        let disabled = opt.disabled || inactive;
        let (text, status) = match req {
            None => ("请重新添加步骤".into(), RED),
            Some(_) if error.is_some() => ("执行规则待修正".into(), RED),
            Some(_) if opt.disabled => ("已停用".into(), SOFT),
            Some(_) if inactive => ("IF 已停用，跳过此步".into(), SOFT),
            Some(q) => (details(q, opt), MUTED),
        };
        let color = if disabled {
            SOFT
        } else {
            req.map_or(RED, |q| method_color(&q.method))
        };
        let mid = b.y + b.h / 2.;
        ui.glass(b, 13.);
        if req.is_none() || error.is_some() {
            ui.border(b, RED.alpha(0.42), 13.);
        }
        let step = r(b.x + 12., mid - 14., 28., 28.);
        let tint = if disabled { SOFT } else { ACCENT };
        ui.fill(step, tint.alpha(0.10), 14.);
        ui.center(
            step,
            &(i + 1).to_string(),
            if i < 999 { 12. } else { 8.5 },
            tint,
            true,
        );
        let x = step.right() + 10.;
        let width = b.right() - x - 25.;
        let title = match req {
            Some(q) if q.name.trim().is_empty() => "未命名接口",
            Some(q) => &q.name,
            None => "接口已移除",
        };
        let name = fit(ui, title, width, 13.5);
        ui.text(
            r(x, mid - 23., width, 21.),
            &name,
            13.5,
            if disabled { SOFT } else { INK },
            true,
        );
        let method = req.map_or("HTTP", |q| q.method.as_str());
        let w = (ui.width(method, 10.5) + 14.).min(69.).min(width);
        let badge = r(x, mid + 3., w, 18.);
        ui.fill(badge, color.alpha(0.1), 5.);
        ui.center(badge, method, 10.5, color, true);
        let meta = r(badge.right() + 8., mid + 1., width - w - 8., 22.);
        let short = fit(ui, &text, meta.w, 11.5);
        ui.text(meta, &short, 11.5, status, false);
        ui.icon(r(b.right() - 23., mid - 8., 16., 16.), "right", SOFT);
        let hint =
            error.unwrap_or_else(|| format!("第 {} 步 · {name} · {text}，点击编辑执行规则", i + 1));
        edit(ui, b, i, &hint);
    }
}
