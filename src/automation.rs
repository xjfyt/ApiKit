//! Desktop scenario editor. The runner receives the same Project and Scenario
//! that these controls edit. Invalid drafts never replace a valid data table.
mod data;
mod report;
mod steps;

use crate::ui::*;
use apikit_core::{Project, Scenario, runner};
use std::collections::{HashMap, HashSet};

const BACK: Color = Color::hex(0xf6f7fc);
const MARGIN: f32 = 18.0;

#[derive(Default)]
pub struct Automation {
    pub scene: usize,
    pub page: usize,
    pub report: usize,
    pub offset: f32,
    // Keep the literal CSV or JSON while editing. The persisted form is the
    // parsed table, so a half-typed quote cannot corrupt a saved scenario.
    drafts: HashMap<String, Draft>,
    report_id: String,
    selected: Option<usize>,
    only_failed: bool,
    delete_target: Option<String>,
}

struct Draft {
    text: String,
    error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Field {
    Name,
    Data,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Page(usize),
    Append(usize),
    Up(usize),
    Down(usize),
    Remove(usize),
    StopOnFail,
    ImportData,
    RevertData,
    FormatJson,
    Inspect(usize),
    OnlyFailed,
    Export,
    Duplicate,
    AskDelete,
    ConfirmDelete,
    CancelDelete,
}

pub fn modifies(action: &Action) -> bool {
    matches!(
        action,
        Action::Append(_)
            | Action::Up(_)
            | Action::Down(_)
            | Action::Remove(_)
            | Action::StopOnFail
            | Action::Duplicate
            | Action::ConfirmDelete
            | Action::ImportData
    )
}

pub fn change(field: &Field, value: String, auto: &mut Automation, project: &mut Project) {
    let Some(scene) = project.scenarios.get_mut(auto.scene) else {
        return;
    };
    match field {
        Field::Name => scene.name = value,
        Field::Data => {
            let error = match runner::dataset(&value) {
                Ok(rows) => {
                    scene.data = rows;
                    None
                }
                Err(error) => Some(error),
            };
            auto.drafts
                .insert(scene.id.clone(), Draft { text: value, error });
        }
    }
}

fn check_draft(auto: &Automation, scene: &Scenario) -> Result<(), String> {
    if scene.name.trim().is_empty() {
        return Err("请填写场景名称".into());
    }
    if let Some(message) = auto
        .drafts
        .get(&scene.id)
        .and_then(|draft| draft.error.as_ref())
    {
        return Err(format!("{} · {message}", scene.name));
    }
    Ok(())
}

pub fn validate_save(auto: &Automation, project: &Project) -> Result<(), String> {
    for scene in &project.scenarios {
        check_draft(auto, scene)?;
    }
    Ok(())
}

// Historical reports only carry a name. Ambiguous or orphaned reports
// cannot implicitly choose an unrelated scenario for a keyboard shortcut.
fn associated_scene(auto: &Automation, project: &Project) -> Option<usize> {
    let report = project.reports.get(auto.report)?;
    let mut scenes = project
        .scenarios
        .iter()
        .enumerate()
        .filter(|(_, s)| s.name == report.name);
    let (index, _) = scenes.next()?;
    scenes.next().is_none().then_some(index)
}

pub fn validate(auto: &Automation, project: &Project) -> Result<(), String> {
    if auto.page == 2 && associated_scene(auto, project) != Some(auto.scene) {
        return Err("请先从左侧选择要运行的场景".into());
    }
    if auto.delete_target.is_some() {
        return Err("请先确认或取消删除场景".into());
    }
    let scene = project
        .scenarios
        .get(auto.scene)
        .ok_or("请先创建测试场景")?;
    check_draft(auto, scene)?;
    if scene.steps.is_empty() {
        return Err("请先添加测试步骤".into());
    }
    if scene.steps.len().saturating_mul(scene.data.len().max(1)) > 10_000 {
        return Err("一次运行最多执行 10,000 个步骤，请减少数据行或步骤数".into());
    }
    let ids: HashSet<_> = project.requests.iter().map(|request| &request.id).collect();
    if scene.steps.iter().any(|id| !ids.contains(id)) {
        return Err("部分步骤的接口已删除，请重新添加".into());
    }
    Ok(())
}

pub fn apply(action: Action, auto: &mut Automation, project: &mut Project) -> Result<(), String> {
    use Action::*;
    let pending = auto.delete_target.take();
    match action {
        Duplicate => {
            let scene = project.scenarios.get(auto.scene).ok_or("请选择场景")?;
            check_draft(auto, scene)?;
            let mut duplicate = scene.clone();
            duplicate.id = apikit_core::id();
            duplicate.name = format!("{} 副本", scene.name.trim());
            auto.scene = project.scenarios.len();
            project.scenarios.push(duplicate);
            auto.page = 0;
            auto.offset = 0.;
        }
        AskDelete => {
            auto.delete_target = project.scenarios.get(auto.scene).map(|s| s.id.clone());
        }
        CancelDelete => {}
        ConfirmDelete => {
            let scene = project.scenarios.get(auto.scene).ok_or("请选择场景")?;
            if pending.as_ref() != Some(&scene.id) {
                return Err("场景已切换，未执行删除".into());
            }
            auto.drafts.remove(&scene.id);
            project.scenarios.remove(auto.scene);
            auto.scene = auto.scene.min(project.scenarios.len().saturating_sub(1));
            auto.page = 0;
            auto.offset = 0.;
        }
        Page(p) => {
            auto.page = p.min(2);
            auto.offset = 0.;
            if auto.page == 2
                && let Some(scene) = project.scenarios.get(auto.scene)
            {
                auto.report = project
                    .reports
                    .iter()
                    .position(|report| report.name == scene.name)
                    .unwrap_or(project.reports.len());
            }
        }
        Inspect(i) => {
            auto.selected = (auto.selected != Some(i)).then_some(i);
        }
        OnlyFailed => {
            auto.only_failed = !auto.only_failed;
            auto.selected = None;
            auto.offset = 0.;
        }
        Export => report::export(project.reports.get(auto.report).ok_or("请选择运行报告")?)?,
        ImportData => {
            if let Some(text) = data::load()? {
                change(&Field::Data, text, auto, project);
            }
        }
        other => {
            let scene = project.scenarios.get_mut(auto.scene).ok_or("请选择场景")?;
            let size = scene.steps.len();
            match other {
                RevertData => {
                    auto.drafts.remove(&scene.id);
                }
                FormatJson => {
                    check_draft(auto, scene)?;
                    auto.drafts.remove(&scene.id);
                }
                Append(i) => {
                    let request = project.requests.get(i).ok_or("选择的接口已不存在")?;
                    if size >= 10_000 {
                        return Err("最多添加 10,000 个步骤".into());
                    }
                    scene.steps.push(request.id.clone());
                    auto.offset = f32::MAX;
                }
                Remove(i) if i < size => {
                    scene.steps.remove(i);
                }
                Up(i) if i > 0 && i < size => scene.steps.swap(i, i - 1),
                Down(i) if i < size.saturating_sub(1) => scene.steps.swap(i, i + 1),
                StopOnFail => scene.stop_on_fail = !scene.stop_on_fail,
                _ => return Err("步骤已发生变化，请重新选择".into()),
            }
        }
    }
    Ok(())
}

fn view(a: Action) -> A {
    A::Auto(a)
}

fn section_tabs(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    auto: &Automation,
    project: &Project,
    running: bool,
) {
    let active = auto.page;
    let entry = project.reports.get(auto.report);
    let associated = associated_scene(auto, project);
    let bar = r(area.x + MARGIN, area.y + 14., 288., 34.);
    ui.fill(bar, Color::hex(0xf0f1f8), 13.);
    let pill = ui.slide("test-page", r(3. + active as f32 * 94., 3., 94., 28.));
    ui.glass(r(bar.x + pill.x, bar.y + pill.y, pill.w, pill.h), 10.);
    for (index, label) in ["步骤编排", "测试数据", "运行报告"].into_iter().enumerate() {
        let b = r(bar.x + 3. + index as f32 * 94., bar.y + 3., 94., 28.);
        let selected = active == index;
        if !selected && ui.hover(b) {
            ui.fill(b, WHITE.alpha(0.55), 10.)
        }
        ui.center(
            b,
            label,
            13.,
            if selected { ACCENT } else { MUTED },
            selected,
        );
        ui.hit(b, view(Action::Page(index)));
    }
    let x = area.right() - MARGIN;
    let can_run = active != 2 || associated == Some(auto.scene);
    let adjacent = if active != 2 {
        Some(("保存", "save", A::Save))
    } else if entry.is_some() {
        Some(("导出 JSON", "download", view(Action::Export)))
    } else {
        None
    };
    let primary = if running {
        Some(("停止", "stop", A::Run))
    } else if can_run {
        Some((
            if active == 2 {
                "重新运行"
            } else {
                "运行"
            },
            "play",
            A::Run,
        ))
    } else {
        associated.map(|i| ("定位场景", "right", A::Scene(i)))
    };
    if let Some((label, icon, action)) = adjacent {
        let width = if active == 2 { 117. } else { 82. };
        let offset = if primary.is_some() { 118. } else { 0. };
        ui.button(
            r(x - width - offset, area.y + 14., width, 34.),
            label,
            icon,
            false,
            action,
        );
    }
    if let Some((label, icon, action)) = primary {
        let b = r(x - 107., area.y + 14., 107., 34.);
        if ui.hover(b) && active == 2 && !running && can_run {
            ui.io.hint = "使用当前场景和环境重新运行全部数据行".into();
        }
        ui.button(b, label, icon, true, action);
    }
    ui.line(area.x, area.y + 61., area.w);
}

fn empty(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    icon: &str,
    title: &str,
    hint: &str,
    button: Option<(&str, A)>,
) {
    let center = area.x + area.w * 0.5;
    let y = area.y + (area.h * 0.42 - 71.).max(10.);
    ui.fill(r(center - 23., y, 46., 46.), PALE, 16.);
    ui.icon(r(center - 11., y + 12., 22., 22.), icon, ACCENT);
    ui.center(r(area.x, y + 59., area.w, 26.), title, 16., INK, true);
    ui.center(r(area.x, y + 88., area.w, 22.), hint, 13., MUTED, false);
    if let Some((label, action)) = button {
        ui.button(
            r(center - 62., y + 128., 124., 35.),
            label,
            "plus",
            true,
            action,
        )
    }
}

pub fn draw(
    ui: &mut Ui<'_, '_>,
    area: Rect,
    auto: &mut Automation,
    project: &Project,
    running: bool,
) {
    let before = ui.clip;
    ui.clip = before.intersect(area);
    if (project.scenarios.is_empty() && project.reports.is_empty()) || area.h < 90. {
        empty(
            ui,
            area,
            "automation",
            "创建第一个测试场景",
            "把已保存的接口串成步骤，用同一套规则反复验证。",
            Some(("新建场景", A::NewScene)),
        );
        ui.clip = before;
        return;
    }
    section_tabs(ui, area, auto, project, running);
    let body = r(
        area.x + MARGIN,
        area.y + 62.,
        area.w - 2. * MARGIN,
        area.h - 62.,
    );
    if auto.page == 2 {
        if let Some(entry) = project.reports.get(auto.report) {
            report::draw(ui, body, auto, entry, project);
        } else {
            empty(
                ui,
                body,
                "list",
                "还没有运行报告",
                "运行后可查看每一步的状态、耗时和断言结果。",
                Some(("编排步骤", view(Action::Page(0)))),
            );
        }
    } else if let Some(scene) = project.scenarios.get(auto.scene) {
        if auto.page == 1 {
            data::draw(ui, body, auto, scene);
        } else {
            steps::draw(ui, body, auto, scene, project, running);
        }
    } else {
        empty(
            ui,
            body,
            "automation",
            "选择一个测试场景",
            "从左侧选择已有场景，或创建新的场景。",
            Some(("新建场景", A::NewScene)),
        );
    }
    ui.clip = before;
}

#[cfg(test)]
mod tests;
