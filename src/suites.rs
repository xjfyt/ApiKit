//! Compose independent saved scenarios without copying their requests or data.
//! Only suite definitions are stored with the project. The local timer lives
//! in the scheduler and always requires a separate execution confirmation.
use crate::{ui::*, workbench::Work};
use apikit_core::{Project, Suite, id};
use std::collections::HashSet;

mod controls;
mod view;
pub use view::draw;

const MAX_SCENES: usize = 100;
pub(crate) const MAX_PARALLELISM: usize = 4;

#[derive(Clone, Debug, Default, PartialEq)]
enum Panel {
    #[default]
    Editor,
    Picker,
    Schedule,
    Delete(String),
}

#[derive(Default)]
pub struct Suites {
    pub open: bool,
    pub selected: usize,
    pub offset: f32,
    panel: Panel,
    query: String,
    interval: String,
    // The choice is local to the next manual run of this suite. Keep a
    // separate in-flight label so switching tabs never arms another batch.
    manual: Option<(String, usize)>,
    active: Option<(String, usize)>,
}

impl Suites {
    pub(crate) fn parallelism(&self, suite: &Suite) -> usize {
        let limit = suite.scene_ids.len().clamp(1, MAX_PARALLELISM);
        self.manual
            .as_ref()
            .filter(|(id, _)| self.can_run() && *id == suite.id)
            .map_or(1, |(_, n)| (*n).clamp(1, limit))
    }

    pub(crate) fn started(&mut self, suite: &Suite, limit: usize) {
        self.manual = None;
        self.active = Some((suite.id.clone(), limit));
    }

    pub(crate) fn finished(&mut self) {
        self.active = None;
    }

    pub fn can_run(&self) -> bool {
        self.open && self.panel == Panel::Editor
    }

    fn panel(&mut self, panel: Panel) {
        self.offset = 0.;
        self.panel = panel;
        self.query.clear();
        self.manual = None;
    }
    fn interval(&self) -> Option<u64> {
        self.interval
            .trim()
            .parse()
            .ok()
            .filter(|n| (1..=1440).contains(n))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum Field {
    Name(String),
    Interval,
    Query,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    New,
    Select(usize),
    Pick,
    Done,
    Append(String),
    Move(usize, usize),
    Remove(usize),
    Parallelism(usize),
    TogglePolicy,
    Schedule,
    AskDelete,
    Delete,
}

fn act(a: Action) -> A {
    A::Suites(a)
}

pub fn open(w: &mut Work) {
    w.nav = 1;
    w.suites.open = true;
    w.suites.selected = w.suites.selected.min(w.p().suites.len().saturating_sub(1));
    w.suites.panel(Panel::Editor);
}

pub fn change(w: &mut Work, field: &Field, value: String) {
    if !w.suites.open || w.nav != 1 {
        return;
    }
    match field {
        Field::Name(id) if w.suites.panel == Panel::Editor && w.running.is_none() => {
            let project = &mut w.projects[w.project];
            if let Some(suite) = project.suites.get_mut(w.suites.selected)
                && suite.id == *id
                && suite.name != value
            {
                suite.name = value;
                w.scene_dirty = true;
                w.check_schedule();
            }
        }
        Field::Interval if w.suites.panel == Panel::Schedule => w.suites.interval = value,
        Field::Query if w.suites.panel == Panel::Picker => {
            w.suites.query = value;
            w.suites.offset = 0.;
        }
        _ => {}
    }
}

fn validate_name(p: &Project, suite: &Suite) -> Result<(), String> {
    let name = suite.name.trim();
    if name.is_empty() {
        return Err("请填写套件名称".into());
    }
    if p.suites
        .iter()
        .any(|s| s.id != suite.id && s.name.trim() == name)
    {
        return Err("同一项目的套件名称不能重复".into());
    }
    Ok(())
}

pub fn validate_save(p: &Project) -> Result<(), String> {
    if p.suites.is_empty() {
        return Ok(());
    }
    let scenes: HashSet<_> = p.scenarios.iter().map(|s| s.id.as_str()).collect();
    let mut names = HashSet::new();
    for suite in &p.suites {
        if suite.name.trim().is_empty() || !names.insert(suite.name.trim()) {
            validate_name(p, suite)?;
        }
        if suite.scene_ids.len() > MAX_SCENES {
            return Err("每个套件最多添加 100 个场景".into());
        }
        let mut seen = HashSet::new();
        for scene in &suite.scene_ids {
            if !scenes.contains(scene.as_str()) {
                return Err(format!(
                    "「{}」引用的场景不存在，请移除后重新添加",
                    suite.name
                ));
            }
            if !seen.insert(scene) {
                return Err(format!("「{}」包含重复场景", suite.name));
            }
        }
    }
    Ok(())
}

fn new_name(project: &Project) -> String {
    let used: HashSet<_> = project.suites.iter().map(|s| s.name.trim()).collect();
    let mut index = 1;
    loop {
        let name = format!("测试套件 {index}");
        if !used.contains(name.as_str()) {
            return name;
        }
        index += 1;
    }
}

pub fn apply(w: &mut Work, action: Action) -> Result<(), String> {
    if !w.suites.open || w.nav != 1 {
        return Err("请先打开测试套件".into());
    }
    let selected = w.suites.selected;
    let p = &mut w.projects[w.project];
    // Allow switching and deleting even when an imported draft has no name.
    if matches!(action, Action::New | Action::Schedule)
        && let Some(suite) = p.suites.get(selected)
    {
        validate_name(p, suite)?;
    }
    match action {
        Action::Select(i) => {
            if i >= p.suites.len() {
                return Err("套件已不存在".into());
            }
            w.suites.selected = i;
            w.suites.panel(Panel::Editor);
            return Ok(());
        }
        Action::Done => {
            w.suites.panel(Panel::Editor);
            return Ok(());
        }
        Action::Schedule => {
            w.suites.interval = w
                .schedule
                .as_ref()
                .map_or_else(|| "15".into(), |s| s.minutes.to_string());
            w.suites.panel(Panel::Schedule);
            return Ok(());
        }
        _ if w.running.is_some() => return Err("请等待当前测试结束".into()),
        Action::New => {
            w.suites.selected = p.suites.len();
            p.suites.push(Suite {
                id: id(),
                name: new_name(p),
                ..Default::default()
            });
            w.suites.panel(Panel::Editor);
        }
        op => {
            let suite = p.suites.get_mut(selected).ok_or("请先选择套件")?;
            let ids = &mut suite.scene_ids;
            match op {
                Action::Parallelism(n) if w.suites.can_run() => {
                    if !(1..=MAX_PARALLELISM).contains(&n) || n > ids.len() {
                        return Err("并发数不能超过场景数，最多并发 4 个场景".into());
                    }
                    w.suites.manual = (n > 1).then(|| (suite.id.clone(), n));
                    return Ok(());
                }
                Action::Pick if ids.len() < MAX_SCENES => {
                    w.suites.panel(Panel::Picker);
                    return Ok(());
                }
                Action::Pick => return Err("每个套件最多添加 100 个场景".into()),
                Action::AskDelete => {
                    w.suites.panel(Panel::Delete(suite.id.clone()));
                    return Ok(());
                }
                Action::Delete if matches!(&w.suites.panel, Panel::Delete(id) if *id == suite.id) =>
                {
                    p.suites.remove(selected);
                    w.suites.selected = selected.min(p.suites.len().saturating_sub(1));
                    w.suites.panel(Panel::Editor);
                }
                Action::Append(id) if w.suites.panel == Panel::Picker => {
                    if ids.len() >= MAX_SCENES {
                        return Err("每个套件最多添加 100 个场景".into());
                    }
                    if !p.scenarios.iter().any(|s| s.id == id) || ids.contains(&id) {
                        return Err("场景不存在或已添加".into());
                    }
                    ids.push(id);
                }
                Action::Move(i, j) if i < ids.len() && j < ids.len() => {
                    ids.swap(i, j);
                }
                Action::Remove(i) if i < ids.len() => {
                    ids.remove(i);
                    w.suites.manual = None;
                }
                Action::TogglePolicy => suite.stop_on_fail = !suite.stop_on_fail,
                _ => return Err("套件内容已变化，请重新选择".into()),
            }
        }
    }
    w.scene_dirty = true;
    w.check_schedule();
    Ok(())
}

#[cfg(test)]
mod tests;
