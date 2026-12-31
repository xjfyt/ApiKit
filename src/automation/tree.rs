//! Keep the original project indices through searches and directory grouping.
use super::*;
use crate::workbench::Work;
use indexmap::IndexMap;

const ROW: f32 = 34.;
const FILTERS: [&str; 5] = ["全部", "场景用例", "测试数据", "运行报告", "未通过的报告"];

enum Row<'a> {
    Group(&'a str, &'static str, String, usize, bool),
    Scene(usize),
    Dataset(usize),
    Report(usize),
}

fn key(searching: bool, icon: &str, title: &str) -> String {
    format!("\0test-{searching}-{icon}-{title}")
}

pub fn reveal(w: &mut Work) {
    w.auto.filter = 0;
    w.filter.clear();
    w.hidden = false;
    let (icon, title) = match w.auto.page {
        0 | 1 => {
            if let Some(scene) = w.projects[w.project].scenarios.get(w.auto.scene) {
                w.folded.remove(&key(false, "folder", scene.folder.trim()));
            }
            ("automation", "场景用例")
        }
        2 => ("history", "运行报告"),
        3 => ("database", "测试数据（静态）"),
        _ => return,
    };
    w.folded.remove(&key(false, icon, title));
    let rows = entries(w.p(), "", 0, &w.folded);
    let index = rows.iter().position(|row| match row {
        Row::Scene(i) => w.auto.page < 2 && w.auto.scene == *i,
        Row::Dataset(i) => w.auto.page == 3 && w.auto.dataset == *i,
        Row::Report(i) => w.auto.page == 2 && w.auto.report == *i,
        _ => false,
    });
    w.tree_y = index.unwrap_or(0).saturating_sub(3) as f32 * ROW;
}

fn entries<'a>(
    p: &'a Project,
    query: &str,
    filter: usize,
    folded: &HashSet<String>,
) -> Vec<Row<'a>> {
    let q = query.trim().to_lowercase();
    let searching = !q.is_empty();
    let found = |s: &str| !searching || s.to_lowercase().contains(&q);
    let mut result = Vec::new();
    // Searching temporarily opens collapsed folders. These keys are separate
    // from both the normal test tree and the request library.
    let group = |items: &mut Vec<Row<'a>>, title: &'a str, icon, count| {
        if searching && count == 0 {
            return false;
        }
        let key = key(searching, icon, title);
        let open = !folded.contains(&key);
        items.push(Row::Group(title, icon, key, count, open));
        open
    };
    if matches!(filter, 0 | 1) {
        let mut folders = IndexMap::<&str, Vec<usize>>::new();
        let mut count = 0;
        for (i, s) in p.scenarios.iter().enumerate() {
            if found(&s.name) || found(&s.folder) {
                folders.entry(s.folder.trim()).or_default().push(i);
                count += 1;
            }
        }
        if group(&mut result, "场景用例", "automation", count) {
            for (name, ids) in folders {
                if name.is_empty() || group(&mut result, name, "folder", ids.len()) {
                    result.extend(ids.into_iter().map(Row::Scene));
                }
            }
        }
    }
    if matches!(filter, 0 | 2) {
        let ids = p
            .datasets
            .iter()
            .enumerate()
            .filter_map(|(i, d)| found(&d.name).then_some(i))
            .collect::<Vec<_>>();
        if group(&mut result, "测试数据（静态）", "database", ids.len()) {
            result.extend(ids.into_iter().map(Row::Dataset));
        }
    }
    if matches!(filter, 0 | 3 | 4) {
        let ids = p
            .reports
            .iter()
            .enumerate()
            .filter_map(|(i, r)| (found(&r.name) && (filter != 4 || !r.passed)).then_some(i))
            .collect::<Vec<_>>();
        let name = if filter == 4 {
            "未通过的报告"
        } else {
            "运行报告"
        };
        if group(&mut result, name, "history", ids.len()) {
            result.extend(ids.into_iter().map(Row::Report));
        }
    }
    result
}

fn header(u: &mut Ui, b: Rect, w: &Work) {
    let title = r(b.x + 15., b.y + 7., b.w - 95., 36.);
    let size = if b.w < 181. { 14. } else { 16.2 };
    u.text(title, "自动化测试", size, INK, true);
    let home = r(b.right() - 79., b.y + 11., 37., 28.);
    let active =
        !w.suites.open && (w.auto.page == 4 || (w.p().scenarios.is_empty() && w.auto.page == 0));
    if active || u.hover(home) {
        u.fill(home, PALE, 9.);
    }
    let color = if active { ACCENT } else { MUTED };
    u.center(home, "概览", 12.5, color, active);
    u.hit(home, view(Action::Library));
    let hide = r(b.right() - 39., b.y + 11., 28., 28.);
    u.tool(hide, "panel", A::Panel, "收起侧栏");

    let search = r(b.x + 10., b.y + 48., b.w - 92., 32.);
    u.fill(search, WHITE.alpha(0.68), 10.);
    u.border(search, MUTED.alpha(0.12), 10.);
    u.icon(r(search.x + 8., search.y + 8., 16., 16.), "search", SOFT);
    let clear = !w.filter.is_empty();
    let width = search.w - if clear { 46. } else { 24. };
    let field = r(search.x + 22., search.y, width, search.h);
    let hint = match width as usize {
        0..=77 => "搜索",
        78..=127 => "搜索测试",
        _ => "搜索用例、数据…",
    };
    u.input(field, F::Filter, &w.filter, hint, false, false);
    if clear {
        let close = r(search.right() - 25., search.y + 4., 24., 24.);
        u.tool(close, "close", A::ClearFilter, "清空搜索");
    }
    let filter = r(search.right() + 5., search.y, 30., 32.);
    let current = w.auto.filter;
    let labels = FILTERS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let mark = if current == i { "✓  " } else { "" };
            (format!("{mark}{name}"), view(Action::Filter(i)))
        })
        .collect();
    let (bg, rim) = if current > 0 {
        (PALE, ACCENT.alpha(0.3))
    } else {
        (WHITE.alpha(0.68), MUTED.alpha(0.12))
    };
    u.fill(filter, bg, 10.);
    u.border(filter, rim, 10.);
    u.tool(filter, "filter", A::Select(labels), "筛选测试资源");
    let mut choices = vec![("新建场景用例".into(), A::NewScene)];
    if !w.p().requests.is_empty() {
        choices.push(("单接口用例…".into(), view(Action::Choose(true))));
    }
    choices.push(("新建测试数据（静态）".into(), view(Action::NewDataset)));
    choices.push(("测试套件…".into(), A::OpenSuites));
    let add = r(b.right() - 42., search.y, 32., 32.);
    u.button(add, "", "plus", true, A::Select(choices));
    if u.hover(add) {
        u.io.hint = "新建测试资源".into();
    }
}

fn render(u: &mut Ui, b: Rect, w: &Work, row: &Row<'_>) {
    let auto = &w.auto;
    let p = w.p();
    let hover = u.hover(b);
    let (indent, name, icon, color, on, meta, action) = match *row {
        Row::Group(title, icon, ref key, count, open) => {
            let nested = icon == "folder";
            let x = b.x + if nested { 21. } else { 5. };
            let clear = icon == "history" && count > 0 && w.filter.is_empty() && auto.filter != 4;
            let right = b.right() - if clear { 26. } else { 1. };
            if hover {
                u.fill(b, WHITE.alpha(0.63), 9.);
            }
            u.icon(
                r(x, b.y + 10., 14., 14.),
                if open { "down" } else { "right" },
                SOFT,
            );
            u.icon(r(x + 17., b.y + 9., 16., 16.), icon, MUTED);
            let label = if b.w < 190. && icon == "database" {
                "静态数据"
            } else {
                title
            };
            let number = count.to_string();
            let width = u.width(&number, 11.4) + 12.;
            let bounds = r(x + 40., b.y, right - x - 48. - width, b.h);
            u.text(bounds, label, 12.8, MUTED, !nested);
            let total = r(right - width - 4., b.y, width, b.h);
            u.center(total, &number, 11.4, SOFT, false);
            u.hit(r(b.x, b.y, right - b.x, b.h), A::Folder(key.clone()));
            if clear {
                u.tool(
                    r(right, b.y + 5., 24., 24.),
                    "trash",
                    A::ClearReports,
                    "清空全部运行报告…",
                );
            }
            return;
        }
        Row::Scene(i) => {
            let s = &p.scenarios[i];
            (
                if s.folder.trim().is_empty() { 24. } else { 40. },
                &s.name,
                "play",
                ACCENT,
                auto.page < 2 && auto.scene == i,
                format!("{} 步", s.steps.len()),
                A::Scene(i),
            )
        }
        Row::Dataset(i) => {
            let d = &p.datasets[i];
            (
                24.,
                &d.name,
                "database",
                BLUE,
                auto.page == 3 && auto.dataset == i,
                format!("{} 行", d.rows.len()),
                view(Action::Dataset(i)),
            )
        }
        Row::Report(i) => {
            let item = &p.reports[i];
            let stamp = chrono::DateTime::from_timestamp(item.created as i64, 0)
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format(if b.w > 215. { "%m/%d %H:%M" } else { "%H:%M" })
                        .to_string()
                })
                .unwrap_or_default();
            (
                24.,
                &item.name,
                if item.passed { "check_circle" } else { "alert" },
                if item.passed { GREEN } else { RED },
                auto.page == 2 && auto.report == i,
                stamp,
                A::Report(i),
            )
        }
    };
    let on = on && !w.suites.open;
    let hot = u.io.motion.heat(b, hover);
    if on || hover {
        u.fill(
            b.inset(0., 1.),
            if on { PALE } else { WHITE.alpha(0.76 * hot) },
            10.,
        );
    }
    let x = b.x + indent;
    let right = b.right() - 9.;
    let width = u.width(&meta, 11.6) + 2.;
    u.icon(r(x, b.y + 9., 16., 16.), icon, color);
    let label = if name.trim().is_empty() {
        "未命名"
    } else {
        name
    };
    let bounds = r(x + 23., b.y, right - x - width - 28., b.h);
    let short = folio_cpui::truncate_end(
        &label[..label.floor_char_boundary(label.len().min(1024))],
        bounds.w - 3.,
        |s| u.width(s, 13.),
    );
    u.text(bounds, &short, 13., if on { ACCENT } else { INK }, on);
    let tail = r(right - width, b.y, width, b.h);
    u.text(tail, &meta, 11.6, if on { ACCENT } else { SOFT }, false);
    if hover {
        u.io.hint = label.to_string();
    }
    u.hit(b, action);
}

pub fn sidebar(u: &mut Ui, b: Rect, w: &mut Work) {
    if b.w < 150. || b.h < 175. {
        w.tree_area = Rect::default();
        return;
    }
    u.glass(b, 20.);
    header(u, b, w);
    let suites = r(b.x + 8., b.y + 89., b.w - 16., ROW);
    let selected = w.suites.open;
    if selected || u.hover(suites) {
        u.fill(suites, if selected { PALE } else { WHITE.alpha(0.76) }, 10.);
    }
    let c = if selected { ACCENT } else { MUTED };
    u.icon(r(suites.x + 10., suites.y + 9., 16., 16.), "layers", c);
    u.text(
        r(suites.x + 34., suites.y, suites.w - 81., ROW),
        "测试套件",
        13.,
        c,
        true,
    );
    u.center(
        r(suites.right() - 47., suites.y, 26., ROW),
        &w.p().suites.len().to_string(),
        11.4,
        c,
        false,
    );
    u.icon(
        r(suites.right() - 21., suites.y + 10., 14., 14.),
        "right",
        c,
    );
    u.hit(suites, A::OpenSuites);
    u.line(suites.x + 7., suites.bottom() + 5., suites.w - 14.);
    let mut top = suites.bottom() + 11.;
    if let Some(name) = FILTERS.get(w.auto.filter).filter(|_| w.auto.filter != 0) {
        let pill = r(b.x + 12., top, u.width(name, 12.) + 40., 24.);
        u.fill(pill, PALE, 10.);
        u.text(pill.inset(9., 0.), name, 12., ACCENT, true);
        u.icon(r(pill.right() - 20., top + 6., 12., 12.), "close", ACCENT);
        u.hit(pill, view(Action::Filter(0)));
        top += 30.;
    }
    let area = r(b.x + 6., top, b.w - 12., (b.bottom() - top - 14.).max(0.));
    w.tree_area = area;
    let old = u.clip;
    u.clip = old.intersect(area);
    let items = entries(&w.projects[w.project], &w.filter, w.auto.filter, &w.folded);
    let height = items.len() as f32 * ROW;
    w.tree_y = w.tree_y.clamp(0., (height - area.h).max(0.));
    let start = (w.tree_y / ROW).floor() as usize;
    let visible = (area.h / ROW).ceil() as usize + 1;
    for (i, item) in items.iter().enumerate().skip(start).take(visible) {
        let b = r(
            area.x + 2.,
            area.y + i as f32 * ROW - w.tree_y,
            area.w - 7.,
            ROW,
        );
        render(u, b, w, item);
    }
    if items.is_empty() {
        let notice = r(area.x, area.y + 20., area.w, 32.);
        u.center(notice, "没有匹配的测试资源", 12.6, MUTED, false);
    }
    u.scrollbar(area, height, w.tree_y);
    u.clip = old;
}

pub(super) fn landing(u: &mut Ui, area: Rect) {
    let gap = 18.;
    let width = ((area.w - 2. * gap - 32.) / 3.).clamp(140., 198.);
    let height = (area.h - 40.).clamp(96., 196.);
    let y = area.y + (area.h - height) * 0.5;
    let center = area.x + area.w * 0.5;
    for (x, title, icon, color, action) in [
        (
            center - 1.5 * width - gap,
            "新建场景用例",
            "automation",
            ACCENT,
            A::NewScene,
        ),
        (
            center - 0.5 * width,
            "新建测试数据（静态）",
            "database",
            BLUE,
            view(Action::NewDataset),
        ),
        (
            center + 0.5 * width + gap,
            "测试套件",
            "layers",
            GREEN,
            A::OpenSuites,
        ),
    ] {
        let hit = r(x, y, width, height);
        let hover = u.hover(hit);
        let heat = u.io.motion.heat(hit, hover);
        let down =
            u.io.motion
                .depression(hit, hover && u.io.pressed.as_ref() == Some(&action));
        let card = hit.inset(2. * down, 2. * down);
        u.glass(card, 18.);
        u.fill(card, color.alpha(0.026 + 0.038 * heat), 18.);
        let edge = if hover {
            color.alpha(0.43)
        } else {
            LINE.alpha(0.88)
        };
        u.border(card, edge, 18.);
        let foot = 49.;
        let side = (height - 65.).min(44.) + 3. * heat - 4. * down;
        let glyph = r(
            card.x + (card.w - side) * 0.5,
            card.y + (card.h - foot - side) * 0.5,
            side,
            side,
        );
        u.fill(
            glyph.inset(-12., -12.),
            color.alpha(0.075 + 0.04 * heat),
            21.,
        );
        u.icon(glyph, icon, color);
        let line = card.bottom() - foot;
        u.line(card.x + 15., line, card.w - 30.);
        u.center(
            r(card.x, line, card.w, foot),
            title,
            if width < 165. { 13. } else { 14. },
            if hover { color } else { INK },
            true,
        );
        u.hit(hit, action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searching_opens_matching_folders_without_changing_saved_collapse_or_project_indices() {
        let p = Project {
            scenarios: vec![
                Scenario {
                    name: "下单".into(),
                    ..Default::default()
                },
                Scenario {
                    folder: "账户".into(),
                    name: "账户状态".into(),
                    ..Default::default()
                },
            ],
            datasets: vec![Dataset {
                name: "地区".into(),
                ..Default::default()
            }],
            reports: vec![
                apikit_core::Report {
                    passed: true,
                    ..Default::default()
                },
                apikit_core::Report {
                    passed: false,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let folded = HashSet::from([key(false, "folder", "账户")]);
        assert!(
            !entries(&p, "", 0, &folded)
                .iter()
                .any(|r| matches!(r, Row::Scene(1)))
        );
        assert!(matches!(
            entries(&p, "账户", 0, &folded).last(),
            Some(Row::Scene(1))
        ));
        assert!(matches!(
            entries(&p, "地区", 2, &folded).last(),
            Some(Row::Dataset(0))
        ));
        assert!(matches!(
            entries(&p, "", 4, &folded).as_slice(),
            [Row::Group(_, _, _, 1, true), Row::Report(1)]
        ));
    }
}
