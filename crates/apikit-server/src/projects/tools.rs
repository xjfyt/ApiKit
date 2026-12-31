//! These endpoints leave project content untouched. Commit the execution
//! audit record before doing any network I/O outside the transaction.
use super::*;
use apikit_core::{Request, codegen, curl, store};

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
        let project = Document::load(db, access, version)?.project;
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
    let models = with_access(state, user, id, Action::CheckEdit, move |db, access| {
        access.expect_version(input.version)?;
        let version = access.version;
        Ok(Document::load(db, access, version)?.project.models)
    })
    .await?;
    prepare(move || {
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
    let project = with_access(state, user, id, Action::Codegen, move |db, access| {
        if let Some(expected) = body.version {
            access.expect_version(expected)?;
        }
        let version = access.version;
        Ok(Document::load(db, access, version)?.project)
    })
    .await?;
    prepare(move || {
        // generate validates the client index, rejects attachments and uses
        // the shared redaction policy. It never reads local files.
        let snippet = codegen::generate(
            &codegen::public_request_with_models(&body.request, &project.models),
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
