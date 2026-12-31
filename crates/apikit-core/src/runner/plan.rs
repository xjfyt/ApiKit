//! Shared preflight for scenario previews, execution, and transport-specific limits.
use super::scenario_data;
use crate::{Project, Request, Scenario, StepOptions, Vars, store::PRIVATE};
use std::collections::HashMap;
use std::sync::LazyLock;

const MAX_STEPS: usize = 10_000;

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
    match options.op.as_str() {
        "" => return Ok(()),
        "eq" | "ne" | "contains" | "exists" | "missing" => {}
        _ => return Err("执行条件不受支持".into()),
    }
    let key = options.variable.trim();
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

    /// Compare the row's existing value before local step assignments. A missing
    /// key must not silently satisfy a negative comparison such as "not equal".
    pub(super) fn matches(&self, context: &Vars) -> bool {
        if self.op.is_empty() {
            return true;
        }
        let value = context.get(self.variable.trim());
        // An exported placeholder must not turn a negative comparison into
        // an instruction to send a request using an unavailable credential.
        if value.is_some_and(|v| v.contains(PRIVATE)) {
            return false;
        }
        match self.op.as_str() {
            "eq" => value == Some(&self.expected),
            "ne" => value.is_some_and(|v| v != &self.expected),
            "contains" => value.is_some_and(|v| v.contains(&self.expected)),
            "exists" => value.is_some(),
            "missing" => value.is_none(),
            _ => false,
        }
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
        if matches!(options.op.as_str(), "eq" | "ne" | "contains")
            && options.expected.contains(PRIVATE)
        {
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
