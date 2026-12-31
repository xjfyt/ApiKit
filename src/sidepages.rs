//! Project preferences and local request history. History records keep their
//! original indices through filtering, so reopening a row creates the right draft.
use crate::{ui::*, workbench::Work};
use apikit_core::History;
use chrono::{DateTime, Local};

const TINT: Color = Color::hex(0xf5f6fb);
const ROW: f32 = 60.;

pub fn draw(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    let old = ui.clip;
    ui.clip = old.intersect(area);
    if w.nav == 2 {
        history(ui, area, w);
    } else {
        settings(ui, area, w);
    }
    ui.clip = old;
}

fn matches(item: &History, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let q = &item.request;
    let status = item.status.to_string();
    let haystack = [&q.name, &q.folder, &q.method, &q.url, &status, &item.error];
    query.split_whitespace().all(|word| {
        haystack
            .iter()
            .any(|s| s.contains(word) || s.to_lowercase().contains(word))
    })
}

fn history(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    let pad = 24.;
    let left = area.x + pad;
    let top = area.y + 18.;
    let width = area.w - 2. * pad;
    let right = left + width;
    let query = w.filter.trim().to_lowercase();
    let history = &w.projects[w.project].history;
    let indexes: Vec<_> = history
        .iter()
        .enumerate()
        .filter_map(|(i, h)| matches(h, &query).then_some(i))
        .collect();
    ui.text(r(left, top, 93., 34.), "请求历史", 20., INK, true);
    let count = if query.is_empty() {
        format!("{} 条", history.len())
    } else {
        format!("{} / {} 条", indexes.len(), history.len())
    };
    ui.text(r(left + 96., top, 145., 34.), &count, 13., MUTED, false);
    let search = r(right - 441., top, 322., 34.);
    ui.fill(search, TINT, 11.);
    ui.border(search, LINE, 11.);
    ui.icon(r(search.x + 10., search.y + 9., 16., 16.), "search", SOFT);
    ui.input(
        r(search.x + 29., search.y + 1., search.w - 63., 32.),
        F::Filter,
        &w.filter,
        "搜索接口、地址、方法或状态码",
        false,
        false,
    );
    if !w.filter.is_empty() {
        ui.tool(
            r(search.right() - 31., search.y + 3., 28., 28.),
            "close",
            A::ClearFilter,
            "清除搜索",
        );
    }
    if !history.is_empty() {
        ui.button(
            r(right - 108., top, 108., 34.),
            "清空历史",
            "trash",
            false,
            A::ClearHistory,
        );
    }
    ui.text(
        r(left, top + 37., width, 24.),
        "仅保留最近 30 天内的 1,000 条记录。点击记录可打开草稿，确认后再发送。",
        12.5,
        MUTED,
        false,
    );
    let head = r(left, top + 76., width, 35.);
    ui.fill(head, TINT, 9.);
    for (x, sz, s) in [
        (left + 16., 65., "方法"),
        (left + 97., width - 546., "接口与地址"),
        (right - 411., 89., "状态"),
        (right - 319., 87., "耗时"),
        (right - 226., 94., "响应大小"),
        (right - 125., 92., "请求时间"),
    ] {
        ui.text(r(x, head.y, sz, head.h), s, 12.5, MUTED, true);
    }
    let body = r(
        left,
        head.bottom() + 3.,
        width,
        area.bottom() - head.bottom() - 12.,
    );
    let total = ROW * indexes.len() as f32;
    w.settings_y = w.settings_y.clamp(0., (total - body.h).max(0.));
    if indexes.is_empty() {
        let y = body.y + body.h * 0.43;
        let mid = body.x + body.w / 2.;
        let empty = history.is_empty();
        ui.fill(r(mid - 27., y - 62., 54., 54.), PALE, 18.);
        ui.icon(
            r(mid - 13., y - 48., 26., 26.),
            if empty { "history" } else { "search" },
            ACCENT,
        );
        ui.center(
            r(body.x, y + 4., body.w, 25.),
            if empty {
                "暂无请求历史"
            } else {
                "没有匹配的请求"
            },
            16.,
            INK,
            true,
        );
        ui.center(
            r(body.x, y + 32., body.w, 22.),
            if empty {
                "手动发送的请求会出现在这里"
            } else {
                "试试其他关键词，或清除搜索条件"
            },
            13.,
            MUTED,
            false,
        );
        if empty {
            ui.button(
                r(mid - 61., y + 69., 122., 34.),
                "快捷请求",
                "plus",
                true,
                A::New,
            );
        } else {
            ui.button(
                r(mid - 55., y + 69., 110., 34.),
                "清除搜索",
                "close",
                false,
                A::ClearFilter,
            );
        }
        return;
    }
    let old = ui.clip;
    ui.clip = body.intersect(old);
    let first = (w.settings_y / ROW).floor() as usize;
    let visible = (body.h / ROW).ceil() as usize + 1;
    for (i, &idx) in indexes.iter().enumerate().skip(first).take(visible) {
        let row = r(body.x, body.y + i as f32 * ROW - w.settings_y, width, ROW);
        history_row(ui, row, idx, &history[idx]);
    }
    ui.clip = old;
    ui.scrollbar(r(area.x, body.y, area.w - 4., body.h), total, w.settings_y);
}

fn history_row(ui: &mut Ui<'_, '_>, b: Rect, idx: usize, h: &History) {
    let q = &h.request;
    let y = b.y;
    let right = b.right();
    let hot = ui.hover(b);
    if hot {
        ui.fill(b.inset(0., 1.), PALE.alpha(0.66), 10.);
        ui.io.hint = if h.error.is_empty() {
            "打开为新草稿".into()
        } else {
            h.error.clone()
        };
    }
    ui.hit(b, A::History(idx));
    let color = method_color(&q.method);
    let chip = r(b.x + 10., y + 18., 64., 24.);
    ui.fill(chip, color.alpha(0.09), 8.);
    ui.center(chip, &q.method, 11.5, color, true);
    let x = b.x + 97.;
    let len = b.w - 525.;
    let title = if q.name.is_empty() {
        "快捷请求"
    } else {
        q.name.as_str()
    };
    let title = folio_cpui::truncate_end(title, len - 6., |s| ui.width(s, 14.));
    ui.text(
        r(x, y + 7., len, 22.),
        &title,
        14.,
        if hot { ACCENT } else { INK },
        true,
    );
    let raw = &q.url[..q.url.floor_char_boundary(512.min(q.url.len()))];
    let url = folio_cpui::truncate_middle(raw, len - 5., |s| ui.width(s, 12.4));
    ui.text(r(x, y + 30., len, 21.), &url, 12.4, MUTED, false);
    let (status, tone) = match h.status {
        0 => ("未完成".to_owned(), RED),
        200..=299 => (h.status.to_string(), GREEN),
        300..=399 => (h.status.to_string(), BLUE),
        _ => (h.status.to_string(), RED),
    };
    ui.fill(r(right - 411., y + 27., 6., 6.), tone, 3.);
    ui.text(r(right - 396., y, 67., b.h), &status, 13., tone, true);
    let elapsed = if h.elapsed_ms < 1000 {
        format!("{} ms", h.elapsed_ms)
    } else {
        format!("{:.2} s", h.elapsed_ms as f64 / 1000.)
    };
    ui.text(r(right - 319., y, 87., b.h), &elapsed, 13., MUTED, false);
    let bytes = match h.size {
        _ if h.status == 0 => "—".to_owned(),
        0..=1023 => format!("{} B", h.size),
        1024..=1_048_575 => format!("{:.1} KiB", h.size as f64 / 1024.),
        _ => format!("{:.2} MiB", h.size as f64 / 1_048_576.),
    };
    ui.text(r(right - 226., y, 89., b.h), &bytes, 13., MUTED, false);
    if let Ok(seconds) = i64::try_from(h.created)
        && let Some(utc) = DateTime::from_timestamp(seconds, 0)
    {
        let date = utc.with_timezone(&Local);
        ui.text(
            r(right - 125., y + 9., 90., 21.),
            &date.format("%H:%M:%S").to_string(),
            13.,
            INK,
            false,
        );
        ui.text(
            r(right - 125., y + 30., 90., 21.),
            &date.format("%Y-%m-%d").to_string(),
            12.,
            MUTED,
            false,
        );
    }
    ui.icon(
        r(right - 26., y + 22., 16., 16.),
        "right",
        if hot { ACCENT } else { SOFT },
    );
    ui.line(b.x + 10., b.bottom() - 1., b.w - 20.);
}

fn settings(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    let width = (area.w - 70.).min(940.);
    let left = area.x + (area.w - width) * 0.5;
    let right = left + width;
    let content = 612.;
    w.settings_y = w.settings_y.clamp(0., (content - area.h).max(0.));
    let top = area.y + 24. - w.settings_y;
    let p = w.p();
    ui.text(r(left, top, width - 145., 32.), "项目设置", 21., INK, true);
    ui.button(
        r(right - 112., top, 112., 34.),
        "新建项目",
        "plus",
        true,
        A::NewProject,
    );
    let summary = r(left, top + 52., width, 84.);
    ui.gradient(
        summary,
        16.,
        Color::hex(0xf1edff),
        Color::hex(0xeaf6ff),
        110.,
    );
    ui.border(summary, Color::hex(0xe1e1f6), 16.);
    let mark = r(left + 17., summary.y + 18., 48., 48.);
    ui.glass(mark, 14.);
    ui.icon(mark.inset(11., 11.), "layers", ACCENT);
    let name = folio_cpui::truncate_end(&p.name, width - 240., |s| ui.width(s, 18.));
    ui.text(
        r(left + 82., summary.y + 14., width - 232., 29.),
        &name,
        18.,
        INK,
        true,
    );
    let stats = format!(
        "{} 个接口     ·     {} 个场景     ·     {} 个环境",
        p.requests.len(),
        p.scenarios.len(),
        p.environments.len()
    );
    ui.text(
        r(left + 82., summary.y + 43., width - 232., 25.),
        &stats,
        12.7,
        MUTED,
        false,
    );
    ui.button(
        r(right - 120., summary.y + 25., 102., 34.),
        "重命名",
        "edit",
        false,
        A::RenameProject,
    );
    let env = p
        .environments
        .iter()
        .find(|e| e.id == p.active_env)
        .map_or("未选择", |e| e.name.as_str());
    let count = w.jars.get(&w.jar_key()).map_or(0, |j| j.len());
    let items = [
        (
            "环境与会话",
            "globe",
            BLUE,
            "环境变量",
            format!("当前环境为「{env}」，私密值仅在本次会话可用。"),
            "管理环境",
            A::Environments,
        ),
        (
            "",
            "cookie",
            Color::hex(0xc97719),
            "会话 Cookie",
            format!("当前环境有 {count} 条，按项目和环境隔离。"),
            "清空会话",
            A::ClearJar,
        ),
        (
            "项目数据",
            "download",
            GREEN,
            "导入与导出",
            "支持 OpenAPI、Postman 和 ApiKit 项目 JSON。导入会创建新项目。".into(),
            "导入项目",
            A::Import,
        ),
        (
            "",
            "refresh",
            BLUE,
            "重新载入",
            "从本机读取最新项目，未保存的编辑将被丢弃。".into(),
            "重新载入",
            A::Reload,
        ),
        (
            "界面",
            "droplet",
            ACCENT,
            "液态玻璃",
            "在导航栏和工具栏显示半透明材质。".into(),
            "",
            A::ToggleGlass,
        ),
        (
            "",
            "panel",
            MUTED,
            "工作台布局",
            "恢复侧栏宽度、响应区比例和默认玻璃效果。".into(),
            "恢复默认",
            A::ResetLayout,
        ),
    ];
    let mut y = top + 145.;
    for (section, icon, tint, name, desc, label, act) in items {
        if !section.is_empty() {
            ui.text(r(left + 3., y, width, 32.), section, 13., MUTED, true);
            y += 33.;
            ui.fill(r(left, y, width, 110.), TINT.alpha(0.64), 14.);
            ui.border(r(left, y, width, 110.), LINE.alpha(0.88), 14.);
        } else {
            ui.line(left + 56., y, width - 74.);
        }
        let tile = r(left + 14., y + 12., 31., 31.);
        ui.fill(tile, tint.alpha(0.1), 9.);
        ui.icon(tile.inset(6., 6.), icon, tint);
        let limit = if act == A::Import {
            right - 233.
        } else {
            right - 128.
        };
        ui.text(r(left + 58., y, 105., 55.), name, 13.7, INK, true);
        let description =
            folio_cpui::truncate_end(&desc, limit - left - 166., |s| ui.width(s, 12.6));
        ui.text(
            r(left + 162., y, limit - left - 162., 55.),
            &description,
            12.6,
            MUTED,
            false,
        );
        let bx = r(right - 110., y + 12., 94., 31.);
        match act {
            A::ToggleGlass => {
                let track = r(right - 64., y + 15., 44., 25.);
                ui.fill(track, if w.glass { ACCENT } else { SOFT.alpha(0.5) }, 12.5);
                let knob = r(
                    track.x + if w.glass { 21.5 } else { 2.5 },
                    track.y + 2.5,
                    20.,
                    20.,
                );
                ui.fill(knob, WHITE, 10.);
                if ui.hover(bx) {
                    ui.border(track.inset(-2., -2.), ACCENT.alpha(0.28), 14.5);
                }
                ui.hit(bx, act);
            }
            A::Import => {
                ui.button(r(bx.x - 105., bx.y, bx.w, bx.h), label, "", false, act);
                ui.button(bx, "导出项目", "", false, A::Export);
            }
            A::ClearJar if count == 0 => ui.center(bx, "暂无记录", 12.6, SOFT, false),
            _ => ui.button(bx, label, "", false, act),
        }
        y += 55.;
    }
    ui.scrollbar(area.inset(3., 2.), content, w.settings_y);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_across_method_path_name_and_status() {
        let mut h = History {
            status: 201,
            ..History::default()
        };
        h.request.name = "新增商品".into();
        h.request.method = "POST".into();
        h.request.url = "{{baseUrl}}/Items".into();
        assert!(matches(&h, "post items 商 201"));
        assert!(!matches(&h, "商品 get"));
        assert!(!matches(&h, "商品 500"));
    }
}
