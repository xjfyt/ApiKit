//! These endpoints leave project content untouched. Commit the execution
//! audit record before doing any network I/O outside the transaction.
use super::*;
use apikit_core::{Environment, Request, codegen, curl, store};
use std::collections::BTreeMap;

pub(super) async fn execute(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Json(mut body): Json<Value>,
) -> Result<Json<Value>> {
    let expected = body
        .as_object_mut()
        .and_then(|obj| obj.remove("version"))
        .map(|v| v.as_i64().ok_or_else(|| Error::bad("项目版本无效")))
        .transpose()?;
    let (project, body) = with_access(state, user, id, Action::Execute, move |db, access| {
        if let Some(version) = expected {
            access.expect_version(version)?;
        }
        // A runner can select an existing definition only. Never merge a
        // caller's fields (even headers or variables) into a stored request.
        let (job, value) = body
            .as_object()
            .filter(|o| o.len() == 1)
            .and_then(|o| o.iter().next())
            .ok_or_else(|| Error::bad("请指定一个调试请求或场景"))?;
        let runner = access.role == "runner";
        if runner && !matches!(job.as_str(), "request_id" | "scenario_id") {
            return Err(Error::forbidden());
        }
        if (runner || job == "request_id") && expected.is_none() {
            return Err(Error::bad("请指定要执行的项目版本"));
        }
        let version = access.version;
        let event = match job.as_str() {
            "scenario_id" => "execute.scenario",
            "request" | "request_id" => "execute.request",
            _ => return Err(Error::bad("未知的执行类型")),
        };
        access.record(db, event, None, None)?;
        // Keep execution validation in this transaction: a missing request
        // or scenario must roll back the corresponding audit record.
        let project: Project = serde_json::from_str(&version_json(db, &access, version)?)?;
        let payload = match job.as_str() {
            "request_id" => {
                let request = project
                    .requests
                    .iter()
                    .find(|r| !r.id.is_empty() && Some(r.id.as_str()) == value.as_str())
                    .ok_or_else(|| Error::bad("接口不存在，请刷新项目"))?;
                json!({"request": request})
            }
            "scenario_id"
                if !project
                    .scenarios
                    .iter()
                    .any(|s| !s.id.is_empty() && Some(s.id.as_str()) == value.as_str()) =>
            {
                return Err(Error::bad("场景不存在，请刷新项目"));
            }
            _ => body,
        };
        Ok((project, payload))
    })
    .await?;
    crate::execute::run(&project, body)
        .await
        .map(Json)
        .map_err(|(status, message)| Error::new(status, message))
}

/// Both tools need models, and code generation uses only the active
/// environment. Skip requests, examples, test datasets and documents without
/// allocating a second working copy for them.
#[derive(Deserialize, Default)]
#[serde(default)]
struct EditorContext {
    models: BTreeMap<String, Value>,
    active_env: String,
    environments: Vec<Environment>,
}

impl EditorContext {
    fn parse(json: String) -> Result<Self> {
        Ok(serde_json::from_str(&json)?)
    }
}

async fn editor_json(
    state: AppState,
    user: User,
    id: String,
    action: Action,
    expected: Option<i64>,
) -> Result<String> {
    with_access(state, user, id, action, move |db, access| {
        if let Some(version) = expected {
            access.expect_version(version)?;
        }
        version_json(db, &access, access.version)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Example {
    version: i64,
    schema: String,
    body: String,
}

/// Validate an unsaved example against a consistent project revision. The
/// example is never sent to an upstream, persisted, or put into the audit log.
pub(super) async fn validate_schema(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Json(input): Json<Example>,
) -> Result<Json<Value>> {
    let json = editor_json(state, user, id, Action::CheckEdit, Some(input.version)).await?;
    prepare(move || {
        let models = EditorContext::parse(json)?.models;
        let verdict = apikit_core::contract::validate(&input.schema, &input.body, &models);
        Ok(Json(match verdict {
            Ok(()) => json!({"valid": true, "message": "示例符合结构"}),
            Err(reason) => json!({"valid": false, "message": reason}),
        }))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Generate {
    request: Request,
    index: u32,
    version: Option<i64>,
}

pub(super) async fn codegen(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Json(body): Json<Generate>,
) -> Result<Json<Value>> {
    let json = editor_json(state, user, id, Action::Codegen, body.version).await?;
    prepare(move || {
        let inputs = EditorContext::parse(json)?;
        let project = Project {
            active_env: inputs.active_env,
            environments: inputs.environments,
            ..Default::default()
        };
        // generate validates the client index, rejects attachments and uses
        // the shared redaction policy. It never reads local files.
        let snippet = codegen::generate(
            &codegen::public_request_with_models(&body.request, &inputs.models),
            &codegen::public_vars(&project),
            body.index as usize,
        )
        .map_err(|msg| Error::bad(&msg))?;
        Ok(Json(
            json!({"code":snippet.code,"warnings":snippet.warnings}),
        ))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Import {
    text: String,
}

pub(super) async fn import_curl(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Json(input): Json<Import>,
) -> Result<Json<Value>> {
    with_access(state, user, id, Action::CheckEdit, |_, _| Ok(())).await?;
    prepare(move || draft(&input.text)).await
}

pub(super) fn draft(text: &str) -> Result<Json<Value>> {
    if text.len() > 64 * 1024 {
        return Err(Error::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "cURL 命令超过 64 KiB",
        ));
    }
    let (mut request, mut warnings) =
        curl::parse_with_warnings(text).map_err(|msg| Error::bad(&msg))?;
    if request.body_kind == "binary" || request.form.iter().any(|row| row.file) {
        return Err(Error::bad("网页端不支持本地附件，请在桌面端导入"));
    }
    for row in request.headers.iter_mut().chain(&mut request.form) {
        row.secret |= row.key.eq_ignore_ascii_case("key");
    }
    // Validate even unsaved drafts with the same rules as published snapshots.
    let published = cloud::snapshot(&Project {
        id: apikit_core::id(),
        name: "cURL".to_string(),
        requests: vec![store::redact(&request)],
        ..Project::default()
    })
    .map_err(|msg| Error::bad(&msg))?;
    let safe = published
        .requests
        .first()
        .ok_or_else(|| Error::bad("请求无法导入云端"))?;
    if *safe != request {
        warnings.push("已按云端共享规则清理请求，请核对敏感字段。".to_string());
    }
    Ok(Json(json!({"request":safe,"warnings":warnings})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_projection_preserves_model_order_and_environment_defaults() {
        let empty = EditorContext::parse("{}".into()).unwrap();
        assert!(
            empty.models.is_empty() && empty.environments.is_empty() && empty.active_env.is_empty()
        );
        let source = json!({
            "active_env": "e",
            "environments": [{"id":"e","vars":[{"enabled":true,"key":"sku","value":"B12"}]}],
            "models": {"Item": {"properties":{"sku":{"type":"string"},"cost":{"type":"integer"}}}},
            "requests": [{"id":"a","name":"unrelated","body":"x".repeat(64 * 1024)}],
            "datasets": [{"id":"d","rows":[{"label":"unrelated"}]}]
        })
        .to_string();
        let full: Project = serde_json::from_str(&source).unwrap();
        let context = EditorContext::parse(source).unwrap();
        assert_eq!(context.environments, full.environments);
        assert_eq!(context.active_env, full.active_env);
        assert_eq!(
            serde_json::to_vec(&context.models).unwrap(),
            serde_json::to_vec(&full.models).unwrap()
        );
    }
}
