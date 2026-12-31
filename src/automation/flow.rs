//! A rule belongs to a step occurrence, not to the underlying request. An
//! interface may appear more than once in a scenario with different rules.
use super::*;
use apikit_core::{StepCondition, StepOptions};
use std::collections::BTreeMap;

mod guard;

pub(super) fn can_move(scene: &Scenario, from: usize, to: usize) -> Result<(), String> {
    guard::can_move(scene, from, to)
}

pub(super) const OPERATORS: [(&str, &str); 6] = [
    ("", "始终执行"),
    ("eq", "等于"),
    ("ne", "不等于"),
    ("contains", "包含"),
    ("exists", "存在"),
    ("missing", "不存在"),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepField {
    Variable,
    Expected,
    ClauseVariable(usize, usize),
    ClauseExpected(usize, usize),
    Repeat,
    Delay,
    LoopEnd,
    LoopCount,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GroupAction {
    Start,
    Flatten,
    AddGroup,
    AddClause(usize),
    Remove(usize, usize),
    Operator(usize, usize, &'static str),
    Pick(usize, usize, String),
}

fn blank() -> StepCondition {
    StepCondition {
        op: "eq".into(),
        ..Default::default()
    }
}

const STALE: &str = "条件已发生变化，请重新选择";
const UNLINK: &str = "请先在下一步解除 ELSE 分支，再移除当前条件";

pub(super) fn has_else(scene: &Scenario, i: usize) -> bool {
    scene.options.get(i + 1).is_some_and(|opt| opt.op == "else")
}

pub(super) fn loop_owner(scene: &Scenario, i: usize) -> Option<usize> {
    scene
        .options
        .iter()
        .take(i + 1)
        .enumerate()
        .rev()
        .find(|(k, opt)| opt.loop_steps > i - k)
        .map(|(k, _)| k)
}

pub(super) fn looping(opt: &StepOptions) -> bool {
    opt.loop_steps != 0 || opt.loop_count != 0
}

pub(super) fn allow_else(scene: &Scenario, i: usize) -> Result<(), &'static str> {
    if i == 0
        || scene
            .options
            .get(i - 1)
            .is_none_or(|prev| matches!(prev.op.as_str(), "" | "else"))
    {
        return Err("ELSE 必须紧跟有条件的步骤");
    }
    if has_else(scene, i) {
        return Err(UNLINK);
    }
    if scene.options.get(i).is_some_and(looping) || loop_owner(scene, i - 1) != loop_owner(scene, i)
    {
        return Err("ELSE 必须与上一条条件在同一循环内或都在循环外");
    }
    Ok(())
}

// The editor uses an inclusive, one-based last step. The saved span is relative
// so that moving an unrelated step past the loop keeps the same occurrences.
fn loop_length(scene: &Scenario, i: usize, end: usize) -> Result<usize, &'static str> {
    if end <= i || end > scene.steps.len() {
        return Err("循环终点应从当前步骤到场景最后一步");
    }
    if scene.options.get(i).is_some_and(|opt| opt.op == "else") {
        return Err("请从 ELSE 对应的条件步骤或更早的步骤开始循环");
    }
    if i > 0 && loop_owner(scene, i - 1).is_some_and(|k| scene.options[k].loop_steps > i - k)
        || scene.options.iter().take(end).skip(i + 1).any(looping)
    {
        return Err("循环区段不能重叠，请先调整相邻的循环");
    }
    if has_else(scene, end - 1) {
        return Err("循环区段不能拆开 IF 与 ELSE，请一并包含或移出");
    }
    Ok(end - i)
}

fn clause(opt: &mut StepOptions, group: usize, row: usize) -> Option<&mut StepCondition> {
    if opt.op != "groups" {
        return None;
    }
    opt.groups.get_mut(group)?.get_mut(row)
}

/// Converting a simple condition keeps both sides and the operator intact.
/// No multi-clause expression can silently become a single comparison.
fn edit_groups(opt: &mut StepOptions, action: GroupAction) -> Result<(), String> {
    use GroupAction::*;
    if action == Start && !matches!(opt.op.as_str(), "groups" | "else") {
        let first = if opt.op.is_empty() {
            opt.variable.clear();
            opt.expected.clear();
            blank()
        } else {
            StepCondition {
                op: std::mem::take(&mut opt.op),
                variable: std::mem::take(&mut opt.variable),
                expected: std::mem::take(&mut opt.expected),
            }
        };
        opt.op = "groups".into();
        opt.groups = vec![vec![first]];
        return Ok(());
    }
    if opt.op != "groups" {
        return Err(STALE.into());
    }
    match action {
        Flatten if opt.groups.len() == 1 && opt.groups[0].len() == 1 => {
            let first = opt.groups.pop().unwrap().pop().unwrap();
            opt.op = first.op;
            opt.variable = first.variable;
            opt.expected = first.expected;
        }
        AddGroup => {
            if opt.groups.len() >= 8 {
                return Err("每步最多 8 组条件".into());
            }
            opt.groups.push(vec![blank()]);
        }
        AddClause(g) => {
            let group = opt.groups.get_mut(g).ok_or(STALE)?;
            if group.len() >= 8 {
                return Err("每组最多 8 条条件".into());
            }
            group.push(blank());
        }
        Remove(g, k) => {
            clause(opt, g, k).ok_or(STALE)?;
            opt.groups[g].remove(k);
            if opt.groups[g].is_empty() {
                opt.groups.remove(g);
            }
            if opt.groups.is_empty() {
                opt.op.clear();
            }
        }
        Operator(g, k, op) if !op.is_empty() && OPERATORS.iter().any(|(key, _)| *key == op) => {
            let item = clause(opt, g, k).ok_or(STALE)?;
            item.op = op.into();
            if !compare(op) {
                item.expected.clear();
            }
        }
        Pick(g, k, key) => clause(opt, g, k).ok_or(STALE)?.variable = key,
        _ => return Err(STALE.into()),
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Editor {
    pub opened: Option<usize>,
    pub folding: Option<usize>,
    pub reveal: bool,
    pub reveal_clause: Option<(usize, usize)>,
    // A half-entered value never replaces the last valid number. Unlike input
    // focus, invalid drafts survive a page or scenario change until repaired.
    errors: HashMap<String, BTreeMap<usize, Invalid>>,
}

#[derive(Default)]
pub(super) struct Invalid {
    pub repeat: Option<String>,
    pub delay: Option<String>,
    pub loop_end: Option<(String, &'static str)>,
    pub loop_count: Option<String>,
}

impl Invalid {
    fn message(&self) -> Option<&'static str> {
        if self.repeat.is_some() {
            Some("执行次数请填 1 至 100 的整数")
        } else if self.delay.is_some() {
            Some("每次等待请填 0 至 60,000 的整数，单位为毫秒")
        } else if let Some((_, message)) = self.loop_end {
            Some(message)
        } else if self.loop_count.is_some() {
            Some("循环轮数请填 2 至 100 的整数")
        } else {
            None
        }
    }
}

pub(super) fn compare(op: &str) -> bool {
    matches!(op, "eq" | "ne" | "contains")
}

fn write(scene: &mut Scenario, i: usize) -> &mut StepOptions {
    if i >= scene.options.len() {
        scene.options.resize_with(i + 1, StepOptions::default);
    }
    &mut scene.options[i]
}

/// Build suggestions only when the picker opens. Never copy values into the
/// menu or its actions. The most local source wins when a key appears twice.
pub fn variable_menu(p: &Project, auto: &Automation, index: usize) -> Result<A, String> {
    pick_menu(p, auto, index, |key| Action::PickVariable(index, key))
}

pub fn clause_menu(
    p: &Project,
    auto: &Automation,
    index: usize,
    group: usize,
    row: usize,
) -> Result<A, String> {
    let step = p
        .scenarios
        .get(auto.scene)
        .and_then(|s| s.options.get(index))
        .ok_or(STALE)?;
    if step.op != "groups" || step.groups.get(group).and_then(|v| v.get(row)).is_none() {
        return Err(STALE.into());
    }
    pick_menu(p, auto, index, |key| {
        Action::Group(index, GroupAction::Pick(group, row, key))
    })
}

fn pick_menu(
    p: &Project,
    auto: &Automation,
    index: usize,
    choose: impl Fn(String) -> Action,
) -> Result<A, String> {
    let scene = p.scenarios.get(auto.scene).ok_or("请选择场景")?;
    if auto.page != 0
        || auto.flow.opened != Some(index)
        || index >= scene.steps.len()
        || scene
            .options
            .get(index)
            .is_none_or(|o| matches!(o.op.as_str(), "" | "else"))
    {
        return Err("请重新打开步骤的执行规则".into());
    }
    let mut choices = Vec::new();
    let mut names = HashSet::new();
    let mut add = |key: &str, source: &str| {
        if choices.len() < 256
            && !key.is_empty()
            && key.len() <= 256
            && key == key.trim()
            && !key.contains(['{', '}'])
            && !key.contains(char::is_control)
            && !names.contains(key)
        {
            names.insert(key.to_owned());
            choices.push((
                format!("{key}    ·    {source}"),
                view(choose(key.to_owned())),
            ));
        }
    };
    let requests: HashMap<_, _> = p.requests.iter().map(|r| (&r.id, r)).collect();
    for (i, id) in scene.steps[..index].iter().enumerate().rev() {
        if scene.options.get(i).is_some_and(|o| o.disabled) {
            continue;
        }
        if let Some(req) = requests.get(id) {
            for rule in &req.rules {
                add(runner::capture_name(rule), "前序提取");
            }
        }
    }
    if let Ok(rows) = runner::scenario_data(p, scene) {
        for item in rows {
            for key in item.keys() {
                add(key, "测试数据");
            }
        }
    }
    if let Some(env) = p.environments.iter().find(|e| e.id == p.active_env) {
        for var in env.vars.iter().filter(|v| v.enabled) {
            add(&var.key, "环境变量");
        }
    }
    if choices.is_empty() {
        Err("没有可选的变量，可直接输入变量名".into())
    } else {
        Ok(A::Select(choices))
    }
}

impl Editor {
    pub fn collapse(&mut self) {
        self.opened = None;
        self.folding = None;
        self.reveal = false;
        self.reveal_clause = None;
    }

    pub fn invalid(&self, scene: &Scenario, i: usize) -> Option<&Invalid> {
        self.errors.get(&scene.id)?.get(&i)
    }

    pub fn issue(&self, scene: &Scenario, i: usize) -> Option<String> {
        if let Some(error) = self.invalid(scene, i).and_then(Invalid::message) {
            return Some(error.into());
        }
        let opt = scene.options.get(i)?;
        if opt.op == "else"
            && let Err(error) = allow_else(scene, i)
        {
            return Some(error.into());
        }
        if looping(opt)
            && let Err(error) = loop_length(scene, i, i.saturating_add(opt.loop_steps))
        {
            return Some(error.into());
        }
        if !opt.disabled && opt.needs_private_value() {
            return Some("条件值已脱敏，请重新填写".into());
        }
        runner::validate_step(opt).err()
    }

    fn check_numbers(&self, scene: &Scenario) -> Result<(), String> {
        if let Some((i, draft)) = self.errors.get(&scene.id).and_then(|v| v.first_key_value())
            && let Some(error) = draft.message()
        {
            return Err(format!("第 {} 步 · {error}", i + 1));
        }
        Ok(())
    }

    pub fn check(&self, scene: &Scenario) -> Result<(), String> {
        self.check_numbers(scene)?;
        runner::validate_options(scene)
    }

    pub fn planned(&self, project: &Project, scene: &Scenario) -> Result<usize, String> {
        self.check_numbers(scene)?;
        runner::planned_steps(project, scene)
    }

    pub fn change(&mut self, scene: &mut Scenario, i: usize, field: StepField, value: String) {
        if self.opened != Some(i) || i >= scene.steps.len() {
            return;
        }
        let id = scene.id.clone();
        if matches!(field, StepField::LoopEnd | StepField::LoopCount) {
            if !scene.options.get(i).is_some_and(looping) {
                return;
            }
            let steps = self.errors.entry(id).or_default();
            let invalid = steps.entry(i).or_default();
            let num = value.trim().parse::<usize>().ok();
            if field == StepField::LoopEnd {
                match loop_length(scene, i, num.unwrap_or(0)) {
                    Ok(len) => {
                        scene.options[i].loop_steps = len;
                        invalid.loop_end = None;
                    }
                    Err(reason) => invalid.loop_end = Some((value, reason)),
                }
            } else if let Some(n @ 2..=100) = num {
                scene.options[i].loop_count = n;
                invalid.loop_count = None;
            } else {
                invalid.loop_count = Some(value);
            }
            if invalid.message().is_none() {
                steps.remove(&i);
            }
            return;
        }
        let opt = write(scene, i);
        match field {
            StepField::Variable if !matches!(opt.op.as_str(), "" | "groups" | "else") => {
                opt.variable = value
            }
            StepField::Expected if compare(&opt.op) => opt.expected = value,
            StepField::Variable
            | StepField::Expected
            | StepField::LoopEnd
            | StepField::LoopCount => {}
            StepField::ClauseVariable(g, k) => {
                if let Some(item) = clause(opt, g, k) {
                    item.variable = value;
                }
            }
            StepField::ClauseExpected(g, k) => {
                if let Some(item) = clause(opt, g, k)
                    && compare(&item.op)
                {
                    item.expected = value;
                }
            }
            StepField::Repeat | StepField::Delay => {
                let steps = self.errors.entry(id).or_default();
                let invalid = steps.entry(i).or_default();
                let num = value.trim().parse::<u64>().ok();
                if field == StepField::Repeat {
                    if let Some(n @ 1..=100) = num {
                        opt.repeat = n as usize;
                        invalid.repeat = None;
                    } else {
                        invalid.repeat = Some(value);
                    }
                } else if let Some(n @ 0..=60_000) = num {
                    opt.delay_ms = n;
                    invalid.delay = None;
                } else {
                    invalid.delay = Some(value);
                }
                if invalid.message().is_none() {
                    steps.remove(&i);
                }
            }
        }
    }

    pub fn discard(&mut self, scene_id: &str) {
        self.errors.remove(scene_id);
    }

    fn remap(&mut self, scene: &Scenario, next: impl Fn(usize) -> Option<usize>) {
        self.opened = self.opened.and_then(&next);
        self.folding = None;
        self.reveal = self.opened.is_some();
        self.reveal_clause = None;
        if let Some(entries) = self.errors.get_mut(&scene.id) {
            *entries = std::mem::take(entries)
                .into_iter()
                .filter_map(|(i, draft)| next(i).map(|k| (k, draft)))
                .collect();
        }
    }

    fn reorder(&mut self, scene: &mut Scenario, from: usize, to: usize) -> Result<(), String> {
        can_move(scene, from, to)?;
        let step = scene.steps.remove(from);
        scene.steps.insert(to, step);
        // Older projects and the default rule at the tail omit options.
        if from.min(to) < scene.options.len() {
            write(scene, from.max(to));
            let options = scene.options.remove(from);
            scene.options.insert(to, options);
        }
        self.remap(scene, |i| {
            Some(if i == from {
                to
            } else if from < i && i <= to {
                i - 1
            } else if to <= i && i < from {
                i + 1
            } else {
                i
            })
        });
        Ok(())
    }

    pub fn apply(&mut self, scene: &mut Scenario, action: Action) -> Result<(), String> {
        use Action::*;
        let n = scene.steps.len();
        match action {
            EditStep(i) if i < n => {
                self.reveal_clause = None;
                self.folding = self.opened.filter(|k| *k == i);
                self.opened = (self.opened != Some(i)).then_some(i);
                self.reveal = self.opened.is_some();
            }
            ToggleStep(i) if i < n => {
                let opt = write(scene, i);
                opt.disabled = !opt.disabled;
            }
            ToggleLoop(i) if i < n && self.opened == Some(i) => {
                let (len, count) = if scene.options.get(i).is_some_and(looping) {
                    (0, 0)
                } else {
                    let end = i + 1 + usize::from(has_else(scene, i));
                    (loop_length(scene, i, end)?, 2)
                };
                let opt = write(scene, i);
                opt.loop_steps = len;
                opt.loop_count = count;
                if let Some(errors) = self.errors.get_mut(&scene.id)
                    && let Some(draft) = errors.get_mut(&i)
                {
                    draft.loop_end = None;
                    draft.loop_count = None;
                    if draft.message().is_none() {
                        errors.remove(&i);
                    }
                }
            }
            StepCondition(i, op) if i < n && self.opened == Some(i) => {
                if op == "else" {
                    allow_else(scene, i)?;
                } else if op.is_empty() && has_else(scene, i) {
                    return Err(UNLINK.into());
                } else if !OPERATORS.iter().any(|(key, _)| *key == op) {
                    return Err("不支持的执行条件".into());
                }
                let opt = write(scene, i);
                if opt.op == "groups" {
                    return Err(STALE.into());
                }
                opt.op = op.into();
                if op.is_empty() || op == "else" {
                    opt.variable.clear();
                }
                if !compare(op) {
                    opt.expected.clear();
                }
            }
            Group(i, edit) if i < n && self.opened == Some(i) => {
                if matches!(edit, GroupAction::Remove(0, 0))
                    && has_else(scene, i)
                    && scene
                        .options
                        .get(i)
                        .is_some_and(|opt| opt.groups.len() == 1 && opt.groups[0].len() == 1)
                {
                    return Err(UNLINK.into());
                }
                let opt = write(scene, i);
                let next = match &edit {
                    GroupAction::AddClause(g) => Some((*g, opt.groups.get(*g).ok_or(STALE)?.len())),
                    GroupAction::AddGroup => Some((opt.groups.len(), 0)),
                    _ => None,
                };
                let reveal = edit == GroupAction::Start || next.is_some();
                edit_groups(opt, edit)?;
                if reveal {
                    self.reveal = true;
                    self.reveal_clause = next;
                }
            }
            PickVariable(i, key) if i < n && self.opened == Some(i) => {
                self.change(scene, i, StepField::Variable, key);
            }
            ResetStep(i) if i < n && self.opened == Some(i) => {
                if has_else(scene, i) {
                    return Err(UNLINK.into());
                }
                let opt = write(scene, i);
                *opt = StepOptions {
                    disabled: opt.disabled,
                    ..Default::default()
                };
                if let Some(errors) = self.errors.get_mut(&scene.id) {
                    errors.remove(&i);
                }
            }
            Remove(i) if i < n => {
                guard::can_remove(scene, i)?;
                scene.steps.remove(i);
                if i < scene.options.len() {
                    scene.options.remove(i);
                }
                self.remap(scene, |k| {
                    (k != i).then_some(k.saturating_sub(usize::from(k > i)))
                });
            }
            Up(i) if i > 0 && i < n => self.reorder(scene, i, i - 1)?,
            Down(i) if i < n.saturating_sub(1) => self.reorder(scene, i, i + 1)?,
            MoveStep(from, to) if from < n && to < n => self.reorder(scene, from, to)?,
            _ => return Err("步骤已发生变化，请重新选择".into()),
        }
        Ok(())
    }
}
