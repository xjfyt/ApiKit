//! Fit response tabs to the available space, moving status to its own row
//! when tools and labels would otherwise compete with each other.
use super::{Action, Page, Viewer, bytes, status};
use crate::ui::*;
use apikit_core::{Request, Response};

struct Tab {
    page: Page,
    label: String,
    width: f32,
}

pub(super) fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    v: &Viewer,
    res: Option<&Response>,
    req: &Request,
    running: bool,
    peers: bool,
) -> f32 {
    let ready = res.is_some() || (!running && !req.example.is_empty());
    let actual = v.page == Page::Actual;
    let small = area.w < 870.;
    let mut font = if small { 12.4 } else { 13.4 };
    let mut gap = if small { 11. } else { 16. };
    let checks = res.map_or_else(
        || {
            if req.rules.is_empty() {
                "断言".into()
            } else {
                format!("断言  {}", req.rules.len())
            }
        },
        |r| {
            if r.checks.is_empty() {
                "断言".into()
            } else {
                format!(
                    "断言  {}/{}",
                    r.checks.iter().filter(|c| c.passed).count(),
                    r.checks.len()
                )
            }
        },
    );
    let mut tabs = Vec::new();
    let stream = res.is_some_and(|r| !r.stream.is_empty());
    let insight = res.and_then(|r| r.insight.as_ref());
    let media = if v.media.as_ref().is_some_and(|m| m.is_video()) {
        "视频"
    } else {
        "图片"
    };
    for (page, label, visible) in [
        (
            Page::Model,
            "模型输出",
            res.is_some_and(|r| r.llm.is_some()),
        ),
        (Page::Events, "SSE 事件", stream),
        (Page::Replay, "回放", stream && !running),
        (Page::Duel, "模型对比", peers && !running),
        (
            Page::Agent,
            "Agent",
            insight.is_some_and(|i| !i.steps.is_empty()),
        ),
        (
            Page::Decision,
            "决策",
            insight.is_some_and(|i| i.decision.is_some()),
        ),
        (Page::Media, media, v.media.is_some()),
        (Page::Pretty, "格式化", !stream),
        (Page::Raw, "原文", true),
        (Page::Headers, "Headers", true),
        (Page::Cookies, "Cookies", true),
        (Page::Actual, "实际请求", !running),
        (Page::Checks, checks.as_str(), !running),
        (Page::Timing, "耗时", res.is_some()),
        (Page::Compare, "对比", !running && v.baseline.is_some()),
    ] {
        if visible && ready {
            tabs.push(Tab {
                page,
                label: label.to_owned(),
                width: ui.width(label, font).ceil() + 6.,
            });
        }
    }
    let reveal = res.is_some() && matches!(v.page, Page::Headers | Page::Cookies);
    let needed = |tabs: &[Tab], gap: f32| {
        tabs.iter().map(|t| t.width + gap).sum::<f32>() + if reveal { 32. } else { 0. } + 21.
    };
    if needed(&tabs, gap) > area.w {
        gap = 6.;
        font = 12.;
        for t in &mut tabs {
            let short = match t.page {
                Page::Model => "模型",
                Page::Events => "SSE",
                Page::Duel => "并排",
                Page::Compare => "前后",
                Page::Headers => "头部",
                Page::Actual => "请求",
                Page::Checks => "断言",
                _ => continue,
            };
            t.label = short.to_owned();
            t.width = ui.width(short, font).ceil() + 6.;
        }
    }
    let tabs_end = area.x + needed(&tabs, gap);
    let mut end = area.right() - 13.;
    let y = area.y + 4.;
    let mut tool = |icon: &str, action: A, tip: &str| {
        end -= 31.;
        ui.tool(r(end, y + 4., 30., 30.), icon, action, tip);
    };
    tool("expand", A::Expand, "展开 / 恢复响应区");
    if ready {
        if !running {
            tool("download", A::Resp(Action::Save), "另存原始响应正文");
        }
        tool(
            "copy",
            A::Resp(Action::Copy),
            match v.page {
                Page::Actual => "复制实际请求摘要",
                Page::Model => "复制当前分区的 Markdown 或文本",
                Page::Media => "复制媒体信息",
                Page::Events => "复制事件数据",
                _ => "复制当前视图",
            },
        );
        tool(
            "search",
            A::Resp(Action::Search),
            match v.page {
                Page::Actual => "在请求摘要中查找",
                Page::Model => "在 Markdown 源码中查找",
                Page::Media => "在媒体信息中查找",
                _ => "在当前视图中查找",
            },
        );
        if res.is_some() && !running && !actual {
            if area.right() - 13. - 4. * 31. - tabs_end > 325. {
                end -= 104.;
                ui.button(
                    r(end, y + 4., 96., 30.),
                    "请求代码",
                    "code",
                    false,
                    A::CodeSent,
                );
            } else {
                tool("code", A::CodeSent, "查看请求代码");
            }
        }
    }
    let unified = ready && end - tabs_end >= 176.;
    if !unified {
        ui.text(r(area.x + 18., y, 84., 38.), "返回响应", 15., INK, true);
    }
    let (label, tone) = if running {
        (
            if res.is_some() {
                "接收中"
            } else {
                "请求中"
            }
            .into(),
            ACCENT,
        )
    } else if let Some(r) = res {
        if r.error.contains("取消") {
            ("已取消".into(), MUTED)
        } else if !r.error.is_empty() {
            (
                if r.status == 0 {
                    "请求失败"
                } else {
                    "已中断"
                }
                .into(),
                RED,
            )
        } else {
            (
                status(r.status),
                match r.status {
                    200..=299 => GREEN,
                    300..=399 => BLUE,
                    _ => RED,
                },
            )
        }
    } else if ready {
        ("响应示例".into(), ACCENT)
    } else {
        return area.y + 42.;
    };
    let mut x = if unified {
        (end - 224.).max(tabs_end)
    } else {
        area.x + 99.
    };
    let bw = (ui.width(&label, 12.5) + 22.).min((end - x - 94.).max(46.));
    let badge = r(x, y + 7.5, bw, 23.);
    ui.fill(badge, tone.alpha(0.10), 11.5);
    ui.center(badge, &label, 12.5, tone, true);
    if ui.hover(badge) {
        ui.io.hint = label;
    }
    x += bw + 12.;
    if let Some(res) = res {
        for (icon, text) in [
            ("clock", super::timing::total(res)),
            ("box", bytes(res.size)),
        ] {
            let width = ui.width(&text, 12.6) + 25.;
            if x + width > end - 2. {
                break;
            }
            let cell = r(x - 5., y + 4., width + 4., 30.);
            let hot = icon == "clock" && ui.hover(cell);
            if icon == "clock" {
                ui.hit(cell, A::Resp(Action::Tab(Page::Timing)));
                if hot {
                    ui.fill(cell, PALE, 8.);
                    ui.io.hint = format!("点击查看耗时明细  ·  总计 {}", super::timing::total(res));
                }
            }
            let c = if hot { ACCENT } else { MUTED };
            ui.icon(
                r(x, y + 11.5, 15., 15.),
                icon,
                if hot { ACCENT } else { SOFT },
            );
            ui.text(r(x + 20., y, width - 17., 38.), &text, 12.6, c, false);
            x += width + 6.;
        }
        if res.truncated && !running && x + 50. < end {
            ui.text(r(x, y, 50., 38.), "已截断", 12., RED, true);
        }
    } else if running {
        ui.text(
            r(x, y, end - x, 38.),
            &format!("{} ms", v.waiting_ms()),
            12.6,
            MUTED,
            false,
        );
    }
    if !ready {
        return area.y + 42.;
    }
    x = area.x + 17.;
    let y = area.y + if unified { 8. } else { 42. };
    for t in tabs {
        let b = r(x - 2., y, t.width, 30.);
        let active = v.page == t.page;
        let warn =
            t.page == Page::Checks && res.is_some_and(|r| r.checks.iter().any(|c| !c.passed));
        let color = if active || ui.hover(b) {
            ACCENT
        } else if warn {
            RED
        } else {
            MUTED
        };
        ui.center(b, &t.label, font, color, active);
        ui.hit(
            b.inset(-f32::min(4., gap / 2.), -2.),
            A::Resp(Action::Tab(t.page)),
        );
        if active {
            let line = ui.slide("response-tab", r(b.x, y + 31., t.width, 2.5));
            ui.fill(line, ACCENT, 1.25);
        }
        x += t.width + gap;
    }
    if reveal {
        ui.tool(
            r(x - 4., y + 1., 28., 28.),
            if v.revealed { "eye_off" } else { "eye" },
            A::Resp(Action::Reveal),
            if v.revealed {
                "隐藏私密字段"
            } else {
                "显示私密字段"
            },
        );
    }
    ui.line(area.x, y + 34., area.w);
    y + 35.
}
