//! Desktop scenario editor. The runner receives the same Project and Scenario
//! that these controls edit. Invalid drafts never replace a valid data table.
mod control;
mod data;
mod drag;
mod flow;
mod graph;
mod grid;
mod report;
mod steps;
mod tree;

use crate::ui::*;
use apikit_core::{Dataset, Project, Scenario, Vars, runner};
use control::associated_scene;
pub use control::{apply, change, validate, validate_save};
pub use drag::{moved, press, release};
pub use flow::{GroupAction, StepField, clause_menu, variable_menu};
pub use runner::destinations;
use std::collections::{HashMap, HashSet};
pub use tree::{reveal, sidebar};

const BACK: Color = Color::hex(0xf6f7fc);
const MARGIN: f32 = 18.0;

#[derive(Default)]
pub struct Automation {
    pub scene: usize,
    pub page: usize,
    pub report: usize,
    pub dataset: usize,
    pub filter: usize,
    pub offset: f32,
    // Keep the literal CSV or JSON while editing. The persisted form is the
    // parsed table, so a half-typed quote cannot corrupt a saved scenario.
    drafts: HashMap<Source, Draft>,
    drag: drag::Drag,
    flow: flow::Editor,
    graph: bool,
    report_id: String,
    selected: Option<usize>,
    only_failed: bool,
    trend_failures: bool,
    delete_target: Option<Source>,
    table: bool,
    column: usize,
    columns: Option<Vec<String>>,
    table_size: Option<usize>,
}

#[derive(Clone, Debug, Hash, Eq, PartialEq)]
enum Source {
    Scene(String),
    Dataset(String),
}

impl Automation {
    fn page(&mut self, p: usize) {
        self.cancel_drag();
        self.trend_failures = false;
        self.page = p;
        self.offset = 0.;
        self.column = 0;
        self.columns = None;
        self.table_size = None;
        self.table = false;
        self.delete_target = None;
        self.flow.collapse();
        self.graph = false;
    }

    pub fn open_scene(&mut self, index: usize) {
        self.page(0);
        self.scene = index;
    }

    pub fn open_report(&mut self, index: usize) {
        self.page(2);
        self.report = index;
    }

    fn open_dataset(&mut self, index: usize) {
        self.page(3);
        self.dataset = index;
    }
}

struct Draft {
    text: String,
    error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Field {
    Name,
    Data,
    Folder,
    DatasetName,
    DatasetRows,
    Cell(usize, usize),
    Step(usize, StepField),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Page(usize),
    Library,
    Choose(bool),
    Single(usize),
    Filter(usize),
    NewDataset,
    Dataset(usize),
    Bind(Option<usize>),
    UseInScene(usize),
    Promote,
    ToggleTable,
    Column(usize),
    NewRow,
    Append(usize),
    ToggleGraph,
    GraphStep(usize),
    DragStep(usize),
    MoveStep(usize, usize),
    Up(usize),
    Down(usize),
    Remove(usize),
    EditStep(usize),
    ToggleStep(usize),
    ToggleLoop(usize),
    StepCondition(usize, &'static str),
    ChooseVariable(usize),
    ChooseClause(usize, usize, usize),
    Group(usize, GroupAction),
    PickVariable(usize, String),
    ResetStep(usize),
    StopOnFail,
    ImportData,
    RevertData,
    FormatJson,
    Inspect(usize),
    OnlyFailed,
    TrendFailures,
    TrendReport(String),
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
            | Action::Single(_)
            | Action::NewDataset
            | Action::NewRow
            | Action::Bind(_)
            | Action::UseInScene(_)
            | Action::Promote
            | Action::MoveStep(_, _)
            | Action::Group(_, _)
            | Action::Up(_)
            | Action::Down(_)
            | Action::Remove(_)
            | Action::ToggleStep(_)
            | Action::ToggleLoop(_)
            | Action::StepCondition(_, _)
            | Action::PickVariable(_, _)
            | Action::ResetStep(_)
            | Action::StopOnFail
            | Action::Duplicate
            | Action::ConfirmDelete
            | Action::ImportData
    )
}

fn view(a: Action) -> A {
    A::Auto(a)
}

pub fn request_menu(project: &Project, single: bool) -> A {
    steps::selector(project, single)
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
    let standalone = active == 2 && entry.is_some() && associated.is_none();
    if standalone {
        ui.button(
            r(area.x + MARGIN, area.y + 14., 112., 34.),
            "返回概览",
            "left",
            false,
            view(Action::Library),
        );
    } else {
        let bar = r(area.x + MARGIN, area.y + 14., 288., 34.);
        ui.fill(bar, Color::hex(0xf0f1f8), 13.);
        let pill = ui.slide("test-page", r(3. + active as f32 * 94., 3., 94., 28.));
        ui.glass(r(bar.x + pill.x, bar.y + pill.y, pill.w, pill.h), 10.);
        for (index, label) in ["步骤编排", "测试数据", "运行报告"].into_iter().enumerate()
        {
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
        if active == 0
            && auto.delete_target.is_none()
            && project.scenarios.get(auto.scene).is_some()
        {
            let (icon, label) = if auto.graph {
                ("list", "步骤列表")
            } else {
                ("automation", "流程图")
            };
            let action = view(Action::ToggleGraph);
            let left = bar.right() + 10.;
            if area.right() - MARGIN - 210. - left >= 98. {
                ui.button(r(left, bar.y, 98., bar.h), label, icon, false, action);
            } else {
                ui.tool(r(left, bar.y, 32., bar.h), icon, action, label);
            }
        }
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
    if auto.page == 3
        && let Some(entry) = project.datasets.get(auto.dataset)
    {
        data::standalone(ui, area, auto, project, entry, running);
        ui.clip = before;
        return;
    }
    if auto.page == 4 || (project.scenarios.is_empty() && auto.page != 2) {
        tree::landing(ui, area);
        if running {
            ui.button(
                r(area.right() - 123., area.y + 14., 105., 34.),
                "停止",
                "stop",
                true,
                A::Run,
            );
        }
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
            data::draw(ui, body, auto, scene, project);
        } else if auto.graph {
            graph::draw(ui, body, auto, scene, project, running);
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
