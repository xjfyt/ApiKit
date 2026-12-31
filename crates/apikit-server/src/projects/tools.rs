//! These endpoints only read the project. Never hold a transaction across
//! network activity or run a user-supplied shell command.
use super::*;
use apikit_core::{Request, codegen, curl, store};

async fn load(state: AppState, user: User, id: String, expected: Option<i64>) -> Result<Project> {
    with_access(state, user, id, Action::CheckEdit, move |db, access| {
        if let Some(expected) = expected {
            access.expect_version(expected)?;
        }
        let version = access.version;
        Ok(Document::load(db, access, version)?.project)
    })
    .await
}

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
    let project = load(state, user, id, expected).await?;
    crate::execute::run(&project, body)
        .await
        .map(Json)
        .map_err(|(status, message)| Error::new(status, message))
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
    let project = load(state, user, id, body.version).await?;
    prepare(move || {
        // generate validates the client index, rejects attachments and uses
        // the shared redaction policy. It never reads local files.
        let snippet = codegen::generate(
            &codegen::public_request(&body.request),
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
