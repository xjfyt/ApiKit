//! Drill-down view for a completed run. A report is immutable: opening an
//! interface follows its current ID but never replays the previous request.
use super::*;
use apikit_core::{Report, StepResult};
use serde_json::json;
use std::io::Write;

mod trend;
pub(super) use trend::select_related;

const ROW: f32 = 42.;
const CHECK: f32 = 32.;

fn failed(step: &StepResult) -> bool {
    matches!(step.state.as_str(), "fail" | "error")
}

fn status(state: &str) -> (&'static str, Color) {
    match state {
        "pass" => ("通过", GREEN),
        "fail" => ("失败", RED),
        "error" => ("错误", RED),
        "skip" => ("跳过", MUTED),
        "cancelled" => ("已取消", MUTED),
        _ => ("未知", MUTED),
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Outcome {
    Passed,
    Failed,
    Cancelled,
    Skipped,
}

impl Outcome {
    fn of(report: &Report) -> Self {
        if report.steps.iter().any(|s| s.state == "cancelled") {
            Self::Cancelled
        } else if report.steps.iter().all(|s| s.state == "skip") {
            Self::Skipped
        } else if report.passed {
            Self::Passed
        } else {
            Self::Failed
        }
    }

    fn label(self) -> (&'static str, Color) {
        match self {
            Self::Passed => ("已通过", GREEN),
            Self::Failed => ("未通过", RED),
            Self::Cancelled => ("已取消", MUTED),
            Self::Skipped => ("未执行", SOFT),
        }
    }
}

#[derive(Default)]
struct Tally {
    passed: usize,
    failed: usize,
    skipped: usize,
    cancelled: usize,
    requests_us: Option<u64>,
    legacy_sub_ms: bool,
}

impl Tally {
    fn of(report: &Report) -> Self {
        let mut totals = Self::default();
        for step in &report.steps {
            if let Some(us) = step
                .elapsed_us
                .or_else(|| (step.elapsed_ms > 0).then(|| step.elapsed_ms.saturating_mul(1000)))
            {
                totals.requests_us =
                    Some(totals.requests_us.unwrap_or_default().saturating_add(us));
            } else if step.status != 0 {
                totals.legacy_sub_ms = true;
            }
            match step.state.as_str() {
                "pass" => totals.passed += 1,
                "skip" => totals.skipped += 1,
                "cancelled" => totals.cancelled += 1,
                _ if failed(step) => totals.failed += 1,
                _ => {}
            }
        }
        totals
    }
}

fn local_time(report: &Report, format: &str) -> String {
    i64::try_from(report.created)
        .ok()
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map(|d| d.with_timezone(&chrono::Local).format(format).to_string())
        .unwrap_or_else(|| "时间未知".into())
}

// Use the immutable sequence, never the current scenario's repeat settings.
// Consecutive references to one request may be separate steps or data rows.
fn iteration(report: &Report, index: usize) -> Option<usize> {
    let step = report.steps.get(index)?;
    let repeated = step.iteration > 0
        || report.steps.get(index + 1).is_some_and(|next| {
            next.row == step.row
                && next.step == step.step
                && next.cycle == step.cycle
                && next.iteration > 0
        });
    repeated.then(|| step.iteration.saturating_add(1))
}

// Keep diagnostic values in the app. Export only stable identifiers, ordinal
// positions, status and timings. Free-form errors and assertion values can
// contain headers, fragments of the body or interpolated variables.
fn summary(report: &Report) -> serde_json::Value {
    let entries: Vec<_> = report
        .steps
        .iter()
        .map(|step| {
            json!({
                "row":step.row,
                "step":step.step,
                "iteration":step.iteration,
                "cycle":step.cycle,
                "state":step.state,
                "status":step.status,
                "elapsed_ms":step.elapsed_ms,"elapsed_us":step.elapsed_us,
                "checks":step.checks.iter().map(|check|check.passed).collect::<Vec<_>>()
            })
        })
        .collect();
    json!({"format":"apikit-report-v1","id":report.id,"created":report.created,"duration_us":report.duration_us,"passed":report.passed,"steps":entries})
}

pub(super) fn export(report: &Report) -> Result<(), String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("导出脱敏测试摘要")
        .set_file_name(format!("ApiKit-report-{}.json", report.created))
        .add_filter("JSON", &["json"])
        .save_file()
    else {
        return Ok(());
    };
    let bytes = serde_json::to_vec_pretty(&summary(report)).map_err(|_| "报告编码失败")?;
    let mut file = std::fs::File::create_new(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => "文件已存在，请使用新文件名",
        _ => "无法创建报告文件",
    })?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|_| "报告未完整写入，请检查磁盘空间".to_string())
}

fn badge(ui: &mut Ui<'_, '_>, b: Rect, label: &str, c: Color) {
    ui.fill(b, c.alpha(0.085), 8.);
    ui.center(b, label, 12., c, true);
}

fn heading(ui: &mut Ui<'_, '_>, area: Rect, auto: &Automation, report: &Report, totals: &Tally) {
    let x = area.x;
    let y = area.y;
    let w = area.w;
    let (state, color) = Outcome::of(report).label();
    let date = local_time(report, "%Y-%m-%d  %H:%M:%S");
    badge(ui, r(x, y + 17., 59., 25.), state, color);
    ui.text(
        r(x + 71., y + 12., w - 185., 34.),
        &report.name,
        16.,
        INK,
        true,
    );
    let mut left = x;
    for (label, count, color) in [
        ("通过", totals.passed, GREEN),
        ("失败", totals.failed, RED),
        ("跳过", totals.skipped, SOFT),
        ("取消", totals.cancelled, MUTED),
    ] {
        if count == 0 && label == "取消" {
            continue;
        }
        let label = format!("{label} {count}");
        let width = ui.width(&label, 12.5) + 2.;
        ui.fill(
            r(left, y + 56., 6., 6.),
            if count == 0 { LINE } else { color },
            3.,
        );
        ui.text(
            r(left + 11., y + 48., width, 22.),
            &label,
            12.5,
            MUTED,
            false,
        );
        left += width + 28.;
    }
    let request_time = match totals.requests_us {
        Some(us) => format!("请求合计 {}", duration_label(us)),
        None if totals.legacy_sub_ms => "各请求 <1 ms".into(),
        None => "请求合计 —".into(),
    };
    let elapsed = match report.duration_us {
        Some(us) => format!("总耗时 {}  ·  {request_time}", duration_label(us)),
        None => request_time,
    };
    let available = (area.right() - left - 4.).max(0.);
    ui.text(
        r(left, y + 48., available, 22.),
        &elapsed,
        12.5,
        MUTED,
        false,
    );
    let date_width = ui.width(&date, 12.5) + 2.;
    if available > ui.width(&elapsed, 12.5) + date_width + 12. {
        ui.text(
            r(area.right() - date_width - 4., y + 48., date_width, 22.),
            &date,
            12.5,
            MUTED,
            false,
        );
    } else if ui.hover(r(x, y + 48., w, 22.)) {
        ui.io.hint = format!("{date}  ·  {elapsed}");
    }
    let filter = r(area.right() - 105., y + 15., 105., 29.);
    let c = if auto.only_failed || ui.hover(filter) {
        ACCENT
    } else {
        MUTED
    };
    if auto.only_failed || ui.hover(filter) {
        ui.fill(filter, PALE, 10.);
    }
    ui.icon(r(filter.x + 11., filter.y + 7., 15., 15.), "filter", c);
    ui.text(
        r(filter.x + 31., filter.y, 70., filter.h),
        "只看失败",
        13.,
        c,
        auto.only_failed,
    );
    ui.hit(filter, view(Action::OnlyFailed));
}

fn columns(ui: &mut Ui, area: Rect, y: f32) {
    let x = area.x;
    let w = area.w;
    let head = r(x, y, w - 5., 32.);
    ui.fill(head, BACK, 8.);
    for (frac, title) in [
        (0.016, "数据行"),
        (0.16, "步骤"),
        (0.49, "结果"),
        (0.63, "状态码"),
        (0.75, "断言"),
        (0.87, "耗时"),
    ] {
        ui.text(
            r(x + w * frac, head.y, w * 0.13, head.h),
            title,
            12.5,
            MUTED,
            true,
        );
    }
}

fn row(ui: &mut Ui<'_, '_>, area: Rect, report: &Report, index: usize, active: bool) {
    let step = &report.steps[index];
    let x = area.x;
    let y = area.y;
    let w = area.w;
    let b = r(x, y, w - 5., ROW);
    let (label, c) = status(&step.state);
    let highlight = if failed(step) { RED } else { ACCENT };
    if active || ui.hover(b) {
        ui.fill(b, highlight.alpha(if active { 0.07 } else { 0.035 }), 6.)
    }
    let cell = |frac, width| r(x + w * frac, y, w * width, ROW);
    ui.text(
        cell(0.016, 0.11),
        &step.row.saturating_add(1).to_string(),
        13.,
        MUTED,
        false,
    );
    ui.icon(
        r(x + w * 0.16, y + 14., 14., 14.),
        if active { "down" } else { "right" },
        if active { ACCENT } else { SOFT },
    );
    let mut at = x + w * 0.16 + 19.;
    let order = format!("{:02}", step.step.saturating_add(1));
    let order_width = ui.width(&order, 12.5).min(40.) + 4.;
    ui.text(r(at, y, order_width, ROW), &order, 12.5, MUTED, true);
    at += order_width + 6.;
    let repeat = iteration(report, index);
    if step.cycle > 0 || repeat.is_some() {
        let label = match (step.cycle, repeat) {
            (0, Some(pass)) => format!("第 {pass} 次"),
            (cycle, Some(pass)) => format!("{cycle} 轮 · {pass} 次"),
            (cycle, None) => format!("第 {cycle} 轮"),
        };
        let width = ui.width(&label, 11.5) + 13.;
        let chip = r(at, y + 11., width, 20.);
        ui.fill(chip, BLUE.alpha(0.09), 7.);
        ui.center(chip, &label, 11.5, BLUE, false);
        at += width + 8.;
    }
    let name = if step.name.is_empty() {
        "场景检查"
    } else {
        &step.name
    };
    let title = r(at, y, (x + w * 0.475 - at).max(0.), ROW);
    let short = folio_cpui::truncate_end(
        &name[..name.floor_char_boundary(name.len().min(1024))],
        (title.w - 4.).max(0.),
        |s| ui.width(s, 13.),
    );
    ui.text(title, &short, 13., INK, true);
    if ui.hover(title) && short.len() != name.len() {
        ui.io.hint = name.to_owned();
    }
    badge(
        ui,
        r(x + w * 0.49 - 3., y + 10., (w * 0.129).min(58.), 22.),
        label,
        c,
    );
    if step.state == "skip" {
        let msg = if step.error.is_empty() {
            "未执行此步骤"
        } else {
            &step.error
        };
        ui.text(cell(0.63, 0.35), msg, 12.5, MUTED, false);
    } else {
        let code = if step.status == 0 {
            "—".into()
        } else {
            step.status.to_string()
        };
        ui.text(cell(0.63, 0.11), &code, 13., INK, false);
        let n = step.checks.len();
        let pass = step.checks.iter().filter(|v| v.passed).count();
        let stats = if n == 0 {
            "—".into()
        } else {
            format!("{pass} / {n}")
        };
        ui.text(
            cell(0.75, 0.11),
            &stats,
            13.,
            if pass < n { RED } else { MUTED },
            false,
        );
        ui.text(
            cell(0.87, 0.114),
            &match step.elapsed_us {
                Some(us) => duration_label(us),
                None if step.elapsed_ms > 0 => format!("{} ms", step.elapsed_ms),
                None if step.status != 0 => "<1 ms".into(),
                None => "—".into(),
            },
            12.5,
            MUTED,
            false,
        );
    }
    ui.line(x, y + ROW - 1., w - 5.);
    ui.hit(b, view(Action::Inspect(index)));
}

fn detail_height(step: &StepResult) -> f32 {
    if step.checks.is_empty() {
        86.
    } else {
        84. + CHECK * step.checks.len() as f32
    }
}

fn detail(ui: &mut Ui<'_, '_>, b: Rect, step: &StepResult, project: &Project) {
    let x = b.x + 13.;
    let w = b.w - 26.;
    let y = b.y;
    let title = match step.state.as_str() {
        "skip" => "跳过原因",
        "cancelled" => "取消详情",
        "error" => "错误详情",
        _ => "断言详情",
    };
    ui.text(r(x, y + 8., w - 125., 32.), title, 13.5, INK, true);
    if let Some(i) = project
        .requests
        .iter()
        .position(|req| req.id == step.request_id)
    {
        ui.button(
            r(b.right() - 112., y + 6., 103., 30.),
            "打开接口",
            "right",
            false,
            A::Open(i),
        );
    }
    if step.checks.is_empty() {
        let msg = if !step.error.is_empty() {
            &step.error
        } else if step.state == "cancelled" {
            "此次运行已取消"
        } else if step.state == "skip" {
            "未记录跳过原因"
        } else {
            "未执行断言"
        };
        ui.text(
            r(x, y + 44., w, 26.),
            msg,
            13.,
            if failed(step) { RED } else { MUTED },
            false,
        );
    } else {
        for (frac, title) in [(0., "断言"), (0.47, "期望值"), (0.73, "实际值")] {
            ui.text(
                r(x + w * frac, y + 43., w * 0.25, 24.),
                title,
                12.,
                SOFT,
                true,
            );
        }
        let clip = ui.clip;
        let start = ((clip.y - y - 68.) / CHECK).max(0.) as usize;
        let end = (start + (clip.h / CHECK).ceil() as usize + 2).min(step.checks.len());
        for i in start..end {
            let check = &step.checks[i];
            let top = y + 68. + CHECK * i as f32;
            let (icon, color) = if check.passed {
                ("check_circle", GREEN)
            } else {
                ("alert", RED)
            };
            ui.icon(r(x, top + 8., 16., 16.), icon, color);
            ui.text(
                r(x + 23., top, w * 0.465 - 25., CHECK),
                &check.label,
                12.6,
                INK,
                false,
            );
            ui.mono(
                r(x + w * 0.47, top, w * 0.25, CHECK),
                if check.expected.is_empty() {
                    "—"
                } else {
                    &check.expected
                },
                12.,
                MUTED,
                false,
            );
            let actual = r(x + w * 0.73, top, w * 0.262, CHECK);
            if ui.hover(actual) && !check.actual.is_empty() {
                ui.io.hint = check.actual.clone();
            }
            ui.mono(actual, &check.actual, 12., color, true);
        }
    }
    ui.line(x, y + b.h - 1., w);
}

pub(super) fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    auto: &mut Automation,
    report: &Report,
    project: &Project,
) {
    if auto.report_id != report.id {
        auto.report_id = report.id.clone();
        auto.selected = report
            .steps
            .iter()
            .position(failed)
            .or_else(|| (!report.steps.is_empty()).then_some(0));
        auto.only_failed = false;
        // Reveal a late failure on open, with one row of context above it.
        auto.offset = auto.selected.unwrap_or(0).saturating_sub(1) as f32 * ROW;
    }
    let totals = Tally::of(report);
    heading(ui, area, auto, report, &totals);
    let extra = trend::draw(ui, area, auto, report, project);
    columns(ui, area, area.y + 81. + extra);
    let body = r(
        area.x,
        area.y + 114. + extra,
        area.w,
        (area.h - 118. - extra).max(0.),
    );
    let count = if auto.only_failed {
        totals.failed
    } else {
        report.steps.len()
    };
    if count == 0 {
        empty(
            ui,
            body,
            "check_circle",
            if auto.only_failed {
                "没有失败步骤"
            } else {
                "没有步骤记录"
            },
            "",
            None,
        );
        return;
    }
    let extra = auto
        .selected
        .and_then(|i| report.steps.get(i))
        .map_or(0., detail_height);
    let total = count as f32 * ROW + extra + 10.;
    auto.offset = auto.offset.clamp(0., (total - body.h).max(0.));
    let prev = ui.clip;
    ui.clip = prev.intersect(body);
    let mut y = body.y - auto.offset;
    for (i, step) in report.steps.iter().enumerate() {
        if y >= body.bottom() {
            break;
        }
        if auto.only_failed && !failed(step) {
            continue;
        }
        let selected = auto.selected == Some(i);
        if y + ROW > body.y {
            row(ui, r(body.x, y, body.w, ROW), report, i, selected);
        }
        y += ROW;
        if selected {
            if y + extra > body.y && y < body.bottom() {
                detail(ui, r(body.x, y, body.w - 5., extra), step, project);
            }
            y += extra;
        }
    }
    ui.clip = prev;
    ui.scrollbar(r(body.x, body.y, body.w + 6., body.h), total, auto.offset);
}

#[test]
fn aggregate_before_rounding_and_preserve_legacy_reports() {
    let mut report: Report =
        serde_json::from_str(r#"{"steps":[{"status":200,"elapsed_ms":0}]}"#).unwrap();
    assert_eq!(report.duration_us, None);
    assert!(Tally::of(&report).legacy_sub_ms);
    report.duration_us = Some(202_000);
    report.steps[0].elapsed_us = Some(725);
    report.steps.push(report.steps[0].clone());
    assert_eq!(duration_label(725), "725 µs");
    assert_eq!(
        duration_label(Tally::of(&report).requests_us.unwrap()),
        "1.45 ms"
    );
    assert_eq!(summary(&report)["duration_us"], 202_000);
    assert_eq!(summary(&report)["steps"][0]["elapsed_us"], 725);
}

#[test]
fn exported_summary_drops_arbitrary_values() {
    let secret = "SENSITIVE-MARKER";
    let report = Report {
        name: secret.into(),
        steps: vec![StepResult {
            name: secret.into(),
            error: secret.into(),
            checks: vec![apikit_core::Check {
                label: secret.into(),
                actual: secret.into(),
                expected: secret.into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let value = summary(&report);
    assert!(!value.to_string().contains(secret));
    assert_eq!(value["steps"][0]["checks"][0], false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(step: usize, iteration: usize, state: &str) -> StepResult {
        StepResult {
            step,
            iteration,
            state: state.into(),
            name: "查询商品列表".into(),
            ..Default::default()
        }
    }

    #[test]
    fn repeats_are_grouped_by_saved_row_and_step_even_after_reordering_the_scenario() {
        let report = Report {
            steps: vec![
                result(0, 0, "pass"),
                result(1, 0, "pass"),
                result(1, 1, "pass"),
                result(1, 2, "fail"),
                result(2, 0, "skip"),
                StepResult {
                    row: 1,
                    ..result(2, 1, "pass")
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            (0..report.steps.len())
                .map(|i| iteration(&report, i))
                .collect::<Vec<_>>(),
            vec![None, Some(1), Some(2), Some(3), None, Some(2)]
        );
        assert_eq!(summary(&report)["steps"][3]["iteration"], 2);
        let totals = Tally::of(&report);
        assert_eq!((totals.passed, totals.failed, totals.skipped), (4, 1, 1));
    }

    #[test]
    fn a_new_loop_cycle_does_not_appear_as_another_repeat() {
        let report = Report {
            steps: vec![
                StepResult {
                    cycle: 1,
                    ..result(1, 0, "skip")
                },
                StepResult {
                    cycle: 2,
                    ..result(1, 1, "pass")
                },
            ],
            ..Default::default()
        };
        assert_eq!(iteration(&report, 0), None);
        assert_eq!(summary(&report)["steps"][1]["cycle"], 2);
    }

    #[test]
    fn skipped_and_cancelled_steps_are_distinct_from_failed_requests() {
        let mut report = Report {
            steps: vec![result(0, 0, "skip")],
            ..Default::default()
        };
        assert_eq!(Outcome::of(&report).label().0, "未执行");
        report.steps.push(result(1, 0, "cancelled"));
        let totals = Tally::of(&report);
        assert_eq!(Outcome::of(&report).label().0, "已取消");
        assert_eq!((totals.failed, totals.cancelled, totals.skipped), (0, 1, 1));
    }

    #[test]
    fn compact_report_keeps_skip_details_and_repeats_interactive() {
        use crate::tests::{fixture, snap};
        use folio_render::Renderer;
        let (_rt, mut app) = fixture();
        let mut renderer = Renderer::offscreen(980., 660., 1., WHITE, None, None).unwrap();
        let p = &mut app.work.projects[0];
        let mut steps = vec![
            result(0, 0, "pass"),
            result(0, 1, "pass"),
            result(1, 0, "skip"),
            result(2, 0, "pass"),
        ];
        for (i, step) in steps.iter_mut().enumerate() {
            step.request_id = p.scenarios[0].steps[step.step].clone();
            step.name = p
                .requests
                .iter()
                .find(|r| r.id == step.request_id)
                .unwrap()
                .name
                .clone();
            if step.state == "skip" {
                step.error = "执行条件未满足".into();
            } else {
                step.status = 200;
                step.elapsed_ms = 6 + i as u64;
            }
        }
        p.reports.push(Report {
            id: "iteration".into(),
            scene_id: p.scenarios[0].id.clone(),
            name: p.scenarios[0].name.clone(),
            created: apikit_core::now(),
            passed: true,
            steps,
            ..Default::default()
        });
        app.act(A::Nav(1));
        app.act(A::Report(0));
        snap(&mut renderer, &mut app, "automation-report-flow");
        assert!(app.io.hits.rect_of(&view(Action::Inspect(2))).is_some());
        app.act(view(Action::Inspect(2)));
        snap(&mut renderer, &mut app, "automation-report-skip");
        assert_eq!(app.work.auto.selected, Some(2));
        assert!(app.io.hits.rect_of(&view(Action::Inspect(3))).is_some());
        app.act(view(Action::OnlyFailed));
        snap(&mut renderer, &mut app, "automation-report-filter");
        assert!(app.io.hits.rect_of(&view(Action::Inspect(2))).is_none());
        assert!(app.io.hits.rect_of(&view(Action::OnlyFailed)).is_some());
    }
}
