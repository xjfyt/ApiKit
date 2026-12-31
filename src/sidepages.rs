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

const SETTING_HEIGHT: f32 = 64.;
const GROUP_TITLE: f32 = 40.;
pub(crate) fn app_settings(page: usize) -> bool {
    matches!(page, 3..=5)
}

pub(crate) const PAGES: [(&str, &str); 7] = [
    ("基本设置", "sliders"),
    ("环境与会话", "globe"),
    ("项目数据", "database"),
    ("外观与布局", "sun"),
    ("快捷键", "terminal"),
    ("代理与证书", "lock"),
    ("云端同步", "refresh"),
];

/// The outer frame and glass material are shared with the request sidebar.
pub fn settings_sidebar(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    let old = ui.clip;
    ui.clip = old.intersect(area);
    let index = w.settings_page.min(PAGES.len() - 1);
    let global = app_settings(index);
    let pages: &[usize] = if global { &[3, 4, 5] } else { &[0, 1, 2, 6] };
    let x = area.x + 18.;
    ui.text(
        r(x, area.y + 10., area.w - 36., 32.),
        if global {
            "全局设置"
        } else {
            "项目设置"
        },
        17.,
        INK,
        true,
    );
    ui.text(
        r(x, area.y + 43., area.w - 36., 22.),
        if global {
            "本机所有项目"
        } else {
            &w.p().name
        },
        12.5,
        MUTED,
        false,
    );
    ui.line(x, area.y + 77., area.w - 36.);
    let slot = |row: usize| {
        r(
            area.x + 10.,
            area.y + 91. + row as f32 * 45.,
            area.w - 20.,
            39.,
        )
    };
    let selected = ui.slide(
        "settings-nav",
        slot(pages.iter().position(|&p| p == index).unwrap_or(0)),
    );
    ui.gradient(selected, 12., Color::hex(0xded8ff), PALE, 112.);
    ui.border(selected, WHITE.alpha(0.65), 12.);
    for (row, &i) in pages.iter().enumerate() {
        let (title, icon) = PAGES[i];
        let cell = slot(row);
        let on = i == index;
        let heat = ui.io.motion.heat(cell, ui.hover(cell));
        if !on && heat > 0. {
            ui.fill(cell, ACCENT.alpha(0.065 * heat), 12.)
        }
        ui.icon(
            r(cell.x + 12., cell.y + 10., 18., 18.),
            icon,
            if on { ACCENT } else { MUTED },
        );
        ui.text(
            r(cell.x + 41., cell.y, cell.w - 48., cell.h),
            title,
            13.7,
            if on { ACCENT } else { INK },
            on,
        );
        if i == 6 && w.cloud.connected() {
            ui.fill(r(cell.right() - 20., cell.y + 16., 7., 7.), GREEN, 4.)
        }
        ui.hit(cell, A::SettingsPage(i));
    }
    ui.line(area.x + 14., area.bottom() - 57., area.w - 28.);
    let button = r(area.x + 12., area.bottom() - 46., area.w - 24., 34.);
    if global {
        ui.button(button, "查看所有项目", "home", false, A::Nav(5));
    } else {
        ui.button(button, "新建项目", "plus", false, A::NewProject);
    }
    ui.clip = old;
}

enum Control {
    Theme(Mode),
    Toggle(&'static str, bool, A),
    Button(&'static str, A),
    Empty,
    Current,
}

struct Setting<'a>(&'static str, Color, &'a str, &'a str, Control);

fn settings(ui: &mut Ui<'_, '_>, area: Rect, w: &mut Work) {
    let width = (area.w - 52.).min(900.);
    let left = (area.x + (area.w - width) / 2.).round();
    let head = r(left, area.y + 18., width, 34.);
    let page = w.settings_page.min(PAGES.len() - 1);
    ui.text(head, PAGES[page].0, 21., INK, true);
    let p = &w.projects[w.project];
    if !app_settings(page) {
        let name = folio_cpui::truncate_end(&p.name, 195., |s| ui.width(s, 13.));
        let size = ui.width(&name, 13.) + 23.;
        ui.icon(r(head.right() - size, head.y + 9., 16., 16.), "box", ACCENT);
        ui.text(
            r(head.right() - size + 22., head.y, size - 21., head.h),
            &name,
            13.,
            MUTED,
            false,
        );
    }
    let body = r(
        area.x,
        head.bottom() + 4.,
        area.w,
        area.bottom() - head.bottom() - 4.,
    );
    let prior = ui.clip;
    ui.clip = body.intersect(prior);
    let content = r(left, body.y, width, body.h);
    if page == 6 {
        crate::cloud::draw(ui, content, w);
    } else if page == 4 {
        shortcuts(ui, content, &mut w.settings_y);
    } else if page == 5 {
        crate::network::draw(ui, content, w);
    } else {
        let env = p.environments.iter().find(|e| e.id == p.active_env);
        let current = env.map_or("未选择", |e| e.name.as_str());
        let count = w.jars.get(&w.jar_key()).map_or(0, |j| j.len());
        let cookies = format!("当前环境有 {count} 条记录，按项目和环境隔离");
        let requests = format!(
            "{} 个模块   ·   {} 个接口   ·   {} 个快捷请求",
            p.modules.len() + 1,
            p.requests.iter().filter(|q| !q.quick).count(),
            p.requests.iter().filter(|q| q.quick).count()
        );
        let scenarios = format!(
            "{} 个场景   ·   {} 份运行报告",
            p.scenarios.len(),
            p.reports.len()
        );
        let history = format!(
            "已保留 {} 条请求记录，最多保留最近 30 天内的 1,000 条",
            p.history.len()
        );
        let reports = format!("已保留 {} 份运行报告，最多保留最近 100 份", p.reports.len());
        let variables = format!(
            "{} 个环境，私密值可手动存入系统钥匙串",
            p.environments.len()
        );
        use Control::{Button, Current, Empty, Theme, Toggle};
        match page {
            0 => groups(
                ui,
                content,
                &mut w.settings_y,
                &[
                    (
                        "项目信息",
                        &[
                            Setting(
                                "box",
                                ACCENT,
                                "项目名称",
                                &p.name,
                                Button("编辑", A::RenameProject),
                            ),
                            Setting(
                                "file",
                                BLUE,
                                "项目简介",
                                p.description
                                    .lines()
                                    .next()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("还没有填写项目简介"),
                                Button("编辑简介", A::RenameProject),
                            ),
                            Setting(
                                "code",
                                BLUE,
                                "项目 ID",
                                &p.id,
                                Button("复制 ID", A::Copy(p.id.clone())),
                            ),
                            Setting(
                                "globe",
                                GREEN,
                                "当前环境",
                                current,
                                Button("管理环境", A::Environments),
                            ),
                        ],
                    ),
                    (
                        "项目概览",
                        &[
                            Setting(
                                "folder",
                                BLUE,
                                "接口管理",
                                &requests,
                                Button("查看接口", A::Nav(0)),
                            ),
                            Setting(
                                "book",
                                GREEN,
                                "项目文档",
                                &format!(
                                    "{} 篇 Markdown   ·   {} 个数据模型",
                                    p.documents.len(),
                                    p.models.len()
                                ),
                                Button("查看文档", A::Nav(4)),
                            ),
                            Setting(
                                "automation",
                                ACCENT,
                                "自动化测试",
                                &scenarios,
                                Button("查看场景", A::Nav(1)),
                            ),
                            Setting(
                                "history",
                                MUTED,
                                "请求历史",
                                &history,
                                Button("查看历史", A::Nav(2)),
                            ),
                        ],
                    ),
                ],
            ),
            1 => {
                let items = p
                    .environments
                    .iter()
                    .map(|e| (e.name.clone(), A::PickEnv(e.id.clone())))
                    .collect();
                groups(
                    ui,
                    content,
                    &mut w.settings_y,
                    &[
                        (
                            "项目环境",
                            &[
                                Setting(
                                    "globe",
                                    BLUE,
                                    "当前环境",
                                    current,
                                    if p.environments.len() > 1 {
                                        Button("切换环境", A::Select(items))
                                    } else if env.is_some() {
                                        Current
                                    } else {
                                        Empty
                                    },
                                ),
                                Setting(
                                    "braces",
                                    ACCENT,
                                    "环境变量",
                                    &variables,
                                    Button("管理变量", A::Environments),
                                ),
                            ],
                        ),
                        (
                            "本地会话",
                            &[Setting(
                                "cookie",
                                method_color("POST"),
                                "会话 Cookie",
                                &cookies,
                                if count == 0 {
                                    Empty
                                } else {
                                    Button("清空会话", A::ClearJar)
                                },
                            )],
                        ),
                    ],
                );
            }
            2 => groups(
                ui,
                content,
                &mut w.settings_y,
                &[
                    (
                        "导入与导出",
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
                    (
                        "历史与报告",
                        &[
                            Setting(
                                "history",
                                BLUE,
                                "请求历史",
                                &history,
                                if p.history.is_empty() {
                                    Empty
                                } else {
                                    Button("清空历史", A::ClearHistory)
                                },
                            ),
                            Setting(
                                "file",
                                ACCENT,
                                "运行报告",
                                &reports,
                                if p.reports.is_empty() {
                                    Empty
                                } else {
                                    Button("清空报告", A::ClearReports)
                                },
                            ),
                        ],
                    ),
                ],
            ),
            _ => groups(
                ui,
                content,
                &mut w.settings_y,
                &[
                    (
                        "界面外观",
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
                        ],
                    ),
                    (
                        "布局",
                        &[Setting(
                            "panel",
                            MUTED,
                            "工作台布局",
                            "恢复侧栏宽度、响应区比例和默认玻璃效果",
                            Button("恢复默认", A::ResetLayout),
                        )],
                    ),
                ],
            ),
        }
    }
    ui.clip = prior;
    if w.settings_y > 0. {
        ui.line(left, body.y, width);
    }
}

fn groups(ui: &mut Ui<'_, '_>, body: Rect, offset: &mut f32, sections: &[(&str, &[Setting<'_>])]) {
    let total = sections
        .iter()
        .map(|(_, rows)| GROUP_TITLE + SETTING_HEIGHT * rows.len() as f32)
        .sum::<f32>()
        + 16.;
    *offset = offset.clamp(0., (total - body.h).max(0.));
    let mut y = body.y - *offset;
    for (heading, rows) in sections {
        let group = group_panel(ui, body, heading, y, SETTING_HEIGHT * rows.len() as f32);
        for (index, row) in rows.iter().enumerate() {
            let rect = r(
                body.x,
                group.y + index as f32 * SETTING_HEIGHT,
                body.w,
                SETTING_HEIGHT,
            );
            if rect.bottom() > body.y && rect.y < body.bottom() {
                if index > 0 {
                    ui.line(body.x + 56., rect.y, body.w - 72.);
                }
                setting_row(ui, rect, row);
            }
        }
        y = group.bottom();
    }
    ui.scrollbar(ui.clip.inset(3., 2.), total, *offset);
}

fn group_panel(ui: &mut Ui<'_, '_>, body: Rect, title: &str, y: f32, height: f32) -> Rect {
    ui.text(
        r(body.x + 3., y + 3., body.w - 6., GROUP_TITLE - 3.),
        title,
        13.,
        MUTED,
        true,
    );
    let group = r(body.x, y + GROUP_TITLE, body.w, height);
    ui.fill(group, MUTED.alpha(0.045), 14.);
    ui.border(group, LINE.alpha(0.74), 14.);
    group
}

fn shortcuts(ui: &mut Ui<'_, '_>, body: Rect, offset: &mut f32) {
    const ROW_H: f32 = 42.;
    let key = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    };
    type ShortcutList = (&'static str, &'static [(&'static str, &'static str)]);
    let sections: [ShortcutList; 3] = [
        (
            "工作台",
            &[
                ("新建快捷请求", "T"),
                ("全局搜索与命令", "K"),
                ("导入 cURL", "I"),
                ("导入项目", "O"),
                ("切换侧栏", "B"),
                ("下一个标签", "Ctrl + Tab"),
                ("上一个标签", "Ctrl + Shift + Tab"),
                ("打开设置", ","),
            ],
        ),
        (
            "请求与测试",
            &[
                ("聚焦地址栏", "L"),
                ("发送请求或运行场景", "Enter"),
                ("查找响应内容", "F"),
                ("全选响应文本", "A"),
                ("复制响应选区", "C"),
                ("保存接口或场景", "S"),
                ("关闭请求标签", "W"),
                ("关闭弹窗或停止运行", "Esc"),
            ],
        ),
        (
            "请求代码",
            &[
                ("查看已发送请求的代码，未发送时预览草稿", "Shift + G"),
                ("复制当前代码（未编辑文本时）", "C"),
                ("切换语言", "← / →"),
            ],
        ),
    ];
    let total = sections
        .iter()
        .map(|(_, items)| GROUP_TITLE + ROW_H * items.len() as f32)
        .sum::<f32>()
        + 16.;
    *offset = offset.clamp(0., (total - body.h).max(0.));
    let mut y = body.y - *offset;
    for (title, items) in sections {
        let group = group_panel(ui, body, title, y, ROW_H * items.len() as f32);
        for (i, (label, shortcut)) in items.iter().enumerate() {
            let top = group.y + i as f32 * ROW_H;
            if top + ROW_H < body.y || top >= body.bottom() {
                continue;
            }
            if i > 0 {
                ui.line(body.x + 16., top, body.w - 32.);
            }
            ui.text(
                r(body.x + 16., top, body.w - 185., ROW_H),
                label,
                13.4,
                INK,
                false,
            );
            let value = if matches!(
                *shortcut,
                "Esc" | "← / →" | "Ctrl + Tab" | "Ctrl + Shift + Tab"
            ) {
                (*shortcut).to_owned()
            } else {
                format!("{key} + {shortcut}")
            };
            let span = ui.width(&value, 12.6) + 24.;
            let badge = r(body.right() - span - 16., top + 8., span, 26.);
            ui.fill(badge, WHITE, 7.);
            ui.border(badge, LINE, 7.);
            ui.center(badge, &value, 12.6, MUTED, true);
        }
        y = group.bottom();
    }
    ui.scrollbar(ui.clip.inset(3., 2.), total, *offset);
}

fn setting_row(ui: &mut Ui<'_, '_>, row: Rect, setting: &Setting<'_>) {
    let Setting(icon, color, title, hint, action) = setting;
    let mark = r(row.x + 14., row.y + 16.5, 31., 31.);
    ui.fill(mark, color.alpha(0.11), 9.);
    ui.icon(mark.inset(6., 6.), icon, *color);
    let width = match action {
        Control::Theme(_) => 220.,
        Control::Toggle(..) => 42.,
        _ => 94.,
    };
    let b = r(row.right() - width - 16., row.y + 16.5, width, 31.);
    let x = row.x + 56.;
    let available = b.x - x - 12.;
    let title = folio_cpui::truncate_end(title, available, |s| ui.width(s, 14.));
    let hint = folio_cpui::truncate_end(hint, available, |s| ui.width(s, 12.3));
    ui.text(r(x, row.y + 10., available, 22.), &title, 14., INK, true);
    ui.text(r(x, row.y + 32., available, 20.), &hint, 12.3, MUTED, false);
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
        Control::Current => ui.center(b, "使用中", 12.6, GREEN, true),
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
    fn compact_settings_preserve_navigation_and_page_specific_hits() {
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
        assert!(io.hits.rect_of(&A::NewProject).is_some());
        let rename = io.hits.rect_of(&A::RenameProject).unwrap();
        for i in [0, 1, 2, 6] {
            let action = A::SettingsPage(i);
            let cell = io.hits.rect_of(&action).unwrap();
            assert!(cell.right() < rename.x);
            assert_eq!(io.hits.at(cell.x + 5., cell.y + 5.), Some(&action));
        }
        assert!(io.hits.rect_of(&A::ToggleGlass).is_none());
        work.settings_page = 1;
        paint(&mut work, &mut io);
        assert!(io.hits.rect_of(&A::Environments).is_some());
        work.settings_page = 3;
        paint(&mut work, &mut io);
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
        work.settings_page = 4;
        work.settings_y = f32::MAX;
        paint(&mut work, &mut io);
        assert!(work.settings_y > 0. && work.settings_y < 660.);
        assert!(io.hits.rect_of(&A::NewProject).is_none());
        assert!(io.hits.rect_of(&A::SettingsPage(6)).is_none());
        work.settings_page = 2;
        paint(&mut work, &mut io);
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
