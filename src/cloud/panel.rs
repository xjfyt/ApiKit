//! Cloud controls live in project settings; the account is shared by the window.
use super::{Action, Field, State, Work, diff::Kind, sync::Preview};
use crate::ui::*;

const PAGE_SIZE: usize = 4;
const STEP: f32 = 32.;

fn group(ui: &mut Ui<'_, '_>, area: Rect, title: &str, height: f32) -> Rect {
    ui.text(
        r(area.x + 3., area.y + 4., area.w - 6., 32.),
        title,
        13.,
        MUTED,
        true,
    );
    let card = r(area.x, area.y + 38., area.w, height);
    ui.fill(card, MUTED.alpha(0.045), 14.);
    ui.border(card, LINE.alpha(0.74), 14.);
    card
}

fn caption(ui: &mut Ui<'_, '_>, b: Rect, text: &str, color: Color) {
    let label = folio_cpui::truncate_end(text, b.w, |s| ui.width(s, 12.5));
    if label != text && ui.hover(b) {
        ui.io.hint = text.into();
    }
    ui.text(b, &label, 12.5, color, false);
}

fn row(ui: &mut Ui<'_, '_>, b: Rect, icon: &str, title: &str, note: &str, c: Color) {
    let mark = r(b.x + 15., b.y + (b.h - 31.) / 2., 31., 31.);
    ui.fill(mark, c.alpha(0.105), 9.);
    ui.icon(mark.inset(6., 6.), icon, c);
    let area = r(b.x + 57., mark.y - 6., b.w - 67., 22.);
    let label = folio_cpui::truncate_end(title, area.w, |s| ui.width(s, 14.));
    if label != title && ui.hover(area) {
        ui.io.hint = title.into();
    }
    ui.text(area, &label, 14., INK, true);
    caption(ui, r(area.x, area.bottom(), area.w, 20.), note, MUTED);
}

fn button(ui: &mut Ui<'_, '_>, b: Rect, label: &str, icon: &str, action: Action, primary: bool) {
    ui.button(b, label, icon, primary, A::Cloud(action));
}

fn changes(ui: &mut Ui<'_, '_>, b: Rect, view: &Preview) {
    let x = b.x + 16.;
    let right = b.right() - 16.;
    let y = b.y + 72.;
    let total = view.diffs.len();
    let pages = total.div_ceil(PAGE_SIZE);
    let page = view.page.min(pages.saturating_sub(1));
    if total == 0 {
        return;
    }
    let mut left = x;
    for (title, n, color) in [
        ("新增", view.counts.added, GREEN),
        ("修改", view.counts.edited, BLUE),
        ("删除", view.counts.removed, RED),
    ] {
        let text = format!("{title} {n}");
        let width = ui.width(&text, 12.5) + 12.;
        ui.text(
            r(left, y, width, 30.),
            &text,
            12.5,
            if n > 0 { color } else { SOFT },
            true,
        );
        left += width + 6.;
    }
    if pages > 1 {
        let prev = r(right - 144., y, 28., 28.);
        let next = r(right - 28., y, 28., 28.);
        let mut arrow = |b: Rect, name, target: Option<usize>, hint| {
            if let Some(n) = target {
                ui.tool(b, name, A::Cloud(Action::Changes(n)), hint);
            } else {
                ui.icon(b.inset(6., 6.), name, SOFT.alpha(0.42));
            }
        };
        arrow(prev, "left", page.checked_sub(1), "上一页变更");
        arrow(
            next,
            "right",
            (page + 1 < pages).then_some(page + 1),
            "下一页变更",
        );
        ui.center(
            r(prev.right(), y, next.x - prev.right(), 28.),
            &format!("{} / {pages}", page + 1),
            12.,
            MUTED,
            false,
        );
    }

    // The last page reserves the same height so the footer controls never move.
    let table = r(x, y + 33., right - x, STEP * total.min(PAGE_SIZE) as f32);
    ui.fill(table, WHITE.alpha(0.78), 10.);
    ui.border(table, LINE.alpha(0.74), 10.);
    for (i, item) in view
        .diffs
        .iter()
        .skip(page * PAGE_SIZE)
        .take(PAGE_SIZE)
        .enumerate()
    {
        let y = table.y + STEP * i as f32;
        if i > 0 {
            ui.line(x + 12., y, table.w - 24.);
        }
        let (verb, color) = match item.kind {
            Kind::Added => ("新增", GREEN),
            Kind::Edited => ("修改", BLUE),
            Kind::Removed => ("删除", RED),
        };
        let label = r(x + 10., y + 6., 42., 20.);
        ui.fill(label, color.alpha(0.10), 7.);
        ui.center(label, verb, 12., color, true);
        ui.text(r(x + 67., y, 66., STEP), item.resource, 12.5, MUTED, false);
        caption(ui, r(x + 143., y, table.w - 154., STEP), &item.name, INK);
    }
}

fn login(ui: &mut Ui<'_, '_>, area: Rect, state: &State) {
    let card = group(ui, area, "连接服务器", 175.);
    for (i, (title, field, value, hint)) in [
        (
            "服务器地址",
            Field::Address,
            &state.address,
            "https://example.com",
        ),
        ("配对码", Field::Code, &state.code, "输入一次性配对码"),
    ]
    .into_iter()
    .enumerate()
    {
        let top = card.y + 15. + i as f32 * 84.;
        ui.text(r(card.x + 16., top, 77., 33.), title, 13.5, INK, true);
        let edit = r(card.x + 103., top, card.w - 231., 33.);
        ui.fill(edit, WHITE.alpha(0.82), 9.);
        ui.border(edit, LINE, 9.);
        if state.pending.is_none() {
            ui.input(
                edit,
                F::Cloud(field),
                value,
                hint,
                false,
                field == Field::Code,
            );
        } else if field == Field::Address {
            caption(ui, edit.inset(7., 0.), value, MUTED);
        }
        let action = r(card.right() - 118., top, 102., 33.);
        if i == 0 {
            button(ui, action, "打开网页", "globe", Action::Browser, false);
        } else if let Some((_, status)) = state.pending {
            ui.center(action, status, 13., ACCENT, true);
        } else {
            button(ui, action, "配对", "link", Action::Pair, true);
        }
        let note = if i == 0 {
            "在网页端使用账号或 SSO 登录，生成桌面配对码。"
        } else {
            "配对码 5 分钟内有效。关闭客户端后需重新配对。"
        };
        caption(
            ui,
            r(edit.x, edit.bottom() + 6., card.w - 118., 21.),
            note,
            MUTED,
        );
    }
    ui.line(card.x + 16., card.y + 85., card.w - 32.);
    let about = group(ui, r(area.x, card.bottom(), area.w, 0.), "同步方式", 192.);
    for (index, (icon, title, hint, color)) in [
        (
            "database",
            "本地优先",
            "离线可用，配对后仍需手动上传或拉取。",
            ACCENT,
        ),
        (
            "lock",
            "私密数据留在本机",
            "环境变量、本机请求、附件、历史记录和测试报告不上传。",
            GREEN,
        ),
        (
            "layers",
            "保留本地修改",
            "版本冲突时可拉取为新副本，保留原项目。",
            BLUE,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let b = r(about.x, about.y + index as f32 * 64., about.w, 64.);
        if index > 0 {
            ui.line(b.x + 57., b.y, b.w - 74.);
        }
        row(ui, b, icon, title, hint, color);
    }
}

fn project(ui: &mut Ui<'_, '_>, area: Rect, w: &Work, height: f32) -> Rect {
    let state = &w.cloud;
    let p = w.p();
    let b = group(ui, area, "当前项目", height);
    let binding = state.saved.links.get(&p.id);
    let target = state.target(&p.id);
    let preview = state.preview.as_ref().filter(|p| p.local == w.p().id);
    let name = match (binding, preview) {
        (Some(link), Some(view)) => format!(
            "{}   ·   v{} → v{}",
            p.name, link.version, view.document.item.version
        ),
        (Some(link), None) => format!("{}   ·   v{}", p.name, link.version),
        (None, _) => p.name.clone(),
    };
    let note = match (preview, target) {
        (Some(view), _) => view.summary.as_str(),
        (_, Ok(None)) => "只在本机保存，首次上传后建立关联",
        (_, Ok(Some(_))) => "已关联，可手动上传或拉取最新版本",
        (_, Err(error)) => error,
    };
    let review = state.review.as_ref().filter(|review| review.local == p.id);
    let allow = target.is_ok() && review.is_none() && preview.is_none() && state.pending.is_none();
    let width = if allow || preview.is_some() {
        b.w - 132.
    } else {
        b.w
    };
    row(
        ui,
        r(b.x, b.y, width, 66.),
        "box",
        &name,
        note,
        if target.is_ok() || preview.is_some() {
            ACCENT
        } else {
            method_color("POST")
        },
    );
    if let Some(view) = preview {
        let label = r(b.right() - 116., b.y + 19., 100., 28.);
        ui.fill(label, ACCENT.alpha(0.08), 10.);
        ui.icon(r(label.x + 10., label.y + 6., 16., 16.), "download", ACCENT);
        let source = if view.incremental {
            "增量拉取"
        } else {
            "完整拉取"
        };
        ui.text(
            r(label.x + 33., label.y, 65., label.h),
            source,
            12.5,
            ACCENT,
            true,
        );
    } else if allow {
        let title = if binding.is_some() {
            "上传版本"
        } else {
            "首次上传"
        };
        button(
            ui,
            r(b.right() - 126., b.y + 16., 110., 34.),
            title,
            "upload",
            Action::Review,
            true,
        );
    }
    if review.is_none() && preview.is_none() {
        return b;
    }
    ui.line(b.x + 16., b.y + 66., b.w - 32.);
    let line = |i: f32| r(b.x + 17., b.y + 73. + i * 22., b.w - 34., 22.);
    let control = |x: f32, width: f32| r(b.right() - 16. - x - width, b.bottom() - 45., width, 32.);
    if let Some(view) = preview {
        changes(ui, b, view);
        let warning = r(b.x + 17., b.bottom() - 77., b.w - 34., 22.);
        if let Some(reason) = &view.blocked {
            caption(ui, warning, reason, method_color("POST"));
            button(ui, control(0., 97.), "另存副本", "", Action::Copy, true);
            button(ui, control(105., 69.), "取消", "", Action::Cancel, false);
        } else {
            caption(
                ui,
                warning,
                match (w.schedule.is_some(), view.reset_env) {
                    (true, true) => "应用后停止定时任务、清空 Cookie，请重新选择本机环境。",
                    (true, false) => "应用后停止定时任务、重新载入请求标签并清空 Cookie。",
                    (false, true) => "应用后会清空 Cookie，请检查请求并重新选择本机环境。",
                    (false, false) => "应用后会重新载入请求标签，清空当前项目的 Cookie。",
                },
                MUTED,
            );
            button(ui, control(0., 97.), "应用更新", "", Action::Replace, true);
            button(ui, control(105., 97.), "另存副本", "", Action::Copy, false);
            button(ui, control(210., 69.), "取消", "", Action::Cancel, false);
        }
    } else if let Some(review) = review {
        let project = &review.project;
        let mut text = format!(
            "上传 {} 个接口 · {} 篇文档 · {} 个模型 · {} 个场景 · {} 个套件 · {} 个数据集",
            project.requests.len(),
            project.documents.len(),
            project.models.len(),
            project.scenarios.len(),
            project.suites.len(),
            project.datasets.len()
        );
        let skipped = p.requests.len().saturating_sub(project.requests.len());
        if skipped > 0 {
            text.push_str(&format!("，跳过 {skipped} 个本机请求"));
        }
        caption(ui, line(0.), &text, INK);
        caption(
            ui,
            line(1.),
            "项目成员可见，请检查正文、示例和文档中的敏感信息。",
            method_color("POST"),
        );
        button(ui, control(0., 97.), "确认上传", "", Action::Upload, true);
        button(ui, control(105., 69.), "取消", "", Action::Cancel, false);
    }
    b
}

pub fn draw(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    let state = &w.cloud;
    let project_id = &w.p().id;
    let project_height =
        if let Some(view) = state.preview.as_ref().filter(|v| &v.local == project_id) {
            if view.diffs.is_empty() {
                154.
            } else {
                190. + STEP * view.diffs.len().min(PAGE_SIZE) as f32
            }
        } else if state
            .review
            .as_ref()
            .is_some_and(|review| &review.local == project_id)
        {
            179.
        } else {
            66.
        };
    let list_height = 59. * state.items.len().max(1) as f32;
    let total = if state.session.is_none() {
        443.
    } else {
        3. * 38. + 68. + project_height + list_height
    } + 16.;
    w.settings_y = w.settings_y.clamp(0., (total - area.h).max(0.));
    let top = |y| r(area.x, y, area.w, 0.);
    let body = top(area.y - w.settings_y);
    if let Some(session) = &state.session {
        let account = group(ui, body, "云端账号", 68.);
        row(
            ui,
            r(account.x, account.y, account.w - 157., account.h),
            "link",
            &session.user.username,
            &state.address,
            GREEN,
        );
        let control = |x: f32, w: f32| r(account.right() - 15. - x - w, account.y + 18., w, 32.);
        if let Some((_, status)) = state.pending {
            ui.center(control(0., 100.), status, 13., ACCENT, true);
        } else {
            ui.tool(
                control(108., 32.),
                "globe",
                A::Cloud(Action::Browser),
                "在浏览器中管理账号与权限",
            );
            button(
                ui,
                control(0., 100.),
                "断开连接",
                "",
                Action::Disconnect,
                false,
            );
        }
        let active = project(ui, top(account.bottom()), w, project_height);
        let title = format!("云端项目   {}", state.items.len());
        let list = group(ui, top(active.bottom()), &title, list_height);
        if state.pending.is_none() {
            ui.tool(
                r(list.right() - 34., list.y - 34., 30., 30.),
                "refresh",
                A::Cloud(Action::Refresh),
                "刷新云端项目",
            );
        }
        if state.items.is_empty() {
            ui.center(list, "暂无可访问的项目", 13., MUTED, false);
        }
        let start = ((area.y - list.y) / 59.).max(0.) as usize;
        for (i, item) in state.items.iter().enumerate().skip(start) {
            let cell = r(list.x, list.y + i as f32 * 59., list.w, 59.);
            if cell.y >= area.bottom() {
                break;
            }
            if i > 0 {
                ui.line(cell.x + 57., cell.y, cell.w - 74.);
            }
            let bound = state
                .saved
                .links
                .get(&w.p().id)
                .is_some_and(|link| link.server == state.address && link.remote == item.id);
            let role = match item.role.as_str() {
                "owner" => "所有者",
                "maintainer" => "维护者",
                "editor" => "可编辑",
                "runner" => "执行者",
                _ => "只读",
            };
            let label = format!(
                "{role}   ·   v{}{}",
                item.version,
                if bound { "   ·   当前关联" } else { "" }
            );
            row(
                ui,
                r(cell.x, cell.y, cell.w - 125., cell.h),
                "layers",
                &item.name,
                &label,
                if bound { ACCENT } else { BLUE },
            );
            if state.pending.is_none() {
                let title = if bound {
                    "拉取更新"
                } else {
                    "拉取副本"
                };
                button(
                    ui,
                    r(cell.right() - 126., cell.y + 14., 110., 31.),
                    title,
                    "download",
                    Action::Pull(item.id.clone()),
                    false,
                );
            }
        }
    } else {
        login(ui, body, state);
    }
    ui.scrollbar(ui.clip.inset(3., 2.), total, w.settings_y);
}
