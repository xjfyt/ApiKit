//! Outbound requests are separate from the control plane. Only the stored
//! project snapshot and the explicitly supplied request enter this module.
mod destinations;
mod request;
#[cfg(test)]
mod tests;

use apikit_core::{Project, Request, Response, Vars, http, runner};
use axum::http::StatusCode;
use destinations::Destinations;
use serde::Deserialize;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::{sync::Semaphore, time::timeout};
use tokio_util::sync::CancellationToken;

const MAX_STEPS: usize = 100;
const MAX_BYTES: usize = 1024 * 1024;
static SLOTS: Semaphore = Semaphore::const_new(8);

type Result<T> = std::result::Result<T, (StatusCode, String)>;

fn invalid(message: impl Into<String>) -> (StatusCode, String) {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn denied(message: String) -> (StatusCode, String) {
    (StatusCode::FORBIDDEN, message)
}

fn policy() -> Result<Destinations> {
    let value = std::env::var("APIKIT_ONLINE_ORIGINS").unwrap_or_default();
    Destinations::parse(&value).map_err(denied)
}

pub(crate) fn allowed_origins() -> Vec<String> {
    policy().map(|p| p.allowed_origins()).unwrap_or_default()
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Job {
    Request(Box<Request>),
    ScenarioId(String),
}

/// Called only after project membership and the optional version are checked.
pub(crate) async fn run(project: &Project, body: Value) -> Result<Value> {
    let _permit = SLOTS.try_acquire().map_err(|_| {
        (
            StatusCode::TOO_MANY_REQUESTS,
            "在线调试任务已满，请稍后再试".to_owned(),
        )
    })?;
    execute(&policy()?, project, body).await
}

async fn execute(policy: &Destinations, project: &Project, body: Value) -> Result<Value> {
    let job = serde_json::from_value::<Job>(body)
        .map_err(|_| invalid("请提供一个调试请求或一个场景 ID"))?;
    match job {
        Job::Request(req) => {
            request::validate_shape(&req).map_err(invalid)?;
            let vars = http::step_variables(&req, &project.values()).map_err(invalid)?;
            let mut response = request::send(policy, &req, &vars, &http::Jar::default()).await?;
            if response.error.is_empty() {
                response.checks = runner::evaluate(&response, &req.rules, &vars).0;
                if let Some(check) = apikit_core::contract::check(&req, &response, &project.models)
                {
                    response.checks.push(check);
                }
            }
            response_json(response)
        }
        Job::ScenarioId(id) => {
            let scene = project
                .scenarios
                .iter()
                .find(|s| s.id == id && !id.is_empty())
                .ok_or_else(|| invalid("未找到测试场景，请刷新项目"))?;
            let count = runner::planned_positions(project, scene).map_err(invalid)?;
            let calls = runner::planned_steps(project, scene).map_err(invalid)?;
            if !(1..=MAX_STEPS).contains(&count) || !(1..=MAX_STEPS).contains(&calls) {
                return Err(invalid(
                    "在线场景的步骤和预计请求均须在 1 至 100 之间（含数据行和重复次数）",
                ));
            }
            if runner::planned_wait_ms(project, scene).map_err(invalid)? >= 90_000 {
                return Err(invalid("在线场景的预设等待总计须少于 90 秒"));
            }
            // Bound inputs before the core runner evaluates step assignments.
            for req in project
                .requests
                .iter()
                .filter(|r| scene.steps.contains(&r.id))
            {
                request::validate_shape(req).map_err(invalid)?;
            }
            let report = timeout(
                Duration::from_secs(90),
                runner::run_with(
                    project,
                    scene,
                    &Vars::new(),
                    CancellationToken::new(),
                    policy,
                ),
            )
            .await
            .map_err(|_| {
                (
                    StatusCode::GATEWAY_TIMEOUT,
                    "场景超过 90 秒，已停止后续步骤。已发送的请求可能已生效".into(),
                )
            })?;
            serde_json::to_value(report).map_err(|_| invalid("无法生成场景报告"))
        }
    }
}

fn response_json(mut response: Response) -> Result<Value> {
    // The text preview is already decoded by core. Do not duplicate its content
    // as an array of JSON numbers or expose the ephemeral cookie jar.
    response.bytes.clear();
    for row in &mut response.headers {
        if row.secret {
            row.value = "••••••".into();
        }
    }
    let stream = std::mem::take(&mut response.stream);
    let mut value = serde_json::to_value(response).map_err(|_| invalid("无法显示响应"))?;
    value["stream"] = serde_json::to_value(stream).map_err(|_| invalid("无法显示事件流"))?;
    Ok(value)
}

impl runner::Transport for Destinations {
    async fn execute(
        &self,
        req: &Request,
        vars: &Vars,
        _cancel: CancellationToken,
        jar: Arc<http::Jar>,
    ) -> Response {
        // Core owns cancellation, row-scoped cookies, assertions and report redaction.
        request::send(self, req, vars, &jar)
            .await
            .unwrap_or_else(|(_, error)| Response {
                error,
                ..Default::default()
            })
    }
}
