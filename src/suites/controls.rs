use super::*;
use apikit_core::{Report, runner};

pub(super) const FOG: Color = Color::hex(0xf6f7fc);

pub(super) fn input(ui: &mut Ui, b: Rect, f: Field, text: &str, hint: &str) {
    ui.fill(b, FOG, 10.);
    ui.border(b, LINE, 10.);
    ui.input(b, F::Suites(f), text, hint, false, false);
}

pub(super) fn blank(ui: &mut Ui, b: Rect, title: &str, hint: &str, call: Option<(&str, A)>) {
    let mid = b.x + b.w * 0.5;
    let y = b.y + (b.h * 0.46 - 79.).max(6.);
    let badge = r(mid - 27., y, 54., 54.);
    ui.gradient(badge, 17., PALE, ACCENT.alpha(0.14), 124.);
    ui.icon(badge.inset(12., 12.), "layers", ACCENT);
    ui.center(r(b.x, y + 65., b.w, 26.), title, 17., INK, true);
    ui.center(r(b.x, y + 95., b.w, 20.), hint, 13., MUTED, false);
    if let Some((label, action)) = call {
        ui.button(
            r(mid - 62., y + 137., 124., 36.),
            label,
            "plus",
            true,
            action,
        );
    }
}

pub(super) fn header(ui: &mut Ui, bar: Rect, w: &Work, suite: &Suite) {
    let x = bar.x;
    let y = bar.y;
    let right = bar.right();
    let selected = w.suites.selected;
    let running = w.running.is_some();
    let title = r(x, y, 122., 34.);
    ui.fill(title, PALE, 11.);
    ui.icon(r(x + 10., y + 8., 18., 18.), "layers", ACCENT);
    ui.text(r(x + 35., y, 62., 34.), "测试套件", 14., ACCENT, true);
    ui.icon(r(x + 96., y + 9., 16., 16.), "down", ACCENT);
    let choices = w
        .p()
        .suites
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let marker = if i == selected { "✓  " } else { "" };
            let name = if s.name.trim().is_empty() {
                "未命名套件"
            } else {
                s.name.trim()
            };
            (
                format!("{marker}{name}   ·   {} 个场景", s.scene_ids.len()),
                act(Action::Select(i)),
            )
        })
        .collect();
    ui.hit(title, A::Select(choices));
    if ui.hover(title) {
        ui.io.hint = "切换测试套件".into();
    }
    let name = r(x + 134., y, (bar.w - 415.).min(420.), 34.);
    if running || w.suites.panel != Panel::Editor {
        ui.text(
            r(name.x, name.y, bar.w - 277., name.h),
            &suite.name,
            15.,
            INK,
            true,
        );
    } else {
        input(
            ui,
            name,
            Field::Name(suite.id.clone()),
            &suite.name,
            "填写套件名称",
        );
        ui.tool(
            r(name.right() + 6., y + 1., 32., 32.),
            "plus",
            act(Action::New),
            "新建测试套件",
        );
        ui.tool(
            r(name.right() + 40., y + 1., 32., 32.),
            "trash",
            act(Action::AskDelete),
            "删除套件",
        );
    }
    if running {
        ui.button(
            r(right - 108., y, 108., 34.),
            "停止运行",
            "stop",
            true,
            A::Run,
        );
    } else if w.suites.panel == Panel::Editor {
        ui.button(r(right - 195., y, 80., 34.), "保存", "save", false, A::Save);
        ui.button(
            r(right - 106., y, 106., 34.),
            if w.suites.parallelism(suite) > 1 {
                "并发运行"
            } else {
                "运行套件"
            },
            "play",
            true,
            A::RunSuite(selected),
        );
    }
    ui.line(x, y + 48., bar.w);
}

pub(super) fn settings(ui: &mut Ui, b: Rect, w: &Work, suite: &Suite) {
    let policy = r(b.right() - 183., b.y + 6., 183., 30.);
    let selected = suite.stop_on_fail;
    ui.text(
        r(policy.x, policy.y, 142., policy.h),
        if w.suites.parallelism(suite) > 1
            || w.suites
                .active
                .as_ref()
                .is_some_and(|(id, n)| *id == suite.id && *n > 1)
        {
            "失败后不启动新场景"
        } else {
            "场景失败后停止套件"
        },
        13.,
        if selected { INK } else { MUTED },
        false,
    );
    let toggle = r(policy.right() - 37., policy.y + 4., 37., 22.);
    ui.fill(
        toggle,
        if selected { ACCENT } else { SOFT.alpha(0.44) },
        11.,
    );
    let knob = ui.slide(
        "suite-fail-policy",
        r(if selected { 17. } else { 2. }, 2., 18., 18.),
    );
    ui.fill(
        r(toggle.x + knob.x, toggle.y + knob.y, knob.w, knob.h),
        Color::hex(0xfefeff),
        9.,
    );
    if w.running.is_none() {
        ui.hit(policy, act(Action::TogglePolicy));
        if ui.hover(policy) {
            ui.io.hint = "开启后，场景失败将阻止后续场景启动。已启动的场景会运行至结束".into();
        }
    }
    let (text, color, label, a) = if let Some(s) = &w.schedule {
        let current = w.p().suites.iter().position(|item| item.id == s.suite_id);
        let timing = if s.suite_id == suite.id {
            format!(
                "每 {} 分钟串行运行  ·  剩余 {} 秒",
                s.minutes,
                s.remaining()
            )
        } else {
            let name = current.map_or("其他套件", |i| w.p().suites[i].name.as_str());
            format!("每 {} 分钟串行运行  ·  {name}", s.minutes)
        };
        (
            timing,
            GREEN,
            "关闭定时",
            A::ScheduleSuite(current.unwrap_or(w.suites.selected), 0),
        )
    } else {
        (
            "仅在本机打开当前项目时串行执行".into(),
            MUTED,
            "定时运行",
            act(Action::Schedule),
        )
    };
    if w.running.is_some() && w.schedule.is_none() {
        ui.text(r(b.x, b.y, 106., b.h), "执行中…", 13., ACCENT, true);
        return;
    }
    ui.button(r(b.x, b.y + 5., 105., 32.), label, "clock", false, a);
    let hint = r(b.x + 120., b.y, policy.x - b.x - 132., b.h);
    ui.text(hint, &text, 12.5, color, false);
    if ui.hover(hint) {
        ui.io.hint = text;
    }
}

pub(super) fn schedule(ui: &mut Ui, b: Rect, w: &Work) {
    let panel = r(b.x, b.y + 20., b.w, 193.);
    ui.gradient(panel, 15., FOG, PALE.alpha(0.46), 145.);
    ui.border(panel, LINE, 15.);
    let left = panel.x + 20.;
    let y = panel.y + 14.;
    ui.icon(r(left, y + 6., 20., 20.), "clock", ACCENT);
    ui.text(
        r(left + 29., y, b.w - 164., 32.),
        "定时运行当前套件  ·  串行",
        16.,
        INK,
        true,
    );
    ui.text(r(left, y + 43., 70., 34.), "每隔", 13., MUTED, false);
    input(
        ui,
        r(left + 42., y + 43., 92., 34.),
        Field::Interval,
        &w.suites.interval,
        "1 ~ 1440",
    );
    ui.text(
        r(left + 145., y + 43., 120., 34.),
        "分钟执行一次",
        13.,
        INK,
        false,
    );
    let interval = w.suites.interval();
    if interval.is_none() {
        ui.text(
            r(left + 246., y + 43., b.w - 282., 34.),
            "请输入 1 到 1440 的整数",
            13.,
            RED,
            false,
        );
    }
    ui.text(
        r(left, y + 84., b.w - 40., 25.),
        "仅本机串行执行。切换项目、退出应用或更改测试配置后，需重新确认。",
        13.,
        MUTED,
        false,
    );
    ui.button(
        r(panel.right() - 227., y + 126., 82., 32.),
        "返回",
        "left",
        false,
        act(Action::Done),
    );
    if let Some(minutes) = interval {
        ui.button(
            r(panel.right() - 134., y + 126., 114., 32.),
            "确认目标",
            "clock",
            true,
            A::ScheduleSuite(w.suites.selected, minutes),
        );
    } else {
        ui.center(
            r(panel.right() - 134., y + 126., 114., 32.),
            "确认目标",
            13.,
            SOFT,
            true,
        );
    }
}

pub(super) fn confirm_delete(ui: &mut Ui, b: Rect, suite: &Suite) {
    let panel = r(b.x, b.y + 17., b.w, 116.);
    ui.fill(panel, RED.alpha(0.05), 15.);
    ui.icon(r(panel.x + 18., panel.y + 18., 20., 20.), "alert", RED);
    ui.text(
        r(panel.x + 48., panel.y + 10., panel.w - 68., 36.),
        &format!("删除测试套件「{}」？", suite.name),
        15.,
        INK,
        true,
    );
    ui.text(
        r(panel.x + 48., panel.y + 55., panel.w - 266., 34.),
        "已保存的场景、数据和运行报告均会保留。",
        13.,
        MUTED,
        false,
    );
    ui.button(
        r(panel.right() - 204., panel.y + 55., 80., 34.),
        "取消",
        "",
        false,
        act(Action::Done),
    );
    ui.button(
        r(panel.right() - 114., panel.y + 55., 94., 34.),
        "删除",
        "trash",
        true,
        act(Action::Delete),
    );
}

/// Reports are newest-first. Filtering by scene alone would attach successes
/// from earlier runs to scenes that were never reached this time.
pub(super) fn last_run<'a>(p: &'a Project, suite: &Suite) -> Vec<(usize, &'a Report)> {
    let Some(first) = p
        .reports
        .iter()
        .find(|r| r.suite_id == suite.id && !r.run_id.is_empty())
    else {
        return Vec::new();
    };
    p.reports
        .iter()
        .enumerate()
        .filter(|(_, r)| r.suite_id == suite.id && r.run_id == first.run_id)
        .collect()
}

pub(super) fn overview(
    ui: &mut Ui,
    b: Rect,
    suite: &Suite,
    p: &Project,
    reports: &[(usize, &Report)],
) {
    ui.gradient(b, 14., FOG, PALE.alpha(0.48), 135.);
    ui.border(b, LINE, 14.);
    let x = b.x + 16.;
    let y = b.y + 10.;
    let split = (b.w * 0.36).clamp(248., 380.);
    let result = suite.scene_ids.iter().try_fold(0usize, |total, id| {
        let s = p.scenarios.iter().find(|s| s.id == *id)?;
        runner::planned_steps(p, s).ok()?.checked_add(total)
    });
    ui.text(r(x, y, split - 28., 20.), "执行计划", 12.5, MUTED, false);
    let amount = result.map_or_else(|| "请检查场景".into(), |n| format!("最多 {n} 次请求"));
    ui.text(
        r(x, y + 24., split - 28., 26.),
        &format!("{} 个场景  ·  {amount}", suite.scene_ids.len()),
        14.,
        INK,
        true,
    );
    ui.fill(r(b.x + split, y + 4., 1., 43.), LINE, 0.);
    let x = b.x + split + 20.;
    let width = b.right() - x - 10.;
    if let Some((_, report)) = reports.first() {
        let time = i64::try_from(report.created)
            .ok()
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map(|dt| {
                dt.with_timezone(&chrono::Local)
                    .format("%m-%d  %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let mut caption = format!("最近运行    {time}");
        if let Some(n) = report.suite_parallelism.filter(|&n| n > 1) {
            caption.push_str(&format!("  ·  并发 {n}"));
        }
        ui.text(r(x, y, width, 20.), &caption, 12.5, MUTED, false);
        let passed = reports.iter().filter(|(_, r)| r.passed).count();
        let duration = reports
            .iter()
            .try_fold(0u64, |sum, (_, r)| Some(sum.saturating_add(r.duration_us?)));
        let timing = match duration {
            Some(us) => format!("场景合计 {}", duration_label(us)),
            None => {
                let ms = reports
                    .iter()
                    .flat_map(|(_, r)| &r.steps)
                    .fold(0u64, |a, t| a.saturating_add(t.elapsed_ms));
                if ms == 0 {
                    "耗时未记录".into()
                } else {
                    format!("请求合计 {ms} ms")
                }
            }
        };
        let color = if passed == reports.len() { GREEN } else { RED };
        let wall = report.suite_duration_us.map(duration_label);
        let status = format!("已通过 {passed} / {}", reports.len());
        let detail = if let Some(ref time) = wall {
            format!("{status}  ·  实际用时 {time}  ·  {timing}")
        } else {
            format!("{status}  ·  {timing}")
        };
        let line = r(x, y + 24., width, 26.);
        let compact = if ui.width(&detail, 14.) + 12. > width {
            wall.map(|time| format!("{status}  ·  实际用时 {time}"))
        } else {
            None
        };
        ui.text(
            line,
            compact.as_deref().unwrap_or(&detail),
            14.,
            color,
            true,
        );
        if ui.hover(line) {
            ui.io.hint = detail;
        }
    } else {
        ui.text(r(x, y, width, 20.), "最近运行", 12.5, MUTED, false);
        ui.text(r(x, y + 24., width, 26.), "暂无套件报告", 14., MUTED, false);
    }
}
