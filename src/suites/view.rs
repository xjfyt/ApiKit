use super::{controls::*, *};
use apikit_core::{Report, Scenario, runner};
const ROW: f32 = 70.;

fn scene_row(ui: &mut Ui, b: Rect, s: &Scenario, project: &Project) {
    let folder = s.folder.trim();
    let title = if folder.is_empty() {
        s.name.clone()
    } else {
        format!("{folder} / {}", s.name)
    };
    ui.text(r(b.x, b.y, b.w, b.h / 2.), &title, 14., INK, true);
    let (detail, color) = match runner::planned_steps(project, s) {
        Ok(0) => ("未配置可执行步骤".into(), RED),
        Ok(count) => (
            format!("{} 步    ·    最多 {count} 次请求", s.steps.len()),
            MUTED,
        ),
        Err(error) => (error, RED),
    };
    ui.text(
        r(b.x, b.y + b.h / 2., b.w, b.h / 2.),
        &detail,
        12.3,
        color,
        false,
    );
}

fn row(ui: &mut Ui, b: Rect, w: &Work, suite: &Suite, i: usize, reports: &[(usize, &Report)]) {
    let id = &suite.scene_ids[i];
    let middle = b.y + b.h * 0.5;
    let start = b.x + 15.;
    if i > 0 {
        ui.fill(
            r(start - 0.8, b.y, 1.6, b.h * 0.5 - 13.),
            ACCENT.alpha(0.18),
            0.,
        );
    }
    if i + 1 < suite.scene_ids.len() {
        ui.fill(
            r(start - 0.8, middle + 13., 1.6, b.h * 0.5 - 13.),
            ACCENT.alpha(0.18),
            0.,
        );
    }
    let icon = r(start - 13., middle - 13., 26., 26.);
    ui.fill(icon, PALE, 13.);
    ui.center(icon, &(i + 1).to_string(), 12., ACCENT, true);
    let card = r(b.x + 40., b.y + 4., b.w - 46., b.h - 8.);
    let active = ui.hover(card);
    ui.gradient(
        card,
        12.,
        WHITE,
        if active {
            PALE.alpha(0.6)
        } else {
            FOG.alpha(0.65)
        },
        155.,
    );
    ui.border(card, if active { ACCENT.alpha(0.4) } else { LINE }, 12.);
    let right = card.right();
    let data = r(card.x + 15., middle - 22., card.w - 218., 44.);
    if let Some((at, s)) = w
        .p()
        .scenarios
        .iter()
        .enumerate()
        .find(|(_, s)| s.id == *id)
    {
        scene_row(ui, data, s, w.p());
        ui.hit(data, A::Scene(at));
        if ui.hover(data) {
            ui.io.hint = "打开原场景编辑步骤与测试数据".into();
        }
    } else {
        ui.text(data, "已移除的场景，请重新选择", 13., RED, true);
    }
    let badge = r(right - 192., middle - 13., 77., 26.);
    if let Some((index, report)) = reports.iter().find(|(_, r)| r.scene_id == *id) {
        let (label, c) = if report.passed {
            ("已通过", GREEN)
        } else {
            ("未通过", RED)
        };
        ui.fill(badge, c.alpha(0.095), 8.);
        ui.text(r(badge.x + 10., badge.y, 40., 26.), label, 12.5, c, true);
        ui.icon(r(badge.right() - 22., middle - 7., 14., 14.), "right", c);
        ui.hit(badge, A::Report(*index));
        if ui.hover(badge) {
            ui.io.hint = "打开最近一次套件运行中的场景报告".into();
        }
    } else {
        ui.center(badge, "暂无报告", 12.3, SOFT, false);
    }
    if w.running.is_none() {
        if i > 0 {
            ui.tool(
                r(right - 101., middle - 14., 28., 28.),
                "up",
                act(Action::Move(i, i - 1)),
                "上移场景",
            );
        }
        if i + 1 < suite.scene_ids.len() {
            ui.tool(
                r(right - 71., middle - 14., 28., 28.),
                "down",
                act(Action::Move(i, i + 1)),
                "下移场景",
            );
        }
        ui.tool(
            r(right - 40., middle - 14., 28., 28.),
            "trash",
            act(Action::Remove(i)),
            "从套件移除，保留原场景",
        );
    }
}

fn list(
    ui: &mut Ui,
    b: Rect,
    count: usize,
    offset: f32,
    mut draw: impl FnMut(&mut Ui, Rect, usize),
) -> f32 {
    let height = count as f32 * ROW;
    let scroll = offset.clamp(0., (height - b.h).max(0.));
    let from = (scroll / ROW) as usize;
    let end = (from + (b.h / ROW).ceil() as usize + 1).min(count);
    let prev = ui.clip;
    ui.clip = prev.intersect(b);
    for i in from..end {
        let bounds = r(b.x, b.y + i as f32 * ROW - scroll, b.w, ROW);
        draw(ui, bounds, i);
    }
    ui.clip = prev;
    ui.scrollbar(r(b.x, b.y, b.w + 6., b.h), height, scroll);
    scroll
}

fn picker(ui: &mut Ui, b: Rect, w: &Work, suite: &Suite) -> f32 {
    let left = b.x;
    let right = b.right();
    let top = b.y + 16.;
    ui.text(r(left, top, 104., 34.), "选择场景", 16., INK, true);
    input(
        ui,
        r(left + 106., top, (b.w - 363.).min(328.), 34.),
        Field::Query,
        &w.suites.query,
        "搜索场景或目录",
    );
    ui.text(
        r(right - 218., top, 112., 34.),
        &format!("已添加 {} / 100", suite.scene_ids.len()),
        12.5,
        MUTED,
        false,
    );
    ui.button(
        r(right - 92., top, 92., 34.),
        "完成",
        "check",
        true,
        act(Action::Done),
    );
    let query = w.suites.query.trim().to_lowercase();
    let p = w.p();
    let matches = p
        .scenarios
        .iter()
        .filter(|s| {
            query.is_empty()
                || s.name.to_lowercase().contains(&query)
                || s.folder.to_lowercase().contains(&query)
        })
        .collect::<Vec<_>>();
    let rows = r(left, b.y + 63., b.w, b.h - 67.);
    if matches.is_empty() {
        ui.center(rows, "没有匹配的场景", 14., MUTED, false);
        return 0.;
    }
    list(ui, rows, matches.len(), w.suites.offset, |ui, row, i| {
        let s = matches[i];
        let y = row.y + ROW * 0.5;
        let added = suite.scene_ids.contains(&s.id);
        let active = ui.hover(row);
        if active {
            ui.fill(row.inset(0., 3.), FOG, 10.);
        }
        ui.icon(
            r(row.x + 9., y - 10., 20., 20.),
            "automation",
            if added { ACCENT } else { MUTED },
        );
        scene_row(ui, r(row.x + 46., y - 22., row.w - 162., 44.), s, p);
        let button = r(row.right() - 94., y - 15., 82., 30.);
        if added {
            ui.icon(r(button.x + 7., button.y + 7., 16., 16.), "check", GREEN);
            ui.text(
                r(button.x + 30., button.y, 51., button.h),
                "已添加",
                13.,
                GREEN,
                true,
            );
        } else if suite.scene_ids.len() < MAX_SCENES {
            ui.button(
                button,
                "添加",
                "plus",
                false,
                act(Action::Append(s.id.clone())),
            );
        }
        ui.line(row.x + 46., row.bottom() - 1., row.w - 55.);
    })
}

fn order_controls(ui: &mut Ui, b: Rect, w: &Work, suite: &Suite) {
    let running = w.running.is_some();
    if let Err(error) = validate_name(w.p(), suite) {
        ui.text(b, &error, 13., RED, true);
        return;
    }
    if running || suite.scene_ids.is_empty() {
        let label = match &w.suites.active {
            Some((id, limit)) if *id == suite.id && *limit > 1 => {
                format!("并发运行中  ·  同时最多 {limit} 个场景")
            }
            Some((id, _)) if *id == suite.id => "正在按顺序串行执行".into(),
            Some(_) => "其他套件正在执行".into(),
            None if running => "测试运行中".into(),
            None => "添加多个场景后可选择并发运行".into(),
        };
        ui.text(b, &label, 12.5, MUTED, false);
        return;
    }

    let current = w.suites.parallelism(suite);
    let width = (b.w - 6.).min(256.) / 4.;
    let track = r(b.x, b.y, width * 4. + 6., b.h);
    ui.fill(track, LINE.alpha(0.65), 11.);
    let active = ui.slide(
        "suite-concurrency",
        r(3. + (current - 1) as f32 * width, 3., width, track.h - 6.),
    );
    ui.glass(
        r(track.x + active.x, track.y + active.y, active.w, active.h),
        9.,
    );
    for (i, label) in ["串行", "并发 2", "并发 3", "并发 4"].iter().enumerate() {
        let n = i + 1;
        let cell = r(
            track.x + 3. + i as f32 * width,
            track.y + 3.,
            width,
            track.h - 6.,
        );
        let available = n <= suite.scene_ids.len();
        let hot = ui.hover(cell);
        let color = if current == n {
            ACCENT
        } else if !available {
            SOFT
        } else if hot {
            ui.fill(cell, WHITE.alpha(0.7), 9.);
            INK
        } else {
            MUTED
        };
        ui.center(cell, label, 12.5, color, current == n);
        if available {
            ui.hit(cell, act(Action::Parallelism(n)));
        }
        if hot {
            ui.io.hint = if n == 1 {
                "按列表顺序逐个执行，场景内的步骤始终按顺序运行".into()
            } else if available {
                format!("仅本次手动运行，同时最多 {n} 个场景。变量和 Cookie 各自独立")
            } else {
                format!("至少需要 {n} 个场景")
            };
        }
    }
    let text = if current > 1 {
        "仅本次并发，按列表顺序启动"
    } else {
        "场景间的变量与 Cookie 相互独立"
    };
    let space = b.right() - track.right() - 13.;
    if space >= ui.width(text, 12.5) {
        ui.text(
            r(track.right() + 13., b.y, space, b.h),
            text,
            12.5,
            MUTED,
            false,
        );
    }
}

fn editor(ui: &mut Ui, b: Rect, w: &Work, suite: &Suite) -> f32 {
    let p = w.p();
    let reports = last_run(p, suite);
    let x = b.x;
    let y = b.y;
    settings(ui, r(x, y + 7., b.w, 42.), w, suite);
    overview(ui, r(x, y + 56., b.w, 72.), suite, p, &reports);
    ui.text(r(x, y + 143., 84., 32.), "执行顺序", 16., INK, true);
    order_controls(ui, r(x + 84., y + 143., b.w - 206., 32.), w, suite);
    let count = suite.scene_ids.len();
    let rows = r(x, y + 183., b.w, b.h - 192.);
    if count == 0 {
        let first = p.scenarios.is_empty();
        let action = if first {
            ("新建场景", A::NewScene)
        } else {
            ("选择场景", act(Action::Pick))
        };
        let hint = if first {
            "先创建一个场景，再将它添加到套件。"
        } else {
            "引用已有场景，保存的步骤和测试数据会同步生效。"
        };
        blank(
            ui,
            rows,
            "添加第一个场景",
            hint,
            w.running.is_none().then_some(action),
        );
        return 0.;
    }
    if count < MAX_SCENES && w.running.is_none() {
        ui.button(
            r(b.right() - 108., y + 143., 108., 32.),
            "添加场景",
            "plus",
            false,
            act(Action::Pick),
        );
    }
    list(ui, rows, count, w.suites.offset, |ui, area, i| {
        row(ui, area, w, suite, i, &reports)
    })
}

pub fn draw(ui: &mut Ui, area: Rect, w: &mut Work) {
    let inner = area.inset(18., 14.);
    let Some(suite) = w.projects[w.project].suites.get(w.suites.selected) else {
        blank(
            ui,
            inner,
            "测试套件",
            "组合多个场景，手动选择串行或并发，也可在本机定时串行运行。",
            w.running
                .is_none()
                .then_some(("新建套件", act(Action::New))),
        );
        if w.running.is_some() {
            ui.button(
                r(inner.right() - 108., inner.y, 108., 34.),
                "停止运行",
                "stop",
                true,
                A::Run,
            );
        }
        return;
    };
    if (w.schedule.is_some() && w.suites.panel == Panel::Schedule)
        || (w.running.is_some() && w.suites.panel != Panel::Editor)
    {
        w.suites.panel(Panel::Editor);
    }
    header(ui, r(inner.x, inner.y, inner.w, 48.), w, suite);
    let b = r(inner.x, inner.y + 49., inner.w, inner.h - 49.);
    w.suites.offset = match &w.suites.panel {
        Panel::Picker => picker(ui, b, w, suite),
        Panel::Schedule => {
            schedule(ui, b, w);
            0.
        }
        Panel::Delete(_) => {
            confirm_delete(ui, b, suite);
            0.
        }
        Panel::Editor => editor(ui, b, w, suite),
    };
}
