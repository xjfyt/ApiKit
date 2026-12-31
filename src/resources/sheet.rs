use super::*;
use crate::dialogs::frame;

fn prompt(u: &mut Ui, d: &Draft, prompt: Prompt) {
    let (label, message, action) = match prompt {
        Prompt::Remove => (
            "删除",
            "将移除已保存的内容，当前修改也会丢失。",
            Action::Remove,
        ),
        Prompt::Discard => ("放弃修改", "未保存的内容将丢失。", Action::Discard),
    };
    let area = frame(u, 446., 204.).inset(24., 23.);
    let icon = r(area.x, area.y, 38., 38.);
    u.fill(icon, RED.alpha(0.09), 12.);
    u.icon(icon.inset(8., 8.), "alert", RED);
    u.text(
        r(icon.right() + 12., area.y, area.w - 58., 38.),
        &format!("确认{label}？"),
        17.,
        INK,
        true,
    );
    let name = if prompt == Prompt::Remove {
        &d.initial.name
    } else {
        &d.input.name
    };
    let mut title = d.kind.label().to_owned();
    if !name.trim().is_empty() {
        title.push_str(" · ");
        title.push_str(name.trim());
    }
    u.text(r(area.x, area.y + 50., area.w, 22.), &title, 14., INK, true);
    u.text(
        r(area.x, area.y + 76., area.w, 22.),
        message,
        13.,
        MUTED,
        false,
    );
    let b = r(area.right() - 104., area.bottom() - 35., 104., 35.);
    u.button(
        r(b.x - 107., b.y, 96., b.h),
        "继续编辑",
        "",
        false,
        A::Dismiss,
    );
    u.gradient(b, 13., Color::hex(0xe96b75), RED, 165.);
    if u.hover(b) {
        u.fill(b, WHITE.alpha(0.12), 13.);
    }
    u.center(b, label, 13.4, WHITE, true);
    u.hit(b, act(action));
}

fn tabs(u: &mut Ui, b: Rect, preview: bool) {
    u.fill(b, LINE.alpha(0.60), 10.);
    let segments = b.inset(3., 3.);
    let width = segments.w / 2.;
    let selected = u.slide(
        "resource-tabs",
        r(
            segments.x + if preview { width } else { 0. },
            segments.y,
            width,
            segments.h,
        ),
    );
    u.glass(selected, 8.);
    for (index, title) in ["编辑", "预览"].into_iter().enumerate() {
        let active = preview == (index == 1);
        let tab = r(
            segments.x + index as f32 * width,
            segments.y,
            width,
            segments.h,
        );
        u.center(
            tab,
            title,
            12.8,
            if active || u.hover(tab) {
                ACCENT
            } else {
                MUTED
            },
            active,
        );
        u.hit(tab, act(Action::Preview(index == 1)));
    }
}

fn surface(u: &mut Ui, b: Rect) {
    u.fill(b, WHITE.alpha(0.92), 11.);
    u.border(b, if u.hover(b) { ACCENT.alpha(0.33) } else { LINE }, 11.);
}

pub(crate) fn draw(u: &mut Ui, w: &mut Work) {
    let Some(d) = &mut w.resources.draft else {
        return;
    };
    if let Some(question) = d.prompt {
        prompt(u, d, question);
        return;
    }
    let bounds = u.f.bounds();
    let module = d.kind == Kind::Module;
    let (width, height) = if module { (604., 436.) } else { (880., 690.) };
    let area = frame(u, (bounds.w - 62.).min(width), (bounds.h - 58.).min(height)).inset(24., 21.);
    let badge = r(area.x, area.y, 36., 36.);
    let tint = match d.kind {
        Kind::Doc => BLUE,
        Kind::Module => ACCENT,
        Kind::Model => GREEN,
    };
    u.gradient(badge, 12., tint.mix(WHITE, 0.30), tint, 148.);
    u.icon(badge.inset(8., 8.), d.kind.icon(), WHITE);
    let title = format!(
        "{}{}",
        if d.key.is_some() { "编辑" } else { "新建" },
        d.kind.label()
    );
    u.text(
        r(badge.right() + 11., badge.y, area.w - 95., badge.h),
        &title,
        17.,
        INK,
        true,
    );
    u.tool(
        r(area.right() - 30., area.y + 3., 30., 30.),
        "close",
        A::Dismiss,
        "关闭",
    );

    let name_width = if module { area.w } else { area.w * 0.60 };
    u.text(
        r(area.x, area.y + 51., name_width, 21.),
        "名称",
        13.,
        MUTED,
        true,
    );
    let input = r(area.x, area.y + 77., name_width, 35.);
    let hint = match d.kind {
        Kind::Doc => "例如，接口接入指南",
        Kind::Model => "例如，Order",
        Kind::Module => "例如，订单服务",
    };
    surface(u, input);
    u.input(
        input.inset(2., 2.),
        F::Resource(Field::Name),
        &d.input.name,
        hint,
        false,
        false,
    );
    if !module {
        let b = r(
            input.right() + 16.,
            input.y,
            area.w - name_width - 16.,
            input.h,
        );
        u.text(r(b.x, area.y + 51., b.w, 21.), "所属模块", 13., MUTED, true);
        let p = &w.projects[w.project];
        let value = module_name(p, &d.input.module);
        surface(u, b);
        u.icon(r(b.x + 10., b.y + 9., 17., 17.), "layers", MUTED);
        u.text(r(b.x + 34., b.y, b.w - 65., b.h), value, 13.3, INK, false);
        u.icon(r(b.right() - 24., b.y + 10., 15., 15.), "down", MUTED);
        u.hit(b, A::Select(modules(p, &d.input.module, Action::Move)));
    }

    let (heading, placeholder) = match d.kind {
        Kind::Doc => (
            "Markdown",
            "使用 Markdown 编写说明，支持标题、列表、表格和代码块",
        ),
        Kind::Model => ("JSON Schema", "输入 JSON Schema 定义"),
        Kind::Module => ("模块说明", "描述模块职责及使用方式（可选）"),
    };
    let bar_y = input.bottom() + 11.;
    u.text(
        r(area.x, bar_y, area.w - 136., 32.),
        heading,
        13.,
        MUTED,
        true,
    );
    tabs(
        u,
        r(area.right() - 126., bar_y, 126., 32.),
        d.preview.is_some(),
    );
    if d.kind == Kind::Model && d.preview.is_none() {
        u.button(
            r(area.right() - 247., bar_y, 108., 32.),
            "字段设计",
            "layers",
            false,
            A::Schema(crate::schema::Action::Open),
        );
    }
    let panel = r(area.x, bar_y + 39., area.w, area.bottom() - bar_y - 125.);
    surface(u, panel);
    if let Some(source) = &d.preview {
        if source.trim().is_empty() {
            u.center(panel, "尚未填写正文", 13., SOFT, false);
        } else {
            d.layout
                .draw(u, panel.inset(14., 9.), source, &mut w.dialog_y, false);
        }
    } else {
        u.input(
            panel.inset(3., 3.),
            F::Resource(Field::Body),
            &d.input.body,
            placeholder,
            true,
            false,
        );
    }
    let message = r(area.x, panel.bottom() + 6., area.w, 30.);
    if w.banner.is_empty() {
        let tip = match d.kind {
            Kind::Model => "同一项目内模型名唯一。预览展示字段、类型和必填项。",
            Kind::Doc => "请勿写入访问令牌、密码或其他私密数据。",
            Kind::Module => "模块内可管理独立的接口目录、文档和模型。",
        };
        u.text(message, tip, 12., MUTED, false);
    } else {
        u.fill(message, RED.alpha(0.085), 8.);
        u.icon(r(message.x + 8., message.y + 7., 16., 16.), "alert", RED);
        u.text(
            r(message.x + 31., message.y, message.w - 38., message.h),
            &w.banner,
            12.5,
            RED,
            false,
        );
        if u.hover(message) {
            u.io.hint.clone_from(&w.banner);
        }
    }
    let y = area.bottom() - 35.;
    if d.key.is_some() {
        let remove = r(area.x, y, 72., 35.);
        if u.hover(remove) {
            u.fill(remove, RED.alpha(0.09), 12.);
        }
        u.icon(r(remove.x + 9., y + 9., 17., 17.), "trash", RED);
        u.text(r(remove.x + 32., y, 38., 35.), "删除", 13., RED, true);
        u.hit(remove, act(Action::AskRemove));
    }
    u.button(
        r(area.right() - 202., y, 88., 35.),
        "取消",
        "",
        false,
        A::Dismiss,
    );
    u.button(
        r(area.right() - 102., y, 102., 35.),
        "保存",
        "save",
        true,
        A::Confirm,
    );
}
