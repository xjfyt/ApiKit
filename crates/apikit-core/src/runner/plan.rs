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
    // Loops are disjoint spans of existing request positions. A branch pair
    // must stay together so an ELSE never consumes a previous cycle's IF.
    let mut loop_end = 0;
    for (index, options) in scene.options.iter().enumerate() {
        validate_step(options).map_err(|reason| format!("第 {} 步 · {reason}", index + 1))?;
        if options.op == "else" {
            if index == 0 || matches!(scene.options[index - 1].op.as_str(), "" | "else") {
                return Err(format!("第 {} 步的 ELSE 必须紧跟有条件的步骤", index + 1));
            }
            if index == loop_end {
                return Err(format!("第 {} 步的 ELSE 不能跨越循环边界", index + 1));
            }
        }
        if options.loop_steps > 0 {
            if index < loop_end {
                return Err(format!("第 {} 步的循环与前一个循环重叠", index + 1));
            }
            if options.loop_steps > scene.steps.len() - index {
                return Err(format!("第 {} 步的循环超出场景范围", index + 1));
            }
            loop_end = index + options.loop_steps;
        }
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
    if !matches!(
        (options.loop_steps, options.loop_count),
        (0, 0) | (1..=MAX_STEPS, 2..=100)
    ) {
        return Err("循环应包含至少 1 步，轮数应为 2 至 100".into());
    }
    if options.op == "else" {
        if !options.variable.is_empty()
            || !options.expected.is_empty()
            || !options.groups.is_empty()
        {
            return Err("ELSE 不能设置额外条件".into());
        }
        if options.loop_steps > 0 {
            return Err("请从 ELSE 对应的条件步骤或更早的步骤开始循环".into());
        }
        return Ok(());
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

/// Traverse only validated plans. The preview, waits and runner follow the
/// exact same order. No copies of requests, variables or options per cycle.
pub(super) fn steps(
    scene: &Scenario,
) -> impl Iterator<Item = (usize, &String, &StepOptions, usize)> {
    static DEFAULT: LazyLock<StepOptions> = LazyLock::new(StepOptions::default);
    let mut next = 0;
    std::iter::from_fn(move || {
        if next >= scene.steps.len() {
            return None;
        }
        let first = next;
        let start = scene.options.get(first).unwrap_or(&DEFAULT);
        next += start.loop_steps.max(1);
        Some((first..next, start.loop_count))
    })
    .flat_map(move |(span, count)| {
        // Zero denotes a position outside a loop. Loop cycles start at one.
        (usize::from(count > 0)..=count).flat_map(move |cycle| {
            span.clone().map(move |i| {
                (
                    i,
                    &scene.steps[i],
                    scene.options.get(i).unwrap_or(&DEFAULT),
                    cycle,
                )
            })
        })
    })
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

    /// A hidden value fails the IF test, but does not authorize an ELSE.
    pub(super) fn masked_input(&self, context: &Vars) -> bool {
        let hidden = |key: &str| context.get(key.trim()).is_some_and(|v| v.contains(PRIVATE));
        if self.op == "groups" {
            self.groups.iter().flatten().any(|c| hidden(&c.variable))
        } else {
            hidden(&self.variable)
        }
    }

    /// Decide once per visit, before this step changes local assignments.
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
    entries: usize,
    delay_ms: u64,
}

/// Number of visits to request positions, including every disabled or
/// conditional step in each cycle, before individual request repetitions.
pub fn planned_positions_for_rows(scene: &Scenario, rows: usize) -> Result<usize, String> {
    let rows = rows.max(1);
    if rows.saturating_mul(scene.steps.len()) > MAX_STEPS {
        return Err("一次运行最多执行 10,000 个步骤".into());
    }
    validate_options(scene)?;
    let per_row = scene.options.iter().fold(scene.steps.len(), |count, opt| {
        count.saturating_add(
            opt.loop_steps
                .saturating_mul(opt.loop_count.saturating_sub(1)),
        )
    });
    let positions = per_row.saturating_mul(rows);
    if positions > MAX_STEPS {
        return Err("一次运行最多访问 10,000 个步骤位置（含数据行和循环）".into());
    }
    Ok(positions)
}

pub fn planned_positions(project: &Project, scene: &Scenario) -> Result<usize, String> {
    planned_positions_for_rows(scene, scenario_data(project, scene)?.len())
}

pub(super) fn preflight<'a>(project: &'a Project, scene: &'a Scenario) -> Result<Plan<'a>, String> {
    let data = scenario_data(project, scene)?;
    let rows = data.len().max(1);
    // A skipped position still occupies one report entry. Budget repeats on
    // top of the base positions so a mixed plan cannot exceed the run cap.
    let mut entries = planned_positions_for_rows(scene, rows)?;
    let mut count = 0;
    let mut delay_ms = 0;
    for (step, _, options, _) in steps(scene) {
        if options.disabled {
            continue;
        }
        if options.needs_private_value() {
            return Err(format!("第 {} 步的条件值已脱敏，请重新填写", step + 1));
        }
        let calls = options.iterations() * rows;
        count += calls;
        entries += calls - rows;
        if entries > MAX_STEPS {
            return Err("一次运行最多执行 10,000 个步骤（含数据行、循环、停用和重复次数）".into());
        }
        delay_ms += options.delay_ms * calls as u64;
    }
    Ok(Plan {
        data,
        count,
        entries,
        delay_ms,
    })
}

/// Upper bound on requests across all rows. Count conditional steps because
/// earlier captures can determine their outcome only during execution.
pub fn planned_steps(project: &Project, scene: &Scenario) -> Result<usize, String> {
    Ok(preflight(project, scene)?.count)
}

/// Upper bound on report entries. Each disabled position still produces one
/// entry, whereas enabled positions can produce one per configured repetition.
pub fn planned_entries(project: &Project, scene: &Scenario) -> Result<usize, String> {
    Ok(preflight(project, scene)?.entries)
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
    for (_, key, options, _) in steps(scene) {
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
