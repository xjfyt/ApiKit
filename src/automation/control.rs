//! State transitions for scenes and shared datasets. Both editors retain their
//! source text until formatting or reverting, and only commit parseable rows.
use super::*;

fn parse(auto: &mut Automation, source: Source, rows: &mut Vec<Vars>, text: String) {
    auto.columns = None;
    auto.table_size = None;
    let error = match runner::dataset(&text) {
        Ok(parsed) => {
            *rows = parsed;
            None
        }
        Err(error) => Some(error),
    };
    auto.drafts.insert(source, Draft { text, error });
}

pub fn change(field: &Field, value: String, auto: &mut Automation, project: &mut Project) {
    match field {
        Field::Step(i, kind) => {
            if auto.page == 0
                && !auto.graph
                && let Some(scene) = project.scenarios.get_mut(auto.scene)
            {
                auto.flow.change(scene, *i, *kind, value);
            }
        }
        Field::Cell(row, column) => grid::edit(auto, project, *row, *column, value),
        Field::Name | Field::Folder | Field::Data => {
            let Some(scene) = project.scenarios.get_mut(auto.scene) else {
                return;
            };
            if *field == Field::Name {
                scene.name = value;
            } else if *field == Field::Folder {
                scene.folder = value;
            } else if scene.dataset_id.is_empty() {
                parse(
                    auto,
                    Source::Scene(scene.id.clone()),
                    &mut scene.data,
                    value,
                );
            }
        }
        Field::DatasetName | Field::DatasetRows => {
            let Some(data) = project.datasets.get_mut(auto.dataset) else {
                return;
            };
            if *field == Field::DatasetName {
                data.name = value;
            } else {
                parse(
                    auto,
                    Source::Dataset(data.id.clone()),
                    &mut data.rows,
                    value,
                );
            }
        }
    }
}

fn check(auto: &Automation, name: &str, source: &Source) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err(if matches!(source, Source::Scene(_)) {
            "请填写场景名称"
        } else {
            "请填写测试数据名称"
        }
        .into());
    }
    if let Some(error) = auto.drafts.get(source).and_then(|d| d.error.as_ref()) {
        return Err(format!("{name} · {error}"));
    }
    Ok(())
}

fn check_draft(auto: &Automation, scene: &Scenario) -> Result<(), String> {
    check(auto, &scene.name, &Source::Scene(scene.id.clone()))?;
    auto.flow
        .check(scene)
        .map_err(|e| format!("{} · {e}", scene.name))
}

fn check_dataset(auto: &Automation, data: &Dataset) -> Result<(), String> {
    check(auto, &data.name, &Source::Dataset(data.id.clone()))
}

pub fn validate_save(auto: &Automation, project: &Project) -> Result<(), String> {
    for scene in &project.scenarios {
        check_draft(auto, scene)?;
    }
    for data in &project.datasets {
        check_dataset(auto, data)?;
    }
    Ok(())
}

// Use stable IDs after renaming a case. Older reports have only a name, so an
// ambiguous match must never pick an arbitrary case to replay.
fn belongs(report: &apikit_core::Report, scene: &Scenario) -> bool {
    if report.scene_id.is_empty() {
        report.name == scene.name
    } else {
        report.scene_id == scene.id
    }
}

pub(super) fn associated_scene(auto: &Automation, project: &Project) -> Option<usize> {
    let report = project.reports.get(auto.report)?;
    let mut matches = project
        .scenarios
        .iter()
        .enumerate()
        .filter(|(_, s)| belongs(report, s));
    let (index, _) = matches.next()?;
    matches.next().is_none().then_some(index)
}

pub fn validate(auto: &Automation, project: &Project) -> Result<(), String> {
    if auto.page >= 3 || auto.page == 2 && associated_scene(auto, project) != Some(auto.scene) {
        return Err("请先从左侧选择要运行的场景".into());
    }
    if auto.delete_target.is_some() {
        return Err("请先确认或取消删除".into());
    }
    let scene = project
        .scenarios
        .get(auto.scene)
        .ok_or("请先创建测试场景")?;
    check_draft(auto, scene)?;
    if scene.steps.is_empty() {
        return Err("请先添加测试步骤".into());
    }
    if !scene.dataset_id.is_empty()
        && let Some(data) = project.datasets.iter().find(|s| s.id == scene.dataset_id)
    {
        check_dataset(auto, data)?;
    }
    if runner::planned_steps(project, scene)? == 0 {
        return Err("请至少启用一个测试步骤".into());
    }
    let ids: HashSet<_> = project.requests.iter().map(|request| &request.id).collect();
    if scene.steps.iter().any(|id| !ids.contains(id)) {
        return Err("部分步骤的接口已删除，请重新添加".into());
    }
    Ok(())
}

fn source(auto: &Automation, p: &Project) -> Result<Source, String> {
    if auto.page == 3 {
        Ok(Source::Dataset(
            p.datasets
                .get(auto.dataset)
                .ok_or("请选择测试数据")?
                .id
                .clone(),
        ))
    } else {
        Ok(Source::Scene(
            p.scenarios.get(auto.scene).ok_or("请选择场景")?.id.clone(),
        ))
    }
}

fn bind(
    auto: &mut Automation,
    p: &mut Project,
    scene: usize,
    dataset: Option<usize>,
) -> Result<(), String> {
    let entry = p.scenarios.get_mut(scene).ok_or("请选择场景")?;
    check_draft(auto, entry)?;
    let id = if let Some(idx) = dataset {
        let data = p.datasets.get(idx).ok_or("测试数据已删除")?;
        check_dataset(auto, data)?;
        if data.id.is_empty() || data.rows.is_empty() {
            return Err("请先添加有效的测试数据".into());
        }
        data.id.clone()
    } else {
        String::new()
    };
    entry.dataset_id = id;
    auto.scene = scene;
    auto.page(1);
    Ok(())
}

fn delete(auto: &mut Automation, p: &mut Project, pending: Option<Source>) -> Result<(), String> {
    let active = source(auto, p)?;
    if pending.as_ref() != Some(&active) {
        return Err("选中项已变化，未执行删除".into());
    }
    match &active {
        Source::Dataset(id) => {
            if p.scenarios.iter().any(|s| &s.dataset_id == id) {
                return Err("有场景引用此数据，请先在场景的测试数据页切换来源".into());
            }
            p.datasets.remove(auto.dataset);
            if p.datasets.is_empty() {
                auto.page(4);
            } else {
                auto.open_dataset(auto.dataset.min(p.datasets.len() - 1));
            }
        }
        Source::Scene(id) => {
            if p.suites.iter().any(|suite| suite.scene_ids.contains(id)) {
                return Err("有测试套件引用此场景，请先从套件中移除".into());
            }
            auto.flow.discard(id);
            p.scenarios.remove(auto.scene);
            auto.open_scene(auto.scene.min(p.scenarios.len().saturating_sub(1)));
        }
    }
    auto.drafts.remove(&active);
    Ok(())
}

pub fn apply(action: Action, auto: &mut Automation, p: &mut Project) -> Result<(), String> {
    use Action::*;
    let pending = auto.delete_target.take();
    match action {
        NewRow => grid::add_row(auto, p)?,
        Library => auto.page(4),
        Filter(index) => auto.filter = index,
        Single(i) => {
            let request = p.requests.get(i).ok_or("选择的接口已不存在")?;
            auto.open_scene(p.scenarios.len());
            auto.filter = 0;
            p.scenarios.push(Scenario {
                id: apikit_core::id(),
                name: if request.name.trim().is_empty() {
                    format!("{} 单接口用例", request.method)
                } else {
                    request.name.clone()
                },
                steps: vec![request.id.clone()],
                folder: "单接口用例".into(),
                ..Default::default()
            });
        }
        NewDataset | Promote => {
            let mut data = apikit_core::Dataset {
                id: apikit_core::id(),
                name: format!("测试数据 {}", p.datasets.len() + 1),
                ..Default::default()
            };
            if action == Promote {
                let scene = p.scenarios.get_mut(auto.scene).ok_or("请选择场景")?;
                check_draft(auto, scene)?;
                if !scene.dataset_id.is_empty() || scene.data.is_empty() {
                    return Err("请先填写场景内的测试数据".into());
                }
                data.name = format!("{} 数据", scene.name.trim());
                data.rows = scene.data.clone();
                scene.dataset_id = data.id.clone();
            }
            auto.open_dataset(p.datasets.len());
            auto.filter = 0;
            p.datasets.push(data);
        }
        Dataset(i) => {
            p.datasets.get(i).ok_or("所选的测试数据已删除")?;
            auto.open_dataset(i);
        }
        Bind(idx) => bind(auto, p, auto.scene, idx)?,
        UseInScene(i) => {
            let scene = p.scenarios.get(i).ok_or("请选择场景")?;
            if !scene.dataset_id.is_empty() {
                return Err("场景已有引用，请从场景的测试数据页切换来源".into());
            }
            bind(auto, p, i, Some(auto.dataset))?;
        }
        ToggleTable => {
            let key = source(auto, p)?;
            if !auto.table && auto.drafts.get(&key).is_some_and(|d| d.error.is_some()) {
                return Err("请先修正测试数据格式".into());
            }
            auto.table = !auto.table;
            auto.column = 0;
            auto.offset = 0.;
        }
        Column(i) => auto.column = i,
        Duplicate if auto.page == 3 => {
            let data = p.datasets.get(auto.dataset).ok_or("请选择测试数据")?;
            check_dataset(auto, data)?;
            let copy = apikit_core::Dataset {
                id: apikit_core::id(),
                name: format!("{} 副本", data.name.trim()),
                rows: data.rows.clone(),
            };
            auto.open_dataset(p.datasets.len());
            p.datasets.push(copy);
        }
        Duplicate => {
            let scene = p.scenarios.get(auto.scene).ok_or("请选择场景")?;
            check_draft(auto, scene)?;
            let mut duplicate = scene.clone();
            duplicate.id = apikit_core::id();
            duplicate.name = format!("{} 副本", scene.name.trim());
            auto.open_scene(p.scenarios.len());
            p.scenarios.push(duplicate);
        }
        AskDelete => auto.delete_target = Some(source(auto, p)?),
        CancelDelete => {}
        ConfirmDelete => delete(auto, p, pending)?,
        Page(pane) => {
            if auto.page == 2 && pane < 2 && p.reports.get(auto.report).is_some() {
                auto.scene = associated_scene(auto, p).ok_or("没有可定位的场景")?;
            }
            auto.page(pane.min(2));
            if auto.page == 2
                && let Some(scene) = p.scenarios.get(auto.scene)
            {
                auto.report = p
                    .reports
                    .iter()
                    .position(|r| belongs(r, scene))
                    .unwrap_or(p.reports.len());
            }
        }
        Inspect(i) => auto.selected = (auto.selected != Some(i)).then_some(i),
        TrendFailures => auto.trend_failures = !auto.trend_failures,
        TrendReport(id) => report::select_related(auto, p, &id)?,
        ToggleGraph if auto.page == 0 && p.scenarios.get(auto.scene).is_some() => {
            let graph = !auto.graph;
            auto.page(0);
            auto.graph = graph;
        }
        GraphStep(i) if auto.page == 0 && auto.graph => {
            let scene = p.scenarios.get_mut(auto.scene).ok_or("请选择场景")?;
            if i >= scene.steps.len() {
                return Err("步骤已发生变化，请重新选择".into());
            }
            auto.page(0);
            auto.flow.apply(scene, EditStep(i))?;
        }
        DragStep(_) => {}
        OnlyFailed => {
            auto.only_failed = !auto.only_failed;
            auto.selected = None;
            auto.offset = 0.;
        }
        Export => report::export(p.reports.get(auto.report).ok_or("请选择运行报告")?)?,
        ImportData => {
            if let Some(text) = data::load()? {
                let field = if auto.page == 3 {
                    Field::DatasetRows
                } else {
                    Field::Data
                };
                change(&field, text, auto, p);
                auto.table = false;
            }
        }
        RevertData | FormatJson => {
            let key = source(auto, p)?;
            if action == FormatJson && auto.drafts.get(&key).is_some_and(|d| d.error.is_some()) {
                return Err("请先修正测试数据格式".into());
            }
            auto.drafts.remove(&key);
            auto.table = false;
        }
        other => {
            let scene = p.scenarios.get_mut(auto.scene).ok_or("请选择场景")?;
            let size = scene.steps.len();
            match other {
                Append(i) => {
                    let request = p.requests.get(i).ok_or("选择的接口已不存在")?;
                    if size >= 10_000 {
                        return Err("最多添加 10,000 个步骤".into());
                    }
                    scene.steps.push(request.id.clone());
                    auto.offset = f32::MAX;
                }
                StopOnFail => scene.stop_on_fail = !scene.stop_on_fail,
                edit if auto.page == 0 && !auto.graph => auto.flow.apply(scene, edit)?,
                _ => return Err("步骤已发生变化，请重新选择".into()),
            }
        }
    }
    Ok(())
}
