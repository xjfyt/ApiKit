//! Scenario execution. Each invocation sees one immutable project snapshot.
//! Each row starts with fresh variables and a fresh cookie jar.
#[cfg(test)]
mod branch_tests;
mod dataset;
mod plan;
mod rules;
#[cfg(test)]
mod tests;

pub use dataset::dataset;
pub(crate) use plan::planned_wait_ms_with;
pub use plan::{
    planned_delay_ms, planned_entries, planned_positions, planned_positions_for_rows,
    planned_steps, planned_wait_ms, validate_options, validate_step,
};
pub use rules::capture_name;
pub use rules::evaluate;

use crate::{Check, Project, Report, Request, Scenario, StepResult, Vars, http, id, now, store};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Look up the effective rows by stable ID. A missing or emptied shared dataset
/// must never turn into a request using only environment defaults.
pub fn scenario_data<'a>(project: &'a Project, scene: &'a Scenario) -> Result<&'a [Vars], String> {
    if scene.dataset_id.is_empty() {
        return Ok(&scene.data);
    }
    let mut matches = project.datasets.iter().filter(|v| v.id == scene.dataset_id);
    let dataset = matches.next().ok_or("引用的静态数据不存在，请重新选择")?;
    if matches.next().is_some() {
        return Err("静态数据标识重复，请检查项目".into());
    }
    if dataset.rows.is_empty() {
        return Err("静态数据为空，请先添加数据行".into());
    }
    Ok(&dataset.rows)
}

pub(crate) fn requests_by_id(project: &Project) -> HashMap<&str, &Request> {
    project
        .requests
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect()
}

/// Sentinel for previews which cannot establish an HTTP origin without a response.
pub const UNRESOLVED_ORIGIN: &str = "动态或未解析地址";

fn origin(req: &Request, vars: &Vars) -> String {
    let prepared;
    let vars = if req.pre.is_empty() {
        vars
    } else {
        let Ok(local) = http::prepare(req, vars) else {
            return UNRESOLVED_ORIGIN.into();
        };
        prepared = local;
        &prepared
    };
    let raw = req.url.trim();
    // A captured item ID in /items/{{id}} never changes the authority. Resolve
    // only through the first literal path separator if the full URL is not
    // known yet. Never replace missing host or port variables with a sentinel.
    let url = http::resolve_url(raw, vars).or_else(|error| {
        let prefix = if raw.starts_with('/') && !raw.starts_with("//") {
            "/"
        } else {
            let start = raw
                .split_once("://")
                .map_or(0, |(scheme, _)| scheme.len() + 3);
            let Some(end) = raw[start..].find(['/', '?', '#']) else {
                return Err(error);
            };
            &raw[..start + end + 1]
        };
        http::resolve_url(prefix, vars)
    });
    url.map_or_else(
        |_| UNRESOLVED_ORIGIN.into(),
        |url| url.origin().ascii_serialization(),
    )
}

/// The desktop confirmation includes potential conditional destinations but
/// excludes disabled steps. Captures are unknown until the request runs.
pub fn destinations(project: &Project, scene: &Scenario) -> Result<BTreeSet<String>, String> {
    let plan = plan::preflight(project, scene)?;
    if plan.count == 0 {
        return Ok(BTreeSet::new());
    }
    let data = plan.data;
    let base = project.values();
    let requests = requests_by_id(project);
    let mut hosts = BTreeSet::new();
    for row in 0..data.len().max(1) {
        let mut vars = base.clone();
        if let Some(values) = data.get(row) {
            vars.extend(values.clone());
        }
        for (_, key, options, _) in plan::steps(scene) {
            if options.disabled {
                continue;
            }
            let req = requests.get(key.as_str()).ok_or("引用的接口已删除")?;
            hosts.insert(origin(req, &vars));
            let mut changed = false;
            for rule in &req.rules {
                if rule.op == "capture" || !rule.capture.is_empty() {
                    changed |= vars.remove(capture_name(rule)).is_some();
                }
            }
            // A step can change its own next target by capturing a variable.
            if changed && options.iterations() > 1 {
                hosts.insert(origin(req, &vars));
            }
        }
    }
    Ok(hosts)
}

/// A transport receives variables after step assignments have been resolved.
/// Both clients share assertions and control flow but supply their own network
/// policy. Implementations are responsible for the request timeout and wait.
pub trait Transport: Sync {
    fn execute(
        &self,
        req: &Request,
        vars: &Vars,
        cancel: CancellationToken,
        jar: Arc<http::Jar>,
    ) -> impl Future<Output = crate::Response> + Send;
}

struct Desktop<'a>(Option<&'a BTreeSet<String>>);

impl Transport for Desktop<'_> {
    async fn execute(
        &self,
        req: &Request,
        vars: &Vars,
        cancel: CancellationToken,
        jar: Arc<http::Jar>,
    ) -> crate::Response {
        if let Some(allowed) = self.0
            && !http::resolve_url(&req.url, vars)
                .is_ok_and(|url| allowed.contains(&url.origin().ascii_serialization()))
        {
            return crate::Response {
                error: "定时请求目标与确认内容不一致".into(),
                ..Default::default()
            };
        }
        http::execute_prepared(req, vars, cancel, jar).await
    }
}

/// Run the saved requests in order. The optional overrides take precedence over
/// the active environment. A failed step skips dependent steps in that row,
/// and stop_on_fail also suppresses all remaining rows.
pub async fn run(
    project: &Project,
    scene: &Scenario,
    vars: &Vars,
    cancel: CancellationToken,
) -> Report {
    run_with(project, scene, vars, cancel, &Desktop(None)).await
}

/// Execute a scheduled scene from its frozen confirmation snapshot. Recheck
/// the effective origin after every capture and pre-request assignment.
pub async fn run_scheduled(
    project: &Project,
    scene: &Scenario,
    cancel: CancellationToken,
) -> Report {
    let allowed = destinations(project, scene).unwrap_or_default();
    let allowed = if allowed.contains(UNRESOLVED_ORIGIN) {
        BTreeSet::new()
    } else {
        allowed
    };
    run_with(
        project,
        scene,
        &Vars::new(),
        cancel,
        &Desktop(Some(&allowed)),
    )
    .await
}

/// Execute one scenario with the caller's transport. The transport cannot
/// change between steps or rows of the same run.
pub async fn run_with(
    project: &Project,
    scene: &Scenario,
    vars: &Vars,
    cancel: CancellationToken,
    transport: &impl Transport,
) -> Report {
    let started = std::time::Instant::now();
    let mut report = Report {
        id: id(),
        name: scene.name.clone(),
        scene_id: scene.id.clone(),
        created: now(),
        ..Report::default()
    };
    let data = match plan::preflight(project, scene) {
        Ok(plan) if !scene.steps.is_empty() => plan.data,
        result => {
            report.steps.push(StepResult {
                state: "error".into(),
                error: result.err().unwrap_or_else(|| "请先添加测试步骤".into()),
                ..Default::default()
            });
            return report;
        }
    };
    let rows = data.len().max(1);
    let requests = requests_by_id(project);
    let mut base = project.values();
    base.extend(vars.clone());
    let active_secrets: Vec<_> = project
        .environments
        .iter()
        .filter(|e| e.id == project.active_env)
        .flat_map(|e| e.vars.iter())
        .filter(|r| r.enabled && r.secret)
        .map(|r| r.key.as_str())
        .collect();
    let mut stopped = false;
    for row in 0..rows {
        let mut context = base.clone();
        let mut secret_names = active_secrets.clone();
        if let Some(values) = data.get(row) {
            context.extend(values.clone());
            secret_names.extend(
                values
                    .keys()
                    .filter(|name| store::sensitive(name))
                    .map(String::as_str),
            );
        }
        let mut current = ExecutionRow {
            project,
            vars: context,
            secret_names,
            jar: Arc::new(http::Jar::default()),
        };
        let mut failed = None;
        let mut take_else = false;
        for (step, key, options, cycle) in plan::steps(scene) {
            let req = requests.get(key.as_str()).copied();
            let entry = |iteration| StepResult {
                row,
                step,
                cycle,
                iteration,
                request_id: key.clone(),
                name: req.map_or_else(|| "未找到接口".into(), |r| r.name.clone()),
                ..StepResult::default()
            };
            // Only the very next position can consume a failed condition.
            // Do not re-evaluate after a capture, or treat a disabled IF,
            // a failed assertion or cancellation as permission to run ELSE.
            let preceding_if_was_false = std::mem::take(&mut take_else);
            let bypass = if cancel.is_cancelled() {
                Some(("cancelled", String::new()))
            } else if let Some(idx) = failed {
                Some(("skip", format!("第 {idx} 步未通过，本行已停止")))
            } else if stopped {
                Some(("skip", "前序数据行未通过，场景已停止".into()))
            } else if options.disabled {
                Some(("skip", "步骤已停用".into()))
            } else if options.op == "else" {
                (!preceding_if_was_false).then(|| ("skip", "未进入 ELSE 分支".into()))
            } else if !options.matches(&current.vars) {
                take_else = scene.options.get(step + 1).is_some_and(|o| o.op == "else")
                    && !options.masked_input(&current.vars);
                Some(("skip", "未满足执行条件".into()))
            } else {
                None
            };
            if let Some((state, error)) = bypass {
                report.steps.push(StepResult {
                    state: state.into(),
                    error,
                    ..entry(0)
                });
                continue;
            }
            for iteration in 0..options.iterations() {
                let mut result = entry(iteration);
                if let Some(req) = req {
                    current
                        .execute(transport, req, &cancel, options.delay_ms, &mut result)
                        .await;
                } else {
                    result.state = "error".into();
                    result.error = "引用的接口不存在，请重新选择".into();
                }
                let passed = result.state == "pass";
                if matches!(result.state.as_str(), "error" | "fail") {
                    failed = Some(step + 1);
                    stopped = scene.stop_on_fail;
                }
                report.steps.push(result);
                if !passed {
                    break;
                }
            }
        }
    }
    // Includes the waits actually taken, even when a run was interrupted.
    report.duration_us = Some(started.elapsed().as_micros() as u64);
    report.passed = report.steps.iter().any(|s| s.state == "pass")
        && report
            .steps
            .iter()
            .all(|s| matches!(s.state.as_str(), "pass" | "skip"));
    report
}

struct ExecutionRow<'a> {
    project: &'a Project,
    vars: Vars,
    secret_names: Vec<&'a str>,
    jar: Arc<http::Jar>,
}

impl<'a> ExecutionRow<'a> {
    async fn execute(
        &mut self,
        transport: &impl Transport,
        req: &'a Request,
        cancel: &CancellationToken,
        delay_ms: u64,
        result: &mut StepResult,
    ) {
        let execute = async {
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            run_step(transport, req, self, cancel.clone(), result).await
        };
        let captures = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                result.state = "cancelled".into();
                return;
            }
            captures = execute => captures,
        };
        // A sensitive field may have a harmless-looking destination name.
        for rule in &req.rules {
            let name = capture_name(rule);
            if captures.contains_key(name)
                && store::sensitive(&rule.path)
                && !self.secret_names.contains(&name)
            {
                self.secret_names.push(name);
            }
        }
        self.vars.extend(captures);
    }
}

// Move assignments into the step context once so the request and assertions
// observe identical values. This scope is discarded when the step completes.
async fn run_step(
    transport: &impl Transport,
    req: &Request,
    row: &ExecutionRow<'_>,
    cancel: CancellationToken,
    result: &mut StepResult,
) -> Vars {
    result.state = "error".into();
    let context = &row.vars;
    let assignments;
    let vars = if req.pre.is_empty() {
        context
    } else {
        match http::prepare(req, context) {
            Ok(v) => {
                assignments = v;
                &assignments
            }
            Err(error) => {
                result.error = error;
                return Vars::new();
            }
        }
    };
    // Validate assertion inputs before performing a potentially non-idempotent request.
    for rule in &req.rules {
        if !matches!(rule.op.as_str(), "exists" | "capture")
            && rule.expected.contains("{{")
            && let Err(error) = http::resolve(&rule.expected, vars)
        {
            result.error = error;
            return Vars::new();
        }
    }
    let response = transport
        .execute(req, vars, cancel.clone(), row.jar.clone())
        .await;
    result.elapsed_ms = response.elapsed_ms;
    result.elapsed_us = response.elapsed_us;
    result.status = response.status;
    if cancel.is_cancelled() {
        result.state = "cancelled".into();
        return Vars::new();
    }
    if !response.error.is_empty() || response.truncated {
        result.error = if response.error.is_empty() {
            "响应过大，无法完整校验".into()
        } else {
            response.error
        };
        return Vars::new();
    }
    let mut secrets = Vec::new();
    let credentials = http::resolve(&req.auth_value, vars).unwrap_or_default();
    secrets.push(credentials.as_str());
    for name in &row.secret_names {
        if let Some(value) = vars.get(*name) {
            secrets.push(value.as_str());
        }
    }
    let mut resolved = Vec::new();
    for field in req
        .headers
        .iter()
        .chain(&req.form)
        .filter(|f| f.secret || store::sensitive(&f.key))
        .chain(&req.cookies)
    {
        if field.value.contains("{{") {
            if let Ok(value) = http::resolve(&field.value, vars) {
                resolved.push(value);
            }
        } else {
            secrets.push(field.value.as_str());
        }
    }
    secrets.extend(resolved.iter().map(String::as_str));
    for row in req.pre.iter().filter(|r| r.secret && r.enabled) {
        if let Some(value) = vars.get(row.key.trim()) {
            secrets.push(value.as_str());
        }
    }
    let (mut checks, captures) = rules::evaluate_private(&response, &req.rules, vars, &secrets);
    if let Some(check) = crate::contract::check(req, &response, &row.project.models) {
        checks.push(check);
    }
    if !req
        .rules
        .iter()
        .any(|r| r.source == "status" && r.op != "capture" && r.op != "exists")
    {
        checks.insert(
            0,
            Check {
                label: "状态码".into(),
                passed: (200..300).contains(&response.status),
                actual: response.status.to_string(),
                expected: "2xx".into(),
            },
        );
    }
    result.checks = checks;
    if result.checks.iter().all(|check| check.passed) {
        result.state = "pass".into();
        captures
    } else {
        result.state = "fail".into();
        Vars::new()
    }
}
