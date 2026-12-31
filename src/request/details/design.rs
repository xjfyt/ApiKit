//! Design edits the two schema strings of the active, unsaved tab. The lower
//! pane is independent of the response viewer, including its scroll position.
mod cache;
#[cfg(test)]
mod tests;

use super::*;
use crate::{resources::Action as Resource, schema::Action as Tree, workbench::Work};
use apikit_core::Project;
pub(crate) use cache::DesignState;

fn live(w: &Work) -> bool {
    let t = w.tab();
    !w.expanded && t.page == 8 && t.show_docs && t.running.is_none()
}

pub(crate) fn scroll_live(w: &Work, state: &mut DesignState, dy: f32) -> bool {
    if !live(w) {
        return false;
    }
    state.offset = (state.offset + dy).max(0.);
    true
}

pub(crate) fn live_doc(ui: &mut Ui, area: Rect, w: &Work) -> bool {
    if !live(w) {
        return false;
    }
    let pane = r(area.x, area.y + 5., area.w, area.h - 5.);
    if pane.h < 4. || pane.w < PAD * 2. + 30. {
        return true;
    }
    let t = w.tab();
    let width = pane.w - 2. * PAD;
    let state = &mut ui.io.design;
    if state.uid != t.uid {
        state.uid.clone_from(&t.uid);
        state.offset = 0.;
    }
    let doc = state.preview(&t.request, &t.query, w.p(), width);
    let h = doc.height();
    state.offset = state.offset.min((h - pane.h).max(0.));
    let offset = state.offset;
    ui.layer(pane, 1., |u| {
        doc.draw(u, r(pane.x + PAD, pane.y - offset, width, h), true);
        if h > pane.h {
            u.scrollbar(pane, h, offset);
        }
    });
    true
}

const CARD_H: f32 = 148.;
const GAP: f32 = 12.;
const SIDE_BY_SIDE: f32 = 552.;

pub(in crate::request) fn height(width: f32) -> f32 {
    if width >= SIDE_BY_SIDE {
        338.
    } else {
        338. + GAP + CARD_H
    }
}

fn mode(ui: &mut Ui, area: Rect, docs: bool) {
    ui.fill(area, PAPER, 10.);
    let width = (area.w - 4.) / 2.;
    let thumb = ui.slide(
        "design-pane",
        r(if docs { 0. } else { width }, 0., width, area.h - 4.),
    );
    ui.glass(r(area.x + 2. + thumb.x, area.y + 2., thumb.w, thumb.h), 9.);
    for (i, label) in ["实时文档", "响应"].into_iter().enumerate() {
        let active = docs == (i == 0);
        let b = r(
            area.x + 2. + width * i as f32,
            area.y + 2.,
            width,
            area.h - 4.,
        );
        if !active && ui.hover(b) {
            ui.fill(b, WHITE.alpha(0.55), 9.);
        }
        ui.center(b, label, 12.3, if active { ACCENT } else { MUTED }, active);
        ui.hit(b, A::Resource(Resource::ShowDocs(i == 0)));
    }
}

fn button(ui: &mut Ui, b: Rect, label: &str, action: A, hint: &str) {
    let hot = ui.hover(b);
    if hot {
        ui.io.hint = hint.into();
    }
    ui.fill(b, ACCENT.alpha(if hot { 0.13 } else { 0.056 }), 8.);
    ui.center(b, label, 12.2, ACCENT, true);
    ui.hit(b, action);
}

fn card(ui: &mut Ui, area: Rect, req: &Request, p: &Project, request: bool) {
    let (title, icon, color, field, schema, choose, tree, sample, check) = if request {
        (
            "请求结构",
            "upload",
            BLUE,
            Field::RequestSchema,
            &req.request_schema,
            Resource::RequestSchemaMenu,
            Tree::OpenRequest,
            "校验正文",
            Resource::CheckBody,
        )
    } else {
        (
            "响应结构",
            "download",
            GREEN,
            Field::Schema,
            &req.schema,
            Resource::SchemaMenu,
            Tree::Open,
            "校验示例",
            Resource::CheckExample,
        )
    };
    ui.border(area, LINE, 12.);
    let x = area.x + 10.;
    let y = area.y + 9.;
    let end = area.right() - 10.;
    let width = end - x;
    ui.icon(r(x + 1., y + 5., 16., 16.), icon, color);
    ui.text(r(x + 23., y, width - 162., 26.), title, 13., INK, true);
    button(
        ui,
        r(end - 136., y, 66., 26.),
        if schema.is_empty() {
            "引用模型"
        } else {
            "替换结构"
        },
        A::Resource(choose),
        "用项目中的数据模型替换此处结构",
    );
    button(
        ui,
        r(end - 64., y, 64., 26.),
        "字段设计",
        A::Schema(tree),
        if request {
            "手动设计字段，或从 JSON 请求正文生成"
        } else {
            "手动设计字段，或从 JSON 响应示例生成"
        },
    );
    edit_box(
        ui,
        r(x, y + 34., width, 72.),
        field,
        schema,
        "输入 JSON Schema 或选择模型",
        true,
        false,
    );
    let label = ui.io.design.caption(schema, request, p);
    let chip = r(x, area.bottom() - 31., width - 78., 26.);
    if let Some(name) = label.link {
        ui.icon(r(chip.x + 2., chip.y + 6., 14., 14.), "link", BLUE);
        ui.text(
            r(chip.x + 22., chip.y, chip.w - 22., chip.h),
            &name,
            12.2,
            BLUE,
            true,
        );
        if ui.hover(chip) {
            ui.fill(chip, BLUE.alpha(0.07), 6.);
            ui.io.hint = format!("编辑数据模型 · {name}");
        }
        ui.hit(chip, A::Resource(Resource::EditModel(name)));
    } else {
        ui.text(
            chip,
            &label.text,
            12.1,
            if label.warning { RED } else { MUTED },
            false,
        );
    }
    let verify = r(end - 72., chip.y, 72., 26.);
    if ui.hover(verify) {
        ui.fill(verify, PALE, 8.);
        ui.io.hint = if request {
            "在本机检查调试页中的 JSON 正文"
        } else {
            "在本机检查下方填写的响应示例"
        }
        .into();
    }
    ui.icon(r(verify.x + 1., verify.y + 5., 16., 16.), "check", ACCENT);
    ui.text(
        r(verify.x + 21., verify.y, 51., 26.),
        sample,
        12.1,
        ACCENT,
        true,
    );
    ui.hit(verify, A::Resource(check));
}

pub(in crate::request) fn draw(ui: &mut Ui, area: Rect, req: &Request, p: &Project, docs: bool) {
    let x = area.x;
    let y = area.y + 8.;
    let w = area.w;
    let mode_w = if w < SIDE_BY_SIDE { 122. } else { 150. };
    let controls = r(area.right() - mode_w, y, mode_w, 33.);
    mode(ui, controls, docs);
    let meta_width = controls.x - x - GAP;
    let field = (meta_width - GAP) * 0.5;
    let label_w = if w >= 700. { 69. } else { 56. };
    for (i, title, key, value, hint) in [
        (0, "接口名称", Field::Name, &req.name, "未命名接口"),
        (1, "所属目录", Field::Folder, &req.folder, "未分组"),
    ] {
        let left = x + i as f32 * (field + GAP);
        ui.text(r(left, y, label_w, 33.), title, 12.8, INK, true);
        edit_box(
            ui,
            r(left + label_w, y, field - label_w, 33.),
            key,
            value,
            hint,
            false,
            false,
        );
    }
    ui.text(r(x, y + 42., label_w, 36.), "接口说明", 12.8, INK, true);
    edit_box(
        ui,
        r(x + label_w, y + 42., w - label_w, 36.),
        Field::Description,
        &req.description,
        "接口用途、约束或注意事项",
        true,
        false,
    );

    let top = y + 89.;
    let pair = w >= SIDE_BY_SIDE;
    let cw = if pair { (w - GAP) * 0.5 } else { w };
    let request = r(x, top, cw, CARD_H);
    let response = if pair {
        r(x + cw + GAP, top, cw, CARD_H)
    } else {
        r(x, top + CARD_H + GAP, cw, CARD_H)
    };
    card(ui, request, req, p, true);
    card(ui, response, req, p, false);

    let bottom = response.bottom() + 11.;
    let left = 145.;
    ui.text(r(x, bottom, left, 30.), "响应示例", 13., INK, true);
    let toggle = r(x, bottom + 31., left - 7., 30.);
    check(
        ui,
        r(x - 4., toggle.y, 24., toggle.h),
        req.validate_response,
        Action::ValidateResponse,
    );
    ui.text(
        r(x + 25., toggle.y, left - 32., toggle.h),
        "自动校验响应",
        12.5,
        if req.validate_response { ACCENT } else { MUTED },
        req.validate_response,
    );
    if ui.hover(toggle) {
        ui.io.hint = "发送后用响应结构校验实际返回的 JSON".into();
    }
    ui.hit(
        r(x + 20., toggle.y, toggle.w - 20., toggle.h),
        A::Req(Action::ValidateResponse),
    );
    edit_box(
        ui,
        r(x + left, bottom, w - left, 72.),
        Field::Example,
        &req.example,
        "添加脱敏后的 JSON 响应示例",
        true,
        false,
    );
}
