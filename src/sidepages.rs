//! Project preferences and local request history. History records keep their
//! original indices through filtering, so reopening a row creates the right draft.
use crate::{theme::Mode, ui::*, workbench::Work};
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

const SETTING_HEIGHT: f32 = 55.;
const GROUP_TITLE: f32 = 33.;

enum Control {
    Theme(Mode),
    Toggle(&'static str, bool, A),
    Button(&'static str, A),
    Empty,
}

// The hint is underneath the title so both remain readable on narrow screens.
struct Setting<'a>(&'static str, Color, &'a str, &'a str, Control);

fn settings(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    let width = (area.w - 48.).min(784.);
    let left = (area.x + (area.w - width) / 2.).round();
    let head = r(left, area.y + 14., width, 33.);
    ui.text(head, "设置", 21., INK, true);
    ui.button(
        r(head.right() - 108., head.y, 108., head.h),
        "新建项目",
        "plus",
        true,
        A::NewProject,
    );

    let p = &w.projects[w.project];
    let stats = format!(
        "{} 个接口   ·   {} 个场景   ·   {} 个环境",
        p.requests.len(),
        p.scenarios.len(),
        p.environments.len()
    );
    let env = p
        .environments
        .iter()
        .find(|e| e.id == p.active_env)
        .map_or("未选择", |e| e.name.as_str());
    let environment = format!("当前环境为「{env}」，私密变量仅在本次会话可用");
    let count = w.jars.get(&w.jar_key()).map_or(0, |j| j.len());
    let cookies = format!("当前环境有 {count} 条记录，按项目和环境隔离");
    use Control::{Button, Empty, Theme, Toggle};
    let groups: [(&str, &[Setting<'_>]); 3] = [
        (
            "当前项目",
            &[
                Setting(
                    "box",
                    ACCENT,
                    &p.name,
                    &stats,
                    Button("重命名", A::RenameProject),
                ),
                Setting(
                    "globe",
                    BLUE,
                    "环境变量",
                    &environment,
                    Button("管理环境", A::Environments),
                ),
                Setting(
                    "cookie",
                    method_color("POST"),
                    "会话 Cookie",
                    &cookies,
                    if count == 0 {
                        Empty
                    } else {
                        Button("清空会话", A::ClearJar)
                    },
                ),
            ],
        ),
        (
            "外观与布局",
            &[
                Setting("sun", BLUE, "主题", "可随系统外观自动切换", Theme(w.theme)),
                Setting(
                    "droplet",
                    ACCENT,
                    "液态玻璃",
                    "为导航栏和工具栏添加半透明材质",
                    Toggle("glass", w.glass, A::ToggleGlass),
                ),
                Setting(
                    "bolt",
                    method_color("POST"),
                    "界面动效",
                    "点击控件和切换页面时显示过渡动画",
                    Toggle("motion", w.motion, A::ToggleMotion),
                ),
                Setting(
                    "panel",
                    MUTED,
                    "工作台布局",
                    "恢复侧栏宽度、响应区比例和默认玻璃效果",
                    Button("恢复默认", A::ResetLayout),
                ),
            ],
        ),
        (
            "项目数据",
            &[
                Setting(
                    "download",
                    GREEN,
                    "导入项目",
                    "将 OpenAPI、Postman 或 ApiKit 的 JSON 文件导入为新项目",
                    Button("选择文件", A::Import),
                ),
                Setting(
                    "upload",
                    BLUE,
                    "导出项目",
                    "另存为 ApiKit JSON 文件，排除私密值、历史记录和测试报告",
                    Button("导出项目", A::Export),
                ),
                Setting(
                    "refresh",
                    MUTED,
                    "从本机重新载入",
                    "读取最新项目数据，未保存的修改会丢失",
                    Button("重新载入", A::Reload),
                ),
            ],
        ),
    ];

    let body = r(
        area.x,
        head.bottom() + 4.,
        area.w,
        area.bottom() - head.bottom() - 4.,
    );
    let total = groups
        .iter()
        .map(|(_, rows)| GROUP_TITLE + SETTING_HEIGHT * rows.len() as f32)
        .sum::<f32>()
        + 16.;
    w.settings_y = w.settings_y.clamp(0., (total - body.h).max(0.));
    let previous = ui.clip;
    ui.clip = body.intersect(previous);
    let mut y = body.y - w.settings_y;
    for (heading, rows) in groups {
        ui.text(
            r(left + 4., y + 2., width, GROUP_TITLE - 2.),
            heading,
            13.,
            MUTED,
            true,
        );
        y += GROUP_TITLE;
        let group = r(left, y, width, SETTING_HEIGHT * rows.len() as f32);
        ui.fill(group, MUTED.alpha(0.045), 14.);
        ui.border(group, LINE.alpha(0.74), 14.);
        for (index, row) in rows.iter().enumerate() {
            let rect = r(left, y, width, SETTING_HEIGHT);
            if rect.bottom() > body.y && rect.y < body.bottom() {
                if index > 0 {
                    ui.line(left + 56., y, width - 72.);
                }
                setting_row(ui, rect, row);
            }
            y += SETTING_HEIGHT;
        }
    }
    ui.clip = previous;
    if w.settings_y > 0. {
        ui.line(left, body.y, width);
    }
    ui.scrollbar(body.inset(3., 2.), total, w.settings_y);
}

fn setting_row(ui: &mut Ui<'_, '_>, row: Rect, setting: &Setting<'_>) {
    let Setting(icon, color, title, hint, action) = setting;
    let mark = r(row.x + 14., row.y + 12., 31., 31.);
    ui.fill(mark, color.alpha(0.11), 9.);
    ui.icon(mark.inset(6., 6.), icon, *color);
    let width = match action {
        Control::Theme(_) => 220.,
        Control::Toggle(..) => 42.,
        _ => 94.,
    };
    let b = r(row.right() - width - 16., row.y + 12., width, 31.);
    let x = row.x + 56.;
    let available = b.x - x - 12.;
    let title = folio_cpui::truncate_end(title, available, |s| ui.width(s, 14.));
    let hint = folio_cpui::truncate_end(hint, available, |s| ui.width(s, 12.3));
    ui.text(r(x, row.y + 6., available, 22.), &title, 14., INK, true);
    ui.text(r(x, row.y + 28., available, 20.), &hint, 12.3, MUTED, false);
    match action {
        Control::Theme(mode) => theme_selector(ui, b, *mode),
        Control::Toggle(key, on, act) => {
            let track = b.inset(0., 3.5);
            ui.fill(track, if *on { ACCENT } else { SOFT.alpha(0.5) }, 12.);
            let knob = ui.slide(key, r(if *on { 20. } else { 2. }, 2., 20., 20.));
            ui.fill(
                r(track.x + knob.x, track.y + knob.y, knob.w, knob.h),
                Color::hex(0xfefeff),
                10.,
            );
            if ui.hover(row) {
                ui.border(track.inset(-2., -2.), ACCENT.alpha(0.28), 14.);
            }
            ui.hit(row, act.clone());
        }
        Control::Button(label, act) => ui.button(b, label, "", false, act.clone()),
        Control::Empty => ui.center(b, "暂无记录", 12.6, SOFT, false),
    }
}

fn theme_selector(ui: &mut Ui<'_, '_>, b: Rect, mode: Mode) {
    ui.fill(b, MUTED.alpha(0.1), 11.);
    let cells = [
        (Mode::System, "跟随系统", r(2., 2., 88., b.h - 4.)),
        (Mode::Light, "浅色", r(90., 2., 64., b.h - 4.)),
        (Mode::Dark, "深色", r(154., 2., 64., b.h - 4.)),
    ];
    // Animate in local coordinates, so the thumb follows scroll and resize
    // synchronously. Labels and hit areas always stay in their own segments.
    let place = |local: Rect| r(b.x + local.x, b.y + local.y, local.w, local.h);
    if let Some((_, _, local)) = cells.iter().find(|(choice, _, _)| *choice == mode) {
        let selected = ui.slide("theme", *local);
        ui.glass(place(selected), 9.);
    }
    for (choice, label, local) in cells {
        let cell = place(local);
        let selected = mode == choice;
        if !selected && ui.hover(cell) {
            ui.fill(cell, ACCENT.alpha(0.07), 9.);
        }
        ui.center(
            cell,
            label,
            12.8,
            if selected { ACCENT } else { MUTED },
            selected,
        );
        ui.hit(cell, A::Theme(choice));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_settings_scrolls_without_moving_the_header_or_mixing_theme_hits() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut work = Work::new(rt.handle().clone(), None, true).unwrap();
        work.nav = 3;
        let mut io = Interact::default();
        let mut renderer =
            folio_render::Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
        let mut paint = |w: &mut Work, io: &mut Interact| {
            renderer.invalidate();
            assert!(renderer.draw(|f| crate::view::paint(f, io, w)));
        };
        paint(&mut work, &mut io);
        let header = io.hits.rect_of(&A::NewProject).unwrap();
        for mode in [Mode::System, Mode::Light, Mode::Dark] {
            let action = A::Theme(mode);
            let cell = io.hits.rect_of(&action).unwrap();
            assert_eq!(
                io.hits.at(cell.x + cell.w / 2., cell.y + cell.h / 2.),
                Some(&action)
            );
        }
        assert!(
            io.hits.rect_of(&A::ToggleGlass).unwrap().bottom()
                <= io.hits.rect_of(&A::ToggleMotion).unwrap().y
        );
        work.settings_y = f32::MAX;
        paint(&mut work, &mut io);
        assert!(work.settings_y > 0. && work.settings_y < 660.);
        assert_eq!(io.hits.rect_of(&A::NewProject).unwrap().y, header.y);
        assert!(
            io.hits.rect_of(&A::Import).unwrap().bottom() < io.hits.rect_of(&A::Export).unwrap().y
        );
        assert!(
            io.hits.rect_of(&A::Export).unwrap().bottom() < io.hits.rect_of(&A::Reload).unwrap().y
        );
    }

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
