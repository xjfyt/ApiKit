//! Shared preflight for scenario previews, execution, and transport-specific limits.
use super::scenario_data;
use crate::{Project, Request, Scenario, StepOptions, Vars, store::PRIVATE};
use std::collections::HashMap;
use std::sync::LazyLock;

const MAX_STEPS: usize = 10_000;
const MAX_GROUPS: usize = 8;
const MAX_CONDITIONS: usize = 8;

/// Check the saved settings even when a step is disabled. A scene can be saved
/// while empty or entirely disabled, but cannot yield a passing run that way.
pub fn validate_options(scene: &Scenario) -> Result<(), String> {
    if scene.options.len() > scene.steps.len() {
        return Err("测试步骤与执行设置不匹配".into());
    }
    for (index, options) in scene.options.iter().enumerate() {
        validate_step(options).map_err(|reason| format!("第 {} 步 · {reason}", index + 1))?;
    }
    Ok(())
}

/// Field-level validation shared by editors and persisted scenario checks.
pub fn validate_step(options: &StepOptions) -> Result<(), String> {
    if options.repeat > 100 {
        return Err("最多重复 100 次".into());
    }
    if options.delay_ms > 60_000 {
        return Err("每次执行前最多等待 60,000 毫秒".into());
    }
    // Older runners reject the new operator even when their deserializer
    // ignores the group data. Never accept groups as an unconditional step.
    if options.op != "groups" {
        if !options.groups.is_empty() {
            return Err("条件组与执行模式不匹配".into());
        }
        if options.op.is_empty() {
            return Ok(());
        }
        return validate_condition(&options.variable, &options.op);
    }
    if !options.variable.is_empty() || !options.expected.is_empty() {
        return Err("条件组不能与单条条件混用".into());
    }
    if !(1..=MAX_GROUPS).contains(&options.groups.len()) {
        return Err(format!("请设置 1 至 {MAX_GROUPS} 个条件组"));
    }
    for (i, group) in options.groups.iter().enumerate() {
        if !(1..=MAX_CONDITIONS).contains(&group.len()) {
            return Err(format!(
                "第 {} 组需设置 1 至 {MAX_CONDITIONS} 条条件",
                i + 1
            ));
        }
        for (j, item) in group.iter().enumerate() {
            validate_condition(&item.variable, &item.op)
                .map_err(|why| format!("第 {} 组第 {} 条 · {why}", i + 1, j + 1))?;
        }
    }
    Ok(())
}

fn validate_condition(variable: &str, op: &str) -> Result<(), String> {
    if !matches!(op, "eq" | "ne" | "contains" | "exists" | "missing") {
        return Err("执行条件不受支持".into());
    }
    let key = variable.trim();
    if key.is_empty()
        || key.len() > 256
        || key.contains(['{', '}'])
        || key.contains(char::is_control)
    {
        return Err("条件变量名无效，请填写变量名，无需双花括号".into());
    }
    Ok(())
}

pub(super) fn steps(scene: &Scenario) -> impl Iterator<Item = (usize, &String, &StepOptions)> {
    static DEFAULT: LazyLock<StepOptions> = LazyLock::new(StepOptions::default);
    scene
        .steps
        .iter()
        .enumerate()
        .map(|(i, key)| (i, key, scene.options.get(i).unwrap_or(&DEFAULT)))
}

impl StepOptions {
    pub(super) fn iterations(&self) -> usize {
        self.repeat.max(1)
    }

    /// Inspect even inactive fields when filtering archives and drafts.
    pub(crate) fn operands_mut(&mut self) -> impl Iterator<Item = (&str, &mut String)> {
        std::iter::once((self.variable.as_str(), &mut self.expected)).chain(
            self.groups
                .iter_mut()
                .flatten()
                .map(|item| (item.variable.as_str(), &mut item.expected)),
        )
    }

    /// Check every literal before evaluating any alternative. A redacted
    /// comparison needs user input even if another branch might succeed.
    pub fn needs_private_value(&self) -> bool {
        let masked = |op: &str, expected: &str| {
            matches!(op, "eq" | "ne" | "contains") && expected.contains(PRIVATE)
        };
        masked(&self.op, &self.expected)
            || self
                .groups
                .iter()
                .flatten()
                .any(|item| masked(&item.op, &item.expected))
    }

    /// Decide once per row, before this step changes local assignments.
    pub(super) fn matches(&self, context: &Vars) -> bool {
        match self.op.as_str() {
            "" => self.groups.is_empty(),
            "groups" => self.groups.iter().any(|group| {
                !group.is_empty()
                    && group
                        .iter()
                        .all(|item| compare(context, &item.variable, &item.op, &item.expected))
            }),
            _ => compare(context, &self.variable, &self.op, &self.expected),
        }
    }
}

fn compare(context: &Vars, variable: &str, op: &str, expected: &str) -> bool {
    let value = context.get(variable.trim()).map(String::as_str);
    // Missing or redacted values cannot satisfy negative comparisons.
    if value.is_some_and(|v| v.contains(PRIVATE)) {
        return false;
    }
    match op {
        "eq" => value == Some(expected),
        "ne" => value.is_some_and(|v| v != expected),
        "contains" => value.is_some_and(|v| v.contains(expected)),
        "exists" => value.is_some(),
        "missing" => value.is_none(),
        _ => false,
    }
}

pub(super) struct Plan<'a> {
    pub data: &'a [Vars],
    pub count: usize,
    delay_ms: u64,
}

pub(super) fn preflight<'a>(project: &'a Project, scene: &'a Scenario) -> Result<Plan<'a>, String> {
    let data = scenario_data(project, scene)?;
    let rows = data.len().max(1);
    // Bound the number of logical entries even when every step is disabled.
    // Do not expand the scenario into a vector of repeated requests.
    if rows.saturating_mul(scene.steps.len()) > MAX_STEPS {
        return Err("一次运行最多执行 10,000 个步骤".into());
    }
    validate_options(scene)?;
    let mut count = 0;
    let mut delay_ms = 0;
    for (step, _, options) in steps(scene) {
        if options.disabled {
            continue;
        }
        if options.needs_private_value() {
            return Err(format!("第 {} 步的条件值已脱敏，请重新填写", step + 1));
        }
        let calls = options.iterations() * rows;
        count += calls;
        if count > MAX_STEPS {
            return Err("一次运行最多执行 10,000 个步骤（含数据行和重复次数）".into());
        }
        delay_ms += options.delay_ms * calls as u64;
    }
    Ok(Plan {
        data,
        count,
        delay_ms,
    })
}

/// Upper bound on requests across all rows. Count conditional steps because
/// earlier captures can determine their outcome only during execution.
pub fn planned_steps(project: &Project, scene: &Scenario) -> Result<usize, String> {
    Ok(preflight(project, scene)?.count)
}

/// Additional waits before each iteration, excluding request-level waits.
pub fn planned_delay_ms(project: &Project, scene: &Scenario) -> Result<u64, String> {
    Ok(preflight(project, scene)?.delay_ms)
}

/// Worst-case configured waits, including both the saved request's own wait
/// and the scenario-specific delay. Network time is not included.
pub fn planned_wait_ms(project: &Project, scene: &Scenario) -> Result<u64, String> {
    planned_wait_ms_with(project, scene, &super::requests_by_id(project))
}

pub(crate) fn planned_wait_ms_with(
    project: &Project,
    scene: &Scenario,
    requests: &HashMap<&str, &Request>,
) -> Result<u64, String> {
    let plan = preflight(project, scene)?;
    let rows = plan.data.len().max(1) as u64;
    let mut total = plan.delay_ms;
    for (_, key, options) in steps(scene) {
        if options.disabled {
            continue;
        }
        let req = requests.get(key.as_str()).ok_or("引用的接口已删除")?;
        total = req
            .wait_ms
            .checked_mul(rows * options.iterations() as u64)
            .and_then(|wait| total.checked_add(wait))
            .ok_or("场景等待时间过长")?;
    }
    Ok(total)
}
