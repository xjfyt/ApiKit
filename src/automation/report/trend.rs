//! Local scenario history. Neither the current scene name nor its present
//! request definitions can identify or reconstruct a past execution.
use super::*;

const LIMIT: usize = 12;
const HEIGHT: f32 = 86.;

pub(in crate::automation) fn select_related(
    auto: &mut Automation,
    project: &Project,
    id: &str,
) -> Result<(), String> {
    // A scheduled suite can prepend reports between pointer down and release.
    let stale = "这次运行报告已不可用";
    let current = project.reports.get(auto.report).ok_or(stale)?;
    if auto.page != 2 || id.is_empty() || current.scene_id.trim().is_empty() {
        return Err(stale.into());
    }
    let mut matches = project
        .reports
        .iter()
        .enumerate()
        .filter(|(_, r)| r.scene_id == current.scene_id && r.id == id);
    let (index, _) = matches.next().ok_or(stale)?;
    if matches.next().is_some() {
        return Err(stale.into());
    }
    if index != auto.report {
        let filtered = auto.trend_failures;
        auto.open_report(index);
        auto.trend_failures = filtered;
    }
    Ok(())
}

struct Run<'a> {
    report: &'a Report,
    outcome: Outcome,
}

struct History<'a> {
    runs: Vec<Run<'a>>,
    passed: usize,
    failed: usize,
}

impl<'a> History<'a> {
    fn from(reports: &'a [Report], scene_id: &str) -> Option<Self> {
        if scene_id.trim().is_empty() {
            return None;
        }
        let mut same: Vec<_> = reports
            .iter()
            .filter(|r| !r.id.is_empty() && r.scene_id == scene_id)
            .collect();
        if same.len() < 2 {
            return None;
        }
        // Storage prepends newer reports. Stable sort preserves that ordering
        // when two runs share the same whole-second timestamp.
        same.sort_by_key(|r| std::cmp::Reverse(r.created));
        let runs: Vec<_> = same
            .into_iter()
            .take(LIMIT)
            .rev()
            .map(|report| Run {
                report,
                outcome: Outcome::of(report),
            })
            .collect();
        let count = |state| runs.iter().filter(|r| r.outcome == state).count();
        Some(Self {
            passed: count(Outcome::Passed),
            failed: count(Outcome::Failed),
            runs,
        })
    }

    fn rate(&self) -> String {
        let n = self.passed + self.failed;
        if n == 0 {
            return "—".into();
        }
        let tenths = (self.passed * 1000 + n / 2) / n;
        if tenths.is_multiple_of(10) {
            format!("{}%", tenths / 10)
        } else {
            format!("{:.1}%", tenths as f64 / 10.)
        }
    }

    fn visible(&self, failures: bool) -> Vec<&Run<'a>> {
        self.runs
            .iter()
            .filter(|r| !failures || r.outcome == Outcome::Failed)
            .collect()
    }
}

// Average the measured, completed runs only. Request totals omit waits and
// cannot stand in for a missing duration in reports from older versions.
fn mean(runs: &[&Run]) -> Option<(u64, usize)> {
    let mut count = 0;
    let mut sum = 0u128;
    for run in runs {
        if matches!(run.outcome, Outcome::Passed | Outcome::Failed)
            && let Some(us) = run.report.duration_us
        {
            sum += us as u128;
            count += 1;
        }
    }
    (count != 0).then(|| ((sum / count as u128) as u64, count))
}

fn details(report: &Report) -> (String, String) {
    let stamp = local_time(report, "%m/%d %H:%M:%S");
    let duration = report
        .duration_us
        .map(duration_label)
        .unwrap_or_else(|| "无计时".into());
    (stamp, duration)
}

fn score(ui: &mut Ui, rect: Rect, history: &History) {
    let x = rect.x + 15.;
    let y = rect.y;
    let n = history.passed + history.failed;
    let caption = format!("近 {} 次 · 通过率", history.runs.len());
    ui.text(r(x, y + 8., 120., 20.), &caption, 12., MUTED, false);
    ui.text(r(x, y + 27., 120., 29.), &history.rate(), 21., INK, true);
    let tally = format!("通过 {}  ·  失败 {}", history.passed, history.failed);
    ui.text(r(x, y + 56., 122., 21.), &tally, 11.6, MUTED, false);
    if ui.hover(rect) {
        ui.io.hint = format!(
            "{} 次已完成，{} 次取消或未执行不计入通过率",
            n,
            history.runs.len() - n
        );
    }
    ui.fill(r(rect.right(), y + 12., 1., rect.h - 24.), LINE, 0.);
}

fn filter(ui: &mut Ui, area: Rect, failures: bool) {
    ui.fill(area, LINE.alpha(0.48), 9.);
    for (i, label) in ["全部", "失败"].into_iter().enumerate() {
        let b = r(area.x + 2. + i as f32 * 48., area.y + 2., 48., 22.);
        let active = failures == (i == 1);
        if active {
            ui.fill(b, WHITE, 7.);
        } else {
            if ui.hover(b) {
                ui.fill(b, WHITE.alpha(0.5), 7.)
            }
            ui.hit(b, view(Action::TrendFailures));
        }
        ui.center(b, label, 12., if active { ACCENT } else { MUTED }, active);
        if ui.hover(b) {
            ui.io.hint = "只筛选趋势图，保留当前报告的步骤明细".into();
        }
    }
}

fn chart(ui: &mut Ui, area: Rect, points: &[&Run], selected: &str) -> Option<String> {
    if points.is_empty() {
        ui.center(area, "近期没有失败记录", 12., MUTED, false);
        return None;
    }
    let peak = points
        .iter()
        .filter_map(|r| r.report.duration_us)
        .max()
        .unwrap_or(0)
        .max(1);
    let slot = area.w / points.len() as f32;
    let labels = slot >= 116.;
    let mut caption = None;
    if !labels {
        ui.line(area.x, area.bottom() - 5., area.w);
    }
    for (i, run) in points.iter().enumerate() {
        let cell = r(area.x + slot * i as f32, area.y, slot, area.h);
        let active = run.report.id == selected;
        let hover = ui.hover(cell);
        let (label, color) = run.outcome.label();
        let center = cell.x + if labels { 18. } else { slot * 0.5 };
        if hover || active {
            ui.fill(
                cell.inset(1., 0.),
                ACCENT.alpha(if active { 0.105 } else { 0.055 }),
                7.,
            );
        }
        let bottom = area.bottom() - 5.;
        let width = if labels { 16. } else { (slot * 0.56).min(32.) };
        if let Some(us) = run.report.duration_us {
            let height = ((cell.h - 9.) * us as f32 / peak as f32).max(2.);
            let b = r(center - width / 2., bottom - height, width, height);
            ui.fill(b, color.alpha(if active || hover { 1. } else { 0.7 }), 4.);
        } else {
            ui.center(r(center - 9., cell.y, 18., cell.h), "—", 13., color, true);
        }
        if labels {
            let x = cell.x + 34.;
            let (stamp, duration) = details(run.report);
            let when = if slot > 150. {
                stamp.as_str()
            } else {
                stamp.split(' ').next_back().unwrap_or_default()
            };
            ui.text(
                r(x, cell.y + 2., slot - 39., 21.),
                &duration,
                12.5,
                INK,
                true,
            );
            ui.text(
                r(x, cell.y + 21., slot - 39., 20.),
                when,
                11.5,
                MUTED,
                false,
            );
        }
        if active {
            ui.fill(
                r(center - width / 2., bottom + 2., width, 2.5),
                ACCENT,
                1.25,
            );
        }
        if hover {
            let (stamp, duration) = details(run.report);
            let details = format!("{stamp} · {label} · {duration}");
            ui.io.hint = format!("{details} · 点击查看报告");
            caption = Some(details);
        }
        ui.hit(cell, view(Action::TrendReport(run.report.id.clone())));
    }
    caption
}

pub(super) fn draw(
    ui: &mut Ui,
    area: Rect,
    auto: &Automation,
    report: &Report,
    project: &Project,
) -> f32 {
    if area.w < 436. || area.h < 385. || report.id.is_empty() {
        return 0.;
    }
    let Some(history) = History::from(&project.reports, &report.scene_id) else {
        return 0.;
    };
    let b = r(area.x, area.y + 78., area.w - 5., HEIGHT);
    ui.gradient(b, 12., BACK.alpha(0.68), PALE.alpha(0.4), 135.);
    ui.border(b, LINE, 12.);
    score(ui, r(b.x, b.y, 142., b.h), &history);

    let x = b.x + 157.;
    let right = b.right() - 12.;
    filter(
        ui,
        r(right - 100., b.y + 6., 100., 26.),
        auto.trend_failures,
    );
    let points = history.visible(auto.trend_failures);
    let graph = r(x, b.y + 34., right - x, 45.);
    let hot = chart(ui, graph, &points, &report.id);
    let title = r(x, b.y + 7., right - x - 108., 24.);
    let summary = match mean(&points) {
        Some((us, count)) => {
            let duration = duration_label(us);
            if title.w > 335. {
                format!("平均总耗时 {duration}  ·  {count} 次计时     从早到晚，点击查看")
            } else {
                format!("平均总耗时 {duration}")
            }
        }
        None => "总耗时趋势".into(),
    };
    let caption = hot
        .filter(|s| ui.width(s, 12.) + 1. <= title.w)
        .unwrap_or(summary);
    ui.text(title, &caption, 12., MUTED, false);
    if ui.hover(title) {
        ui.io.hint = "平均值仅含有总耗时的已完成记录。横线表示缺少计时。".into();
    }
    HEIGHT + 10.
}

#[cfg(test)]
mod tests;
