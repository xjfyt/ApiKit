//! Scenario map. Coordinates refer to saved positions, so two occurrences of
//! the same request always lead back to their own rule editors.
use super::*;
use apikit_core::StepOptions;

mod edges;
mod nodes;
#[cfg(test)]
mod tests;

const CAP: f32 = 28.;

#[derive(Clone, Copy)]
struct Spacing {
    pad: f32,
    gap: f32,
    card: f32,
    fork: f32,
    join: f32,
    exit: f32,
}

impl Spacing {
    // Short windows preserve full-size type and click targets. Change the
    // spacing between nodes and around labels, never the text scale.
    fn for_height(height: f32) -> Self {
        let amount = ((height - 446.) / 112.).clamp(0., 1.);
        let size = |compact: f32, normal: f32| (compact + (normal - compact) * amount).round();
        Self {
            pad: size(10., 18.),
            gap: size(15., 24.),
            card: size(52., 62.),
            fork: size(66., 82.),
            join: size(18., 24.),
            exit: size(18., 26.),
        }
    }
}

struct Row {
    i: usize,
    y: f32,
    branch: bool,
    fallback: bool,
}

impl Row {
    fn height(&self, s: Spacing) -> f32 {
        if self.branch {
            s.fork + s.card + s.join
        } else {
            s.card
        }
    }
}

struct Cycle {
    first: usize,
    end: usize,
    y: f32,
    bottom: f32,
    wide: bool,
}

struct Layout {
    rows: Vec<Row>,
    cycles: Vec<Cycle>,
    height: f32,
}

impl Layout {
    // Never expand repetitions. Even an unfinished or invalid rule must
    // leave its original step reachable for correction.
    fn new(scene: &Scenario, s: Spacing) -> Self {
        let mut rows = Vec::new();
        let mut cycles = Vec::new();
        let mut y = s.pad + CAP;
        let mut i = 0;
        let n = scene.steps.len();
        while i < n {
            let count = scene
                .options
                .get(i)
                .filter(|o| o.op != "else" && (2..=100).contains(&o.loop_count))
                .map_or(0, |o| o.loop_steps);
            let has_loop = count > 0 && count <= n - i;
            let end = i + if has_loop { count } else { 1 };
            let first = i;
            let top = y + s.gap;
            if has_loop {
                y = top + CAP;
            }
            let mut wide = false;
            while i < end {
                let branch = scene
                    .options
                    .get(i)
                    .is_some_and(|o| !matches!(o.op.as_str(), "" | "else"));
                let fallback = branch
                    && i + 1 < if has_loop { end } else { n }
                    && scene
                        .options
                        .get(i + 1)
                        .is_some_and(|o| o.op == "else" && o.loop_steps == 0);
                let row = Row {
                    i,
                    y: y + s.gap,
                    branch,
                    fallback,
                };
                wide |= branch;
                y = row.y + row.height(s);
                rows.push(row);
                i += if fallback { 2 } else { 1 };
            }
            if has_loop {
                y += s.exit;
                cycles.push(Cycle {
                    first,
                    end,
                    y: top,
                    bottom: y,
                    wide,
                });
            }
        }
        Self {
            rows,
            cycles,
            height: y + s.gap + CAP + s.pad,
        }
    }
}

fn heading(ui: &mut Ui, b: Rect, scene: &Scenario, project: &Project, editor: &flow::Editor) {
    let (summary, color, hint) = match editor.planned(project, scene) {
        Ok(0) => ("全部步骤已停用".into(), MUTED, None),
        Ok(max) => {
            let rows = runner::scenario_data(project, scene).map_or(1, |v| v.len().max(1));
            (
                format!(
                    "{} 步  ×  {rows} 行    ·    请求预算上限 {max} 次",
                    scene.steps.len()
                ),
                MUTED,
                Some("预检计入全部数据行、循环和重复次数。IF 和 ELSE 都计入预算，实际按条件执行。"),
            )
        }
        Err(error) => (error, RED, None),
    };
    let title = if scene.name.trim().is_empty() {
        "未命名场景"
    } else {
        &scene.name
    };
    let name = nodes::fit(ui, title, b.w * 0.34, 16.);
    let w = ui.width(&name, 16.) + 6.;
    ui.text(r(b.x, b.y, w, b.h), &name, 16., INK, true);
    let mut end = b.right();
    if b.w > 625. {
        end -= 158.;
        ui.icon(r(end + 9., b.y + 18., 16., 16.), "sliders", SOFT);
        ui.text(
            r(end + 31., b.y, 127., b.h),
            "点击节点编辑执行规则",
            12.,
            MUTED,
            false,
        );
    }
    let details = r(b.x + w + 10., b.y, end - b.x - w - 14., b.h);
    let text = nodes::fit(ui, &summary, details.w, 12.5);
    ui.text(details, &text, 12.5, color, false);
    if ui.hover(details) {
        ui.io.hint = hint.map_or(summary, str::to_owned);
    }
}

pub(super) fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    auto: &mut Automation,
    scene: &Scenario,
    project: &Project,
    running: bool,
) {
    if scene.steps.is_empty() {
        let action = if project.requests.is_empty() {
            ("快捷请求", A::New)
        } else {
            ("添加步骤", view(Action::Choose(false)))
        };
        empty(
            ui,
            area,
            "automation",
            "还没有测试步骤",
            "添加接口后，可在这里查看执行顺序、条件分支和循环。",
            (!running).then_some(action),
        );
        return;
    }
    heading(
        ui,
        r(area.x, area.y, area.w, 52.),
        scene,
        project,
        &auto.flow,
    );
    let board = r(area.x, area.y + 52., area.w, area.h - 64.);
    let s = Spacing::for_height(board.h);
    let layout = Layout::new(scene, s);
    auto.offset = auto.offset.clamp(0., (layout.height - board.h).max(0.));
    let cx = board.x + board.w / 2.;
    let top = board.y + ((board.h - layout.height).max(0.) * 0.4).round() - auto.offset;
    let span = (board.w - 92.).clamp(210., 676.);
    let single = span.min(354.);
    let prev = ui.clip;
    ui.clip = prev.intersect(board);
    edges::grid(ui, board);
    for cycle in &layout.cycles {
        if top + cycle.y - s.gap < ui.clip.bottom() && top + cycle.bottom > ui.clip.y {
            let width = if cycle.wide { span } else { single };
            let area = r(
                cx - width / 2.,
                top + cycle.y,
                width,
                cycle.bottom - cycle.y,
            );
            edges::cycle(ui, area, cycle, scene.options[cycle.first].loop_count, s);
        }
    }
    nodes::terminal(ui, cx, top + s.pad, true, s);
    let data = nodes::Data {
        project,
        scene,
        editor: &auto.flow,
    };
    for row in &layout.rows {
        let y = top + row.y;
        if y - s.gap > ui.clip.bottom() {
            break;
        }
        if y + row.height(s) < ui.clip.y {
            continue;
        }
        edges::down(ui, cx, y, s);
        if row.branch {
            let band = r(cx - span / 2., y, span, row.height(s));
            data.branch(ui, band, row, s);
        } else {
            let card = r(cx - single / 2., y, single, s.card);
            data.card(ui, card, row.i, false);
        }
    }
    nodes::terminal(ui, cx, top + layout.height - s.pad - CAP, false, s);
    ui.clip = prev;
    ui.border(board, LINE, 14.);
    ui.scrollbar(board.inset(3., 5.), layout.height - 10., auto.offset);
}
