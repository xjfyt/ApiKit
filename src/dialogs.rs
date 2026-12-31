//! A single modal surface for all workbench prompts. Modal hit targets are
//! recorded last so a press on the backdrop can never send a request.
use crate::{
    environment,
    ui::*,
    workbench::{Modal, Work},
};
use apikit_core::{curl, store};

const PAD: f32 = 24.;
const NOTE: Color = Color::hex(0x9a5e14);

pub(crate) fn frame(ui: &mut Ui<'_, '_>, width: f32, height: f32) -> Rect {
    let bounds = ui.f.bounds();
    ui.clip = bounds;
    ui.io.fields.clear();
    ui.io.hint.clear();
    let shown = ui.io.motion.show(crate::motion::Part::Sheet);
    ui.fill(bounds, Color::hex(0x182340).alpha(0.25 * shown), 0.);
    ui.hit(bounds, A::Dismiss);
    let area = r(
        ((bounds.w - width) * 0.5).round(),
        ((bounds.h - height) * 0.5 + (1. - shown) * 15.).round(),
        width,
        height,
    );
    let radius = 24.;
    ui.f.shadow(
        area,
        radius,
        32.,
        10.,
        Color::hex(0x141838).alpha(0.19),
        Some(ui.f.covered(area, radius)),
    );
    // Deliberately keep the text layer almost opaque even on vivid desktops.
    ui.gradient(
        area,
        radius,
        Color::hex(0xfbfaff).alpha(0.99),
        Color::hex(0xf3f6ff).alpha(0.98),
        154.,
    );
    ui.border(area, WHITE, radius);
    ui.border(area.inset(1., 1.), WHITE.alpha(0.55), radius - 1.);
    ui.hit(area, A::Idle);
    ui.clip = area;
    area
}

fn header(ui: &mut Ui<'_, '_>, area: Rect, title: &str, icon: &str, danger: bool) {
    let badge = r(area.x + PAD, area.y + 20., 36., 36.);
    let (top, bottom) = if danger {
        (Color::hex(0xf87981), RED)
    } else {
        (Color::hex(0x9d85ff), ACCENT)
    };
    ui.f.shadow(badge, 12., 5., 2., bottom.alpha(0.21), None);
    ui.gradient(badge, 12., top, bottom, 148.);
    ui.border(badge.inset(0.75, 0.75), WHITE.alpha(0.36), 11.);
    ui.icon(badge.inset(7., 7.), icon, WHITE);
    ui.text(
        r(badge.right() + 12., badge.y, area.w - 134., badge.h),
        title,
        17.,
        INK,
        true,
    );
    ui.tool(
        r(area.right() - 50., badge.y + 3., 30., 30.),
        "close",
        A::Dismiss,
        "关闭",
    );
}

fn input(ui: &mut Ui<'_, '_>, rect: Rect, field: F, value: &str, placeholder: &str, multi: bool) {
    ui.fill(rect, WHITE.alpha(0.92), 11.);
    ui.border(
        rect,
        if ui.hover(rect) {
            ACCENT.alpha(0.28)
        } else {
            LINE
        },
        11.,
    );
    ui.input(rect.inset(2., 2.), field, value, placeholder, multi, false);
}

fn label(ui: &mut Ui<'_, '_>, area: Rect, y: f32, text: &str) {
    ui.text(r(area.x, y, area.w, 22.), text, 13., MUTED, true);
}

fn wrapped(ui: &mut Ui<'_, '_>, area: Rect, s: &str, color: Color, size: f32) {
    let old = ui.clip;
    ui.clip = area.intersect(old);
    let s = &s[..s.floor_char_boundary(s.len().min(2048))];
    let lines = folio_cpui::wrap_text(s, area.w, |text| ui.width(text, size));
    for (i, line) in lines.iter().take((area.h / 20.) as usize).enumerate() {
        ui.text(
            r(area.x, area.y + i as f32 * 20., area.w, 20.),
            line,
            size,
            color,
            false,
        );
    }
    ui.clip = old;
}

fn banner(ui: &mut Ui<'_, '_>, area: Rect, text: &str) {
    ui.fill(area, Color::hex(0xffeff1), 9.);
    ui.icon(
        r(area.x + 8., area.y + area.h * 0.5 - 8., 16., 16.),
        "alert",
        RED,
    );
    let msg = r(area.x + 31., area.y + area.h * 0.5 - 20., area.w - 38., 40.);
    if text.len() < 400 && ui.width(text, 12.5) <= msg.w {
        ui.text(msg, text, 12.5, RED, false);
    } else {
        wrapped(
            ui,
            msg,
            &text[..text.floor_char_boundary(400.min(text.len()))],
            RED,
            12.5,
        );
    }
    if ui.hover(area) {
        ui.io.hint = text.to_owned();
    }
}

fn footer(ui: &mut Ui<'_, '_>, area: Rect, modal: Modal, confirm: &str, danger: bool) {
    let y = area.bottom() - 56.;
    let right = area.right() - PAD;
    let width = if confirm.chars().count() > 4 {
        132.
    } else if modal == Modal::Project {
        88.
    } else {
        104.
    };
    let primary = r(right - width, y, width, 35.);
    if modal == Modal::Model {
        ui.button(primary, confirm, "", true, A::Dismiss);
        return;
    }
    ui.button(
        r(primary.x - 92., y, 82., 35.),
        "取消",
        "",
        false,
        A::Dismiss,
    );
    if danger {
        ui.gradient(
            primary,
            14.,
            Color::hex(0xeb6073),
            Color::hex(0xc7334d),
            164.,
        );
        if ui.hover(primary) {
            ui.fill(primary, WHITE.alpha(0.1), 14.);
        }
        ui.border(primary.inset(0.7, 0.7), WHITE.alpha(0.30), 13.5);
        ui.center(primary, confirm, 13.5, WHITE, true);
        ui.hit(primary, A::Confirm);
    } else {
        ui.button(primary, confirm, "", true, A::Confirm);
    }
}

/// Read-only text, e.g. schema or import diagnostics. Only draw visible rows.
/// Line wrapping follows display cells so long single-line JSON stays scrollable.
fn paper(ui: &mut Ui<'_, '_>, area: Rect, text: &str, offset: &mut f32, code: bool) {
    ui.fill(area, WHITE.alpha(0.87), 11.);
    ui.border(area, LINE, 11.);
    let inner = area.inset(12., 10.);
    let cells = (inner.w / 8.2).floor().max(2.) as usize;
    let mut rows = Vec::new();
    for line in text.lines() {
        let mut start = 0;
        let mut col = 0;
        for (index, ch) in line.char_indices() {
            let advance = if ch.is_ascii() { 1 } else { 2 };
            if col + advance > cells {
                rows.push(&line[start..index]);
                start = index;
                col = 0;
            }
            col += advance;
        }
        rows.push(&line[start..]);
    }
    let old = ui.clip;
    ui.clip = inner.intersect(old);
    let line_height = 21.;
    let total = rows.len() as f32 * line_height;
    *offset = offset.clamp(0., (total - inner.h).max(0.));
    let first = (*offset / line_height).floor() as usize;
    let count = (inner.h / line_height).ceil() as usize + 1;
    for (i, s) in rows.into_iter().enumerate().skip(first).take(count) {
        let line = r(
            inner.x,
            inner.y + i as f32 * line_height - *offset,
            inner.w,
            line_height,
        );
        if code {
            ui.mono(line, s, 13., INK, false);
        } else {
            ui.text(line, s, 13., MUTED, false);
        }
    }
    ui.clip = old;
    ui.scrollbar(r(area.x, inner.y, area.w, inner.h), total, *offset);
}

fn curl_panel(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    label(ui, area, area.y, "粘贴 cURL 命令");
    let editor = r(area.x, area.y + 28., area.w, 155.);
    input(
        ui,
        editor,
        F::Dialog,
        &w.entry,
        "curl 'https://example.com/items?limit=10'",
        true,
    );
    let y = editor.bottom() + 16.;
    label(ui, area, y, "请求预览");
    let box_r = r(area.x, y + 29., area.w, area.bottom() - y - 29.);
    ui.fill(box_r, WHITE.alpha(0.84), 13.);
    ui.border(box_r, LINE, 13.);
    let inner = box_r.inset(14., 10.);
    if w.entry.trim().is_empty() {
        ui.icon(
            r(inner.x + inner.w / 2. - 14., inner.y + 18., 28., 28.),
            "terminal",
            ACCENT,
        );
        ui.center(
            r(inner.x, inner.y + 54., inner.w, 26.),
            "粘贴后可预览请求，导入时不会自动发送",
            13.,
            MUTED,
            false,
        );
        return;
    }
    match curl::parse_with_warnings(&w.entry) {
        Err(error) => {
            ui.icon(r(inner.x, inner.y + 7., 17., 17.), "alert", RED);
            wrapped(
                ui,
                r(inner.x + 25., inner.y + 5., inner.w - 25., inner.h - 6.),
                &error,
                RED,
                13.,
            );
        }
        Ok((req, warnings)) => {
            let color = method_color(&req.method);
            let method = r(inner.x, inner.y, 78., 26.);
            ui.fill(method, color.alpha(0.10), 8.);
            ui.center(method, &req.method, 12.5, color, true);
            let url = store::redact(&apikit_core::Request {
                url: req.url.clone(),
                ..Default::default()
            })
            .url;
            ui.mono(
                r(method.right() + 10., inner.y, inner.w - 88., 26.),
                &url,
                13.,
                INK,
                false,
            );
            let query = req
                .url
                .split_once('?')
                .map_or(0, |(_, q)| q.split('&').filter(|s| !s.is_empty()).count());
            let summary = format!(
                "查询参数  {}       请求头  {}       正文  {}       Cookie  {}",
                query,
                req.headers.len(),
                req.body_kind,
                req.cookies.len()
            );
            ui.text(
                r(inner.x, inner.y + 33., inner.w, 22.),
                &summary,
                12.5,
                MUTED,
                false,
            );
            ui.line(inner.x, inner.y + 62., inner.w);
            let warning = !warnings.is_empty();
            let note = if warning {
                warnings.join("  ")
            } else {
                "解析成功。将在新标签页中打开，保留当前请求。".into()
            };
            ui.icon(
                r(inner.x, inner.y + 73., 17., 17.),
                if warning { "alert" } else { "check_circle" },
                if warning { NOTE } else { GREEN },
            );
            wrapped(
                ui,
                r(inner.x + 25., inner.y + 71., inner.w - 25., 41.),
                &note,
                if warning { NOTE } else { GREEN },
                12.5,
            );
            if warning && ui.hover(inner) {
                ui.io.hint = note;
            }
        }
    }
}

fn import_panel(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    label(ui, area, area.y, "导入到新项目");
    input(
        ui,
        r(area.x, area.y + 27., area.w, 37.),
        F::Dialog,
        &w.entry,
        "项目名称",
        false,
    );
    let Some(p) = w.import.as_ref() else { return };
    let stats = [
        ("接口", p.requests.iter().filter(|r| !r.quick).count()),
        ("快捷请求", p.requests.iter().filter(|r| r.quick).count()),
        ("文档", p.documents.len()),
        ("数据模型", p.models.len()),
        ("测试场景", p.scenarios.len()),
        ("数据集", p.datasets.len()),
    ];
    let block = r(area.x, area.y + 84., area.w, 79.);
    ui.fill(block, PALE.alpha(0.72), 14.);
    for (i, (label, n)) in stats.into_iter().enumerate() {
        let width = block.w / stats.len() as f32;
        let x = block.x + width * i as f32;
        if i > 0 {
            ui.fill(r(x, block.y + 18., 1., 43.), ACCENT.alpha(0.11), 0.);
        }
        ui.center(
            r(x, block.y + 10., width, 32.),
            &n.to_string(),
            22.,
            ACCENT,
            true,
        );
        ui.center(r(x, block.y + 43., width, 23.), label, 12.5, MUTED, false);
    }
    label(ui, area, area.y + 181., "导入说明");
    let message = if w.extra.trim().is_empty() {
        "解析完成，现有项目会保持不变。"
    } else {
        &w.extra
    };
    paper(
        ui,
        r(area.x, area.y + 210., area.w, area.h - 210.),
        message,
        &mut w.dialog_y,
        false,
    );
}

pub fn draw(ui: &mut Ui<'_, '_>, w: &mut Work) {
    let Some(modal) = w.modal else { return };
    let old = ui.clip;
    let (width, height, title, icon, confirm) = match modal {
        Modal::Create => return crate::library::create_menu(ui, w),
        Modal::Schema => {
            let bounds = ui.f.bounds();
            return crate::schema::draw(ui, w, bounds);
        }
        Modal::Resource => return crate::resources::draw(ui, w),
        Modal::Palette => return crate::palette::draw(ui, w),
        Modal::ReleaseResponses => (480., 252., "释放后台响应？", "trash", "释放响应"),
        Modal::Env => (800., 500., "", "", ""),
        Modal::Save => (
            468.,
            330.,
            if w.tab().request.quick {
                "保存快捷请求"
            } else {
                "保存接口"
            },
            "save",
            "保存",
        ),
        Modal::NewFolder => (450., 252., "新建目录", "folder", "创建"),
        Modal::Project => (450., 252., "新建项目", "box", "创建"),
        Modal::Rename => (492., 350., "编辑项目信息", "edit", "保存"),
        Modal::Scene => (450., 252., "新建场景用例", "automation", "创建"),
        Modal::Curl => (692., 552., "导入 cURL", "terminal", "创建快捷请求"),
        Modal::Bulk(_) => (630., 472., "批量编辑", "list", "应用"),
        Modal::Model => (700., 558., "数据模型", "braces", "完成"),
        Modal::Import => (618., 500., "导入项目", "download", "确认导入"),
        Modal::Run
            if w.pending_suite
                .as_ref()
                .is_some_and(|p| p.minutes.is_some()) =>
        {
            (582., 412., "开启本机定时任务", "clock", "开启定时")
        }
        Modal::Run if w.pending_suite.is_some() => (582., 412., "运行测试套件", "play", "开始运行"),
        Modal::Run => (555., 375., "运行场景用例", "play", "开始运行"),
        Modal::Reload => (456., 240., "重新载入项目", "refresh", "重新载入"),
        Modal::Close(_) => (456., 240., "放弃未保存的修改？", "alert", "放弃修改"),
        Modal::Delete => (456., 240., "删除接口？", "trash", "删除接口"),
        Modal::Clear => (456., 240., "清空请求历史？", "history", "清空历史"),
        Modal::ClearReports => (456., 240., "清空运行报告？", "trash", "清空报告"),
    };
    let area = frame(ui, width, height);
    if modal == Modal::Env {
        environment::draw(ui, area, &mut w.env, &w.temp);
        if !w.banner.is_empty() {
            banner(
                ui,
                r(area.x + 15., area.bottom() - 56., area.w - 237., 44.),
                &w.banner,
            );
        }
        ui.clip = old;
        return;
    }
    let danger = matches!(
        modal,
        Modal::Clear
            | Modal::ClearReports
            | Modal::Close(_)
            | Modal::Delete
            | Modal::ReleaseResponses
    );
    header(ui, area, title, icon, danger);
    let inner = r(
        area.x + PAD,
        area.y + 77.,
        area.w - 2. * PAD,
        area.h - 77. - 114.,
    );
    let (x, y, b) = (inner.x, inner.y, inner.w);
    match modal {
        Modal::Save | Modal::NewFolder | Modal::Project | Modal::Rename | Modal::Scene => {
            let (key, hint) = match modal {
                Modal::Save => ("接口名称", "输入方便查找的名称"),
                Modal::NewFolder => ("目录名称", "可用 / 分层，例如 订单/评价"),
                Modal::Scene => ("场景名称", "例如 商品报价校验"),
                _ => ("项目名称", "输入项目名称"),
            };
            label(ui, inner, y, key);
            input(ui, r(x, y + 26., b, 37.), F::Dialog, &w.entry, hint, false);
            if modal == Modal::Rename {
                label(ui, inner, y + 78., "项目简介");
                input(
                    ui,
                    r(x, y + 104., b, 62.),
                    F::Extra,
                    &w.extra,
                    "填写项目用途或团队约定",
                    true,
                );
            }
            if modal == Modal::Save {
                label(ui, inner, y + 78., "所属目录");
                input(
                    ui,
                    r(x, y + 104., b, 37.),
                    F::Extra,
                    &w.extra,
                    if w.tab().request.quick {
                        "留空保存为快捷请求，填写后转为接口"
                    } else {
                        "可用 / 分层，留空保存到根目录"
                    },
                    false,
                );
            }
        }
        Modal::Bulk(_) => {
            label(ui, inner, y, "每行一项，格式为「名称: 值」");
            input(
                ui,
                r(x, y + 29., b, inner.h - 29.),
                F::Dialog,
                &w.entry,
                "名称: 值",
                true,
            );
        }
        Modal::Curl => curl_panel(ui, inner, w),
        Modal::Import => import_panel(ui, inner, w),
        Modal::Model => {
            ui.text(r(x, y, b - 85., 28.), &w.entry, 14., INK, true);
            ui.button(
                r(inner.right() - 79., y, 79., 28.),
                "复制",
                "copy",
                false,
                A::Copy(w.extra.clone()),
            );
            paper(
                ui,
                r(
                    x,
                    y + 39.,
                    b,
                    inner.h - if w.banner.is_empty() { 12. } else { 39. },
                ),
                &w.extra,
                &mut w.dialog_y,
                true,
            );
        }
        Modal::Run => {
            ui.text(r(x, y, b, 24.), &w.entry, 14., INK, true);
            label(ui, inner, y + 35., "发送目标");
            paper(
                ui,
                r(x, y + 63., b, inner.h - 63.),
                &w.extra,
                &mut w.dialog_y,
                false,
            );
        }
        Modal::Env => unreachable!(),
        _ => {
            let text = match modal {
                Modal::ReleaseResponses => w.entry.clone(),
                Modal::Close(i) => format!(
                    "将关闭「{}」。未保存的修改会丢失。",
                    w.tabs.get(i).map_or("当前请求", |t| t.name())
                ),
                Modal::Delete => format!(
                    "将从当前项目永久删除「{}」。删除后无法撤销。",
                    w.tab().name()
                ),
                Modal::Clear => format!(
                    "将从本机移除当前项目的 {} 条历史记录。已保存的接口不受影响。",
                    w.p().history.len()
                ),
                Modal::ClearReports => format!(
                    "将从本机移除当前项目的 {} 份报告。场景和接口不受影响。",
                    w.p().reports.len()
                ),
                Modal::Reload => {
                    "将重新读取本地项目。尚未保存的修改和本次会话的私密输入可能会丢失。".into()
                }
                _ => String::new(),
            };
            wrapped(
                ui,
                r(x, y, b, if w.banner.is_empty() { 80. } else { 40. }),
                &text,
                MUTED,
                13.5,
            );
        }
    }
    if !w.banner.is_empty() {
        let top = area.bottom() - 107.;
        banner(ui, r(x, top, b, 43.), &w.banner);
    } else {
        let note = match modal {
            Modal::Curl => "只解析命令文本，不执行终端命令。",
            Modal::Run
                if w.pending_suite
                    .as_ref()
                    .is_some_and(|p| p.minutes.is_some()) =>
            {
                "定时任务会重复发送真实请求，请核对写入操作。"
            }
            Modal::Run => "请核对目标，写入操作会影响实际数据。",
            Modal::Import => "私密值和本地附件需要重新绑定。",
            Modal::Project => "项目保存在本机。",
            _ => "",
        };
        if !note.is_empty() {
            ui.text(
                r(x, area.bottom() - 56., b - 235., 35.),
                note,
                12.,
                MUTED,
                false,
            );
        }
    }
    footer(ui, area, modal, confirm, danger);
    ui.clip = old;
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_render::Renderer;

    #[test]
    fn modal_captures_hits_and_focus_at_the_minimum_window_size() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut work = Work::new(rt.handle().clone(), None, true).unwrap();
        let mut renderer = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
        let mut io = Interact::default();
        for modal in [
            Modal::Curl,
            Modal::Save,
            Modal::Delete,
            Modal::Import,
            Modal::Run,
            Modal::Model,
            Modal::Env,
        ] {
            work.show(modal, "curl 'https://example.test/items?lang=zh'", "");
            work.temp = work.p().clone();
            work.import = Some(work.temp.clone());
            io.fields.push(F::Url);
            io.hits.clear();
            renderer.draw(|f| {
                let clip = f.bounds();
                io.hits.push(clip, A::Send);
                let mut ui = Ui {
                    f,
                    clip,
                    mouse: (0., 0.),
                    io: &mut io,
                };
                draw(&mut ui, &mut work);
                assert_eq!(clip, ui.clip);
            });
            assert!(!io.fields.contains(&F::Url));
            assert_eq!(io.hits.at(2., 2.), Some(&A::Dismiss));
            assert_ne!(io.hits.at(490., 330.), Some(&A::Send));
            if modal == Modal::Curl {
                assert_eq!(io.hits.at(730., 565.), Some(&A::Confirm));
                assert_eq!(io.hits.at(490., 220.), Some(&A::Focus(F::Dialog)));
            }
            if modal == Modal::Save {
                assert!(io.fields.contains(&F::Extra));
            }
        }
    }
}
