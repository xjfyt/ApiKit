use super::*;
use crate::dialogs::frame;
use tree::Node;

const ROW: f32 = 41.;

pub fn draw(u: &mut Ui, w: &mut Work, bounds: Rect) {
    let Some(d) = w.schema.draft.as_mut() else {
        return;
    };
    if let Some(prompt) = &d.prompt {
        return question(u, prompt);
    }
    let area = frame(u, (bounds.w - 64.).min(1004.), (bounds.h - 64.).min(695.)).inset(23., 21.);
    let badge = r(area.x, area.y, 39., 39.);
    u.gradient(badge, 13., ACCENT.mix(WHITE, 0.26), ACCENT, 145.);
    u.icon(badge.inset(8., 8.), "layers", WHITE);
    let tabs = r(area.right() - 224., area.y + 3., 179., 33.);
    let infer = r(tabs.x - 137., tabs.y, 125., tabs.h);
    let side = d.request.as_ref().map(|(_, side)| *side);
    let can_infer = side.is_some() && d.preview.is_none();
    let left = badge.right() + 12.;
    let width = if can_infer || d.preview.is_some() {
        infer.x
    } else {
        tabs.x
    } - left
        - 12.;
    u.text(r(left, area.y - 1., width, 21.), "字段设计", 17., INK, true);
    let target = match side {
        Some(Side::Request) => "请求体结构",
        Some(Side::Response) => "响应结构",
        None => "数据模型",
    };
    u.text(
        r(left, area.y + 22., width, 18.),
        &format!("{target}  ·  {}", d.title),
        12.3,
        MUTED,
        false,
    );
    if can_infer {
        let (label, hint) = if side == Some(Side::Request) {
            (
                "从正文生成",
                "根据当前 JSON 请求正文生成可选字段，不带入正文值",
            )
        } else {
            ("从示例生成", "根据响应示例生成可选字段，仅提取名称与结构")
        };
        u.button(infer, label, "bolt", false, act(Action::Infer));
        if u.hover(infer) {
            u.io.hint = hint.into();
        }
    } else if d.preview.is_some() {
        u.button(infer, "复制 JSON", "copy", false, act(Action::Copy));
    }
    switch(u, tabs, d.preview.is_some());
    u.tool(
        r(area.right() - 31., tabs.y + 1., 31., 31.),
        "close",
        A::Dismiss,
        "关闭字段设计",
    );

    let panel = r(area.x, area.y + 58., area.w, area.h - 114.);
    u.fill(panel, WHITE.alpha(0.94), 13.);
    if let Some(editor) = &mut d.preview {
        let content = panel.inset(12., 12.);
        let (x, y) = u.io.cursor;
        if std::mem::take(&mut d.fold) && content.contains(x, y) && editor.gutter_hit(x) {
            editor.click(x, y, false);
        }
        editor.draw(u.f, content, 13., true, false, false);
        // Reuse the editor's gutter geometry, including extra line-number
        // digits. The rest of the preview remains read-only.
        let mut gutter = content;
        gutter.w = editor.gutter_right() - content.x;
        u.hit(gutter, act(Action::Fold));
    } else {
        fields(u, d, panel);
    }
    u.border(panel, LINE, 13.);
    let button = r(area.right() - 133., area.bottom() - 36., 133., 36.);
    u.button(button, "应用到草稿", "check", true, act(Action::Apply));
    u.button(
        r(button.x - 91., button.y, 80., 36.),
        "取消",
        "",
        false,
        A::Dismiss,
    );
    let note = r(area.x + 1., button.y, button.x - area.x - 105., 36.);
    if !w.banner.is_empty() {
        u.text(note, &w.banner, 12.8, RED, false);
    } else {
        let help = if d.tree.protected {
            "结构存在字段依赖，请在源码中重命名或删除原有字段"
        } else if d.tree.root.locked() {
            "引用及复合结构请在源码中编辑"
        } else {
            "仅更新当前草稿，返回后可继续编辑并保存"
        };
        u.text(
            note,
            &format!("{} 个节点   ·   {help}", d.tree.root.len()),
            12.3,
            MUTED,
            false,
        );
    }
}

fn switch(u: &mut Ui, b: Rect, preview: bool) {
    u.fill(b, LINE.alpha(0.65), 11.);
    let inner = b.inset(3., 3.);
    let tab = |idx: usize| {
        r(
            inner.x + inner.w * 0.5 * idx as f32,
            inner.y,
            inner.w * 0.5,
            inner.h,
        )
    };
    let selected = u.slide("schema-tabs", tab(usize::from(preview)));
    u.glass(selected, 9.);
    for (idx, label) in ["字段树", "JSON 预览"].into_iter().enumerate() {
        let active = idx == usize::from(preview);
        let cell = tab(idx);
        u.center(
            cell,
            label,
            12.6,
            if active || u.hover(cell) {
                ACCENT
            } else {
                MUTED
            },
            active,
        );
        u.hit(cell, act(Action::Preview(idx == 1)));
    }
}

fn question(u: &mut Ui, prompt: &Prompt) {
    let (message, help, accept) = match prompt {
        Prompt::Remove(_) => ("移除这个字段？", "子字段及其约束也会一并移除。", "移除字段"),
        Prompt::Discard => (
            "放弃字段修改？",
            "原有草稿不受影响，未应用的字段修改将丢失。",
            "放弃修改",
        ),
        Prompt::Replace(_) => (
            "重新生成字段？",
            "会替换当前结构和约束，新字段默认为可选。",
            "重新生成",
        ),
    };
    let area = frame(u, 448., 207.).inset(23., 23.);
    let badge = r(area.x, area.y, 38., 38.);
    let tint = if matches!(prompt, Prompt::Replace(_)) {
        ACCENT
    } else {
        RED
    };
    u.fill(badge, tint.alpha(0.10), 12.);
    u.icon(badge.inset(8., 8.), "alert", tint);
    u.text(
        r(badge.right() + 11., badge.y, area.w - 58., badge.h),
        message,
        16.8,
        INK,
        true,
    );
    u.text(
        r(area.x, area.y + 58., area.w, 25.),
        help,
        13.3,
        MUTED,
        false,
    );
    let b = r(area.right() - 106., area.bottom() - 35., 106., 35.);
    u.button(
        r(b.x - 115., b.y, 104., b.h),
        "继续编辑",
        "",
        false,
        A::Dismiss,
    );
    u.gradient(b, 12., tint.mix(WHITE, 0.19), tint, 150.);
    if u.hover(b) {
        u.fill(b, WHITE.alpha(0.12), 12.);
    }
    u.center(b, accept, 13.4, WHITE, true);
    u.hit(b, act(Action::Accept));
}

fn flatten<'a>(node: &'a Node, rows: &mut Vec<&'a Node>) {
    rows.push(node);
    if node.open {
        for child in &node.children {
            flatten(child, rows);
        }
    }
}

fn fields(u: &mut Ui, d: &mut Draft, panel: Rect) {
    let head = r(panel.x + 12., panel.y, panel.w - 24., 37.);
    let kind = head.x + head.w * 0.37;
    let check = kind + 110.;
    let description = check + 68.;
    let actions = head.right() - 71.;
    u.fill(
        panel
            .inset(1., 1.)
            .intersect(r(panel.x, panel.y, panel.w, 37.)),
        LINE.alpha(0.23),
        12.,
    );
    for (x, text) in [
        (head.x + 13., "字段名称"),
        (kind + 10., "类型"),
        (check + 14., "必填"),
        (description + 7., "说明"),
        (actions + 20., "操作"),
    ] {
        u.text(r(x, head.y, 76., head.h), text, 12.4, MUTED, true);
    }
    u.line(panel.x + 1., head.bottom(), panel.w - 2.);
    let body = r(
        panel.x + 1.,
        head.bottom() + 1.,
        panel.w - 2.,
        panel.bottom() - head.bottom() - 8.,
    );
    let mut rows = Vec::new();
    flatten(&d.tree.root, &mut rows);
    let total = rows.len() as f32 * ROW;
    if let Some(id) = d.reveal.take()
        && let Some(index) = rows.iter().position(|row| row.id == id)
    {
        let y = index as f32 * ROW;
        d.offset = d.offset.min(y).max(y + ROW - body.h);
        if rows[index].name.is_some() {
            u.io.pending = Some((F::Schema(Field::Name(id)), None));
        }
    }
    d.offset = d.offset.clamp(0., (total - body.h).max(0.));
    u.layer(body, 1., |u| {
        for (index, node) in rows.into_iter().enumerate() {
            let y = body.y + index as f32 * ROW - d.offset;
            if y + ROW <= body.y {
                continue;
            }
            if y >= body.bottom() {
                break;
            }
            let row = r(head.x, y, head.w, ROW);
            if u.hover(row) {
                u.fill(row.inset(-5., 2.), ACCENT.alpha(0.045), 8.);
            }
            u.line(head.x, row.bottom() - 1., head.w);
            field_name(
                u,
                r(head.x, y, kind - head.x - 9., ROW),
                node,
                d.tree.protected,
            );
            type_picker(u, r(kind, y + 7., 97., 27.), node);
            if node.name.is_some() {
                let b = r(check + 20., y + 12., 17., 17.);
                if node.required {
                    u.fill(b, ACCENT, 5.);
                    u.icon(b.inset(2., 2.), "check", WHITE);
                } else {
                    u.border(b, if u.hover(b) { ACCENT } else { SOFT.alpha(0.55) }, 5.);
                }
                u.hit(b.inset(-7., -6.), act(Action::Required(node.id)));
            }
            let desc = r(description, y + 5., actions - description - 10., 31.);
            if node.locked() {
                let text = if node.description().is_empty() {
                    "保留源码定义"
                } else {
                    node.description()
                };
                u.text(desc.inset(7., 0.), text, 12.8, SOFT, false);
            } else {
                u.input(
                    desc,
                    F::Schema(Field::Description(node.id)),
                    node.description(),
                    "添加说明",
                    false,
                    false,
                );
            }
            if node.can_add() {
                let b = r(actions + 2., y + 6., 29., 29.);
                u.fill(b, ACCENT.alpha(0.08), 9.);
                u.tool(
                    b,
                    "plus",
                    act(Action::Add(node.id)),
                    if node.kind() == "array" {
                        "定义数组元素"
                    } else {
                        "添加子字段"
                    },
                );
            }
            if node.can_remove(d.tree.protected) {
                u.tool(
                    r(actions + 39., y + 6., 29., 29.),
                    "trash",
                    act(Action::Remove(node.id)),
                    "移除字段",
                );
            }
        }
        if total + 75. < body.h && d.tree.root.children.is_empty() && d.tree.root.can_add() {
            let b = r(head.x + 12., body.y + total + 14., 129., 32.);
            let label = if d.tree.root.kind() == "array" {
                "定义数组元素"
            } else {
                "添加首个字段"
            };
            u.button(b, label, "plus", false, act(Action::Add(0)));
        }
    });
    u.scrollbar(body, total, d.offset);
}

fn field_name(u: &mut Ui, b: Rect, node: &Node, protected: bool) {
    let indent = (node.depth as f32 * 18.).min((b.w - 112.).max(0.));
    let x = b.x + indent;
    if node.depth > 0 {
        let link = x - 7.;
        u.fill(r(link, b.y, 1., 21.), LINE, 0.);
        u.fill(r(link, b.y + 20., 9., 1.), LINE, 0.);
    }
    let icon = r(x + 1., b.y + 8., 25., 25.);
    if !node.children.is_empty() {
        u.tool(
            icon,
            if node.open { "down" } else { "right" },
            act(Action::Toggle(node.id)),
            if node.open { "收起" } else { "展开" },
        );
    } else if node.locked() {
        u.icon(icon.inset(5., 5.), "lock", SOFT);
    } else if node.name.is_none() {
        u.icon(icon.inset(4., 4.), "braces", ACCENT);
    } else {
        u.fill(icon.inset(10., 10.), SOFT.alpha(0.62), 3.);
    }
    let edit = r(icon.right(), b.y + 5., b.right() - icon.right(), 31.);
    if let Some(value) = &node.name {
        if node.can_rename(protected) {
            u.input(
                edit,
                F::Schema(Field::Name(node.id)),
                value,
                "输入字段名",
                false,
                false,
            );
        } else {
            u.text(edit.inset(7., 0.), value, 13.3, MUTED, false);
        }
    } else {
        let label = if node.id == 0 {
            "根节点"
        } else {
            "数组元素"
        };
        u.text(edit.inset(7., 0.), label, 13.3, INK, true);
    }
}

fn type_picker(u: &mut Ui, b: Rect, node: &Node) {
    let kind = node.kind();
    let tint = match kind {
        "object" | "array" => ACCENT,
        "string" => GREEN,
        "number" | "integer" => BLUE,
        "boolean" => Color::hex(0xb56313),
        _ => MUTED,
    };
    u.fill(b, tint.alpha(0.083), 8.);
    u.text(b.inset(10., 0.), kind, 12.4, tint, true);
    let icon = r(b.right() - 23., b.y + 6., 15., 15.);
    if node.can_retype() {
        u.icon(icon, "down", tint);
        u.hit(b, act(Action::Types(node.id)));
        if u.hover(b) {
            u.border(b, tint.alpha(0.4), 8.);
        }
    } else {
        u.icon(icon.inset(1., 1.), "lock", tint.alpha(0.75));
        if u.hover(b) {
            u.io.hint = "含子字段或额外约束，请在源码中调整类型".into();
        }
    }
}
