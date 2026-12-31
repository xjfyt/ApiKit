//! Scenario execution. Each invocation sees one immutable project snapshot.
//! Each row starts with fresh variables and a fresh cookie jar.
mod dataset;
mod rules;
#[cfg(test)]
mod tests;

pub use dataset::dataset;
pub use rules::evaluate;

use crate::{Check, Project, Report, Request, Scenario, StepResult, Vars, http, id, now, store};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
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

/// The desktop confirmation lists origins only. Captures cannot be predicted
/// before a run, so they shadow any stale environment values immediately.
pub fn destinations(project: &Project, scene: &Scenario) -> Result<BTreeSet<String>, String> {
    let data = scenario_data(project, scene)?;
    let base = project.values();
    let requests: HashMap<_, _> = project.requests.iter().map(|r| (&r.id, r)).collect();
    let mut hosts = BTreeSet::new();
    let mut remaining = 10_000;
    for row in 0..data.len().max(1) {
        let mut vars = base.clone();
        if let Some(values) = data.get(row) {
            vars.extend(values.clone());
        }
        for key in &scene.steps {
            if remaining == 0 {
                return Err("一次运行最多执行 10,000 个步骤".into());
            }
            remaining -= 1;
            let req = requests.get(key).ok_or("引用的接口已删除")?;
            let source = if req.pre.is_empty() {
                http::resolve_url(&req.url, &vars)
            } else {
                http::prepare(req, &vars).and_then(|v| http::resolve_url(&req.url, &v))
            };
            hosts.insert(source.map_or_else(
                |_| "动态或未解析地址".into(),
                |url| url.origin().ascii_serialization(),
            ));
            for rule in &req.rules {
                if rule.op == "capture" || !rule.capture.is_empty() {
                    vars.remove(rules::capture_name(rule));
                }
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

struct Desktop;

impl Transport for Desktop {
    async fn execute(
        &self,
        req: &Request,
        vars: &Vars,
        cancel: CancellationToken,
        jar: Arc<http::Jar>,
    ) -> crate::Response {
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
    run_with(project, scene, vars, cancel, &Desktop).await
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
    let mut report = Report {
        id: id(),
        name: scene.name.clone(),
        scene_id: scene.id.clone(),
        created: now(),
        ..Report::default()
    };
    let data = match scenario_data(project, scene) {
        Ok(rows) => rows,
        Err(error) => {
            report.steps.push(StepResult {
                state: "error".into(),
                error,
                ..Default::default()
            });
            return report;
        }
    };
    let rows = data.len().max(1);
    if scene.steps.is_empty() || rows.saturating_mul(scene.steps.len()) > 10_000 {
        report.steps.push(StepResult {
            state: "error".into(),
            error: if scene.steps.is_empty() {
                "请先添加测试步骤"
            } else {
                "一次运行最多执行 10,000 个步骤"
            }
            .into(),
            ..Default::default()
        });
        return report;
    }
    let requests: HashMap<_, _> = project.requests.iter().map(|r| (&r.id, r)).collect();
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
        let jar = Arc::new(http::Jar::default());
        let mut failed = None;
        for (step, key) in scene.steps.iter().enumerate() {
            let req = requests.get(key).copied();
            let mut result = StepResult {
                row,
                step,
                request_id: key.clone(),
                name: req.map_or_else(|| "未找到接口".into(), |r| r.name.clone()),
                ..StepResult::default()
            };
            if cancel.is_cancelled() {
                result.state = "cancelled".into();
            } else if let Some(idx) = failed {
                result.state = "skip".into();
                result.error = format!("第 {idx} 步未通过，本行已停止");
            } else if stopped {
                result.state = "skip".into();
                result.error = "前序数据行未通过，场景已停止".into();
            } else if let Some(req) = req {
                let execute = run_step(
                    transport,
                    req,
                    &context,
                    &secret_names,
                    jar.clone(),
                    cancel.clone(),
                    &mut result,
                );
                let captures = tokio::select! {
                    biased;
                    () = cancel.cancelled() => {
                        result.state = "cancelled".into();
                        Vars::new()
                    }
                    captures = execute => captures,
                };
                // A sensitive field may have a harmless-looking destination name.
                for rule in &req.rules {
                    let name = rules::capture_name(rule);
                    if captures.contains_key(name)
                        && store::sensitive(&rule.path)
                        && !secret_names.contains(&name)
                    {
                        secret_names.push(name);
                    }
                }
                context.extend(captures);
            } else {
                result.state = "error".into();
                result.error = "引用的接口不存在，请重新选择".into();
            }
            if matches!(result.state.as_str(), "error" | "fail") {
                failed = Some(step + 1);
                stopped = scene.stop_on_fail;
            }
            report.steps.push(result);
        }
    }
    report.passed = report.steps.iter().all(|s| s.state == "pass");
    report
}

// Move assignments into the step context once so the request and assertions
// observe identical values. This scope is discarded when the step completes.
async fn run_step(
    transport: &impl Transport,
    req: &Request,
    context: &Vars,
    secret_names: &[&str],
    jar: Arc<http::Jar>,
    cancel: CancellationToken,
    result: &mut StepResult,
) -> Vars {
    result.state = "error".into();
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
    let response = transport.execute(req, vars, cancel.clone(), jar).await;
    result.elapsed_ms = response.elapsed_ms;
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
    for name in secret_names {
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
