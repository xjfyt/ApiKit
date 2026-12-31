//! A rule belongs to a step occurrence, not to the underlying request. An
//! interface may appear more than once in a scenario with different rules.
use super::*;
use apikit_core::StepOptions;
use std::collections::BTreeMap;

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
    Repeat,
    Delay,
}

#[derive(Default)]
pub(super) struct Editor {
    pub opened: Option<usize>,
    pub folding: Option<usize>,
    pub reveal: bool,
    // A half-entered value never replaces the last valid number. Unlike input
    // focus, invalid drafts survive a page or scenario change until repaired.
    errors: HashMap<String, BTreeMap<usize, Invalid>>,
}

#[derive(Default)]
pub(super) struct Invalid {
    pub repeat: Option<String>,
    pub delay: Option<String>,
}

impl Invalid {
    fn message(&self) -> Option<&'static str> {
        if self.repeat.is_some() {
            Some("执行次数请填 1 至 100 的整数")
        } else if self.delay.is_some() {
            Some("每次等待请填 0 至 60,000 的整数，单位为毫秒")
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
    let scene = p.scenarios.get(auto.scene).ok_or("请选择场景")?;
    if auto.page != 0
        || auto.flow.opened != Some(index)
        || index >= scene.steps.len()
        || scene.options.get(index).is_none_or(|o| o.op.is_empty())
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
                view(Action::PickVariable(index, key.to_owned())),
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
    }

    pub fn invalid(&self, scene: &Scenario, i: usize) -> Option<&Invalid> {
        self.errors.get(&scene.id)?.get(&i)
    }

    pub fn issue(&self, scene: &Scenario, i: usize) -> Option<String> {
        if let Some(error) = self.invalid(scene, i).and_then(Invalid::message) {
            return Some(error.into());
        }
        let opt = scene.options.get(i)?;
        if !opt.disabled && compare(&opt.op) && opt.expected.contains(apikit_core::store::PRIVATE) {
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
        let opt = write(scene, i);
        match field {
            StepField::Variable if !opt.op.is_empty() => opt.variable = value,
            StepField::Expected if compare(&opt.op) => opt.expected = value,
            StepField::Variable | StepField::Expected => {}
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
        if let Some(entries) = self.errors.get_mut(&scene.id) {
            *entries = std::mem::take(entries)
                .into_iter()
                .filter_map(|(i, draft)| next(i).map(|k| (k, draft)))
                .collect();
        }
    }

    fn swap(&mut self, scene: &mut Scenario, from: usize, to: usize) {
        scene.steps.swap(from, to);
        // Older projects and the default rule at the tail omit options.
        if from.min(to) < scene.options.len() {
            write(scene, from.max(to));
            scene.options.swap(from, to);
        }
        self.remap(scene, |i| {
            Some(if i == from {
                to
            } else if i == to {
                from
            } else {
                i
            })
        });
    }

    pub fn apply(&mut self, scene: &mut Scenario, action: Action) -> Result<(), String> {
        use Action::*;
        let n = scene.steps.len();
        match action {
            EditStep(i) if i < n => {
                self.folding = self.opened.filter(|k| *k == i);
                self.opened = (self.opened != Some(i)).then_some(i);
                self.reveal = self.opened.is_some();
            }
            ToggleStep(i) if i < n => {
                let opt = write(scene, i);
                opt.disabled = !opt.disabled;
            }
            StepCondition(i, op) if i < n && self.opened == Some(i) => {
                if !OPERATORS.iter().any(|(key, _)| *key == op) {
                    return Err("不支持的执行条件".into());
                }
                let opt = write(scene, i);
                opt.op = op.into();
                if op.is_empty() {
                    opt.variable.clear();
                }
                if !compare(op) {
                    opt.expected.clear();
                }
            }
            PickVariable(i, key) if i < n && self.opened == Some(i) => {
                self.change(scene, i, StepField::Variable, key);
            }
            ResetStep(i) if i < n && self.opened == Some(i) => {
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
                scene.steps.remove(i);
                if i < scene.options.len() {
                    scene.options.remove(i);
                }
                self.remap(scene, |k| {
                    (k != i).then_some(k.saturating_sub(usize::from(k > i)))
                });
            }
            Up(i) if i > 0 && i < n => self.swap(scene, i, i - 1),
            Down(i) if i < n.saturating_sub(1) => self.swap(scene, i, i + 1),
            _ => return Err("步骤已发生变化，请重新选择".into()),
        }
        Ok(())
    }
}
