//! Scenario execution. Each invocation sees one immutable project snapshot.
//! Each row starts with fresh variables and a fresh cookie jar.
mod dataset;
mod rules;
#[cfg(test)]
mod tests;

pub use dataset::dataset;
pub use rules::evaluate;

use crate::{Check, Project, Report, Request, Scenario, StepResult, Vars, http, id, now, store};
use std::collections::HashMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Run the saved requests in order. The optional overrides take precedence over
/// the active environment. A failed step skips dependent steps in that row,
/// and stop_on_fail also suppresses all remaining rows.
pub async fn run(
    project: &Project,
    scene: &Scenario,
    vars: &Vars,
    cancel: CancellationToken,
) -> Report {
    let mut report = Report {
        id: id(),
        name: scene.name.clone(),
        created: now(),
        ..Report::default()
    };
    let rows = scene.data.len().max(1);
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
        if let Some(values) = scene.data.get(row) {
            context.extend(values.clone());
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
    let response = http::execute_prepared(req, vars, cancel.clone(), jar).await;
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
