//! Cloud projects have their own IDs. A desktop copy may have a different
//! embedded project.id, and that ID is never used for authorization or storage.
mod delta;
mod members;
#[cfg(test)]
mod tests;
mod tools;

use crate::{AppState, Error, Result, User, audit};
use apikit_core::{Project, cloud, id, now};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

const MAX_HISTORY: i64 = 100;
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Keep JSON, redaction and client generation off both the async runtime and
/// the shared SQLite lock. The limit also bounds simultaneous expanded copies.
async fn prepare<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    static SLOTS: Semaphore = Semaphore::const_new(4);
    let permit = SLOTS.try_acquire().map_err(|_| {
        Error::new(
            StatusCode::TOO_MANY_REQUESTS,
            "项目处理任务已满，请稍后重试",
        )
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        f()
    })
    .await
    .map_err(|_| Error::internal())?
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects", get(list).post(create))
        .route("/api/projects/{id}", get(current).put(update))
        .route("/api/projects/{id}/delta", get(delta::pull))
        .route("/api/projects/{id}/audit", get(audit_log))
        .route("/api/projects/{id}/members", get(members::list))
        .route(
            "/api/projects/{id}/members/{user_id}",
            put(members::upsert).delete(members::remove),
        )
        .route("/api/projects/{id}/versions", get(versions))
        .route("/api/projects/{id}/versions/{version}", get(historical))
        .route("/api/projects/{id}/execute", post(tools::execute))
        .route("/api/projects/{id}/codegen", post(tools::codegen))
        .route(
            "/api/projects/{id}/validate-schema",
            post(tools::validate_schema),
        )
        .route("/api/projects/{id}/import-curl", post(tools::import_curl))
}

pub(crate) fn init(conn: &Connection) -> rusqlite::Result<()> {
    // The deferred FK permits creating a project and its first revision in
    // the same transaction, while preventing a dangling head on commit.
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS projects (
            id TEXT PRIMARY KEY NOT NULL,
            version INTEGER NOT NULL CHECK (version >= 1),
            FOREIGN KEY (id, version) REFERENCES project_versions(project_id, version)
              DEFERRABLE INITIALLY DEFERRED
        );
        CREATE TABLE IF NOT EXISTS project_versions (
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            version INTEGER NOT NULL CHECK (version >= 1),
            name TEXT NOT NULL,
            document TEXT NOT NULL,
            author_id TEXT NOT NULL REFERENCES users(id),
            created_at INTEGER NOT NULL,
            PRIMARY KEY(project_id, version)
        );
        -- author_id and created_at come after a potentially multi-MiB
        -- document. Listing history should not traverse its overflow pages.
        CREATE INDEX IF NOT EXISTS project_version_headers
            ON project_versions(project_id, version, author_id, created_at);
        CREATE TABLE IF NOT EXISTS project_members (
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL REFERENCES users(id),
            role TEXT NOT NULL CHECK(role IN ('owner','maintainer','editor','runner','viewer')),
            PRIMARY KEY(project_id, user_id)
        );
        CREATE UNIQUE INDEX IF NOT EXISTS one_project_owner
            ON project_members(project_id) WHERE role='owner';
        CREATE INDEX IF NOT EXISTS projects_by_member ON project_members(user_id, role);
    ",
    )
}

pub(crate) fn manages_members(conn: &Connection, user_id: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM project_members WHERE user_id=? AND role IN ('owner','maintainer'))",
        [user_id],
        |r| r.get(0),
    )?)
}

enum Action {
    Read,
    Audit,
    Codegen,
    Execute,
    CheckEdit,
    Write,
    Manage,
}

struct Access {
    id: String,
    actor: String,
    role: String,
    version: i64,
}

impl Access {
    fn record(
        &self,
        db: &Connection,
        action: &'static str,
        target: Option<&str>,
        role: Option<&str>,
    ) -> Result<()> {
        audit::append(
            db,
            &self.id,
            &self.actor,
            action,
            target,
            Some(self.version),
            role,
        )
    }

    fn expect_version(&self, expected: i64) -> Result<()> {
        if self.version != expected {
            return Err(Error::new(
                StatusCode::CONFLICT,
                "云端项目已有更新，请重新拉取后核对差异",
            ));
        }
        Ok(())
    }
}

/// Read permissions and project data from the same SQLite snapshot. Acquire
/// the writer lock *before* checking the head and membership for all writes,
/// even when multiple server processes share this database.
async fn with_access<T: Send + 'static>(
    state: AppState,
    actor: User,
    id: String,
    action: Action,
    operation: impl FnOnce(&Connection, Access) -> Result<T> + Send + 'static,
) -> Result<T> {
    state
        .db(move |db| {
            let mode = match action {
                Action::Read | Action::CheckEdit | Action::Codegen | Action::Audit => {
                    TransactionBehavior::Deferred
                }
                Action::Write | Action::Manage | Action::Execute => TransactionBehavior::Immediate,
            };
            let tx = db.transaction_with_behavior(mode)?;
            let (role, version): (String, i64) = tx
                .query_row(
                    "SELECT m.role,p.version FROM projects p
                     JOIN project_members m ON p.id=m.project_id
                     JOIN users u ON m.user_id=u.id
                     WHERE p.id=? AND m.user_id=? AND NOT u.disabled",
                    params![id, actor.id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "项目不存在或无访问权限"))?;
            let permitted = match action {
                Action::Audit => role == "owner",
                Action::Manage => matches!(role.as_str(), "owner" | "maintainer"),
                Action::Write | Action::CheckEdit => {
                    matches!(role.as_str(), "owner" | "maintainer" | "editor")
                }
                Action::Codegen | Action::Execute => {
                    matches!(role.as_str(), "owner" | "maintainer" | "editor" | "runner")
                }
                Action::Read => matches!(
                    role.as_str(),
                    "owner" | "maintainer" | "editor" | "runner" | "viewer"
                ),
            };
            if !permitted {
                return Err(Error::forbidden());
            }
            let output = operation(
                &tx,
                Access {
                    id,
                    actor: actor.id,
                    role,
                    version,
                },
            )?;
            tx.commit()?;
            Ok(output)
        })
        .await
}

async fn list(State(state): State<AppState>, user: User) -> Result<Json<Value>> {
    state
        .db(move |db| {
            let mut stmt = db.prepare(
                "SELECT p.id,v.name,p.version,m.role FROM project_members m
                 JOIN projects p ON p.id=m.project_id JOIN users u ON u.id=m.user_id
                 JOIN project_versions v ON v.project_id=p.id AND v.version=p.version
                 WHERE m.user_id=? AND NOT u.disabled ORDER BY v.name COLLATE NOCASE,p.id",
            )?;
            let projects = stmt
                .query_map([user.id], |r| {
                    Ok(json!({
                        "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?,
                        "version": r.get::<_, i64>(2)?, "role": r.get::<_, String>(3)?,
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Json(json!({"projects":projects})))
        })
        .await
}

#[derive(Serialize)]
struct Document {
    id: String,
    name: String,
    version: i64,
    role: String,
    project: Project,
}

fn version_json(db: &Connection, access: &Access, version: i64) -> Result<String> {
    db.query_row(
        "SELECT document FROM project_versions WHERE project_id=? AND version=?",
        params![access.id, version],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "此项目版本不存在或已过期"))
}

/// Read the role, version and stored bytes atomically. Bound memory before
/// reading a document, then decode and encode on a worker without holding
/// SQLite or blocking the async runtime. Older snapshots retain Project's
/// default fields and unknown keys are never echoed to a client.
async fn read_document(
    state: AppState,
    user: User,
    id: String,
    requested: Option<i64>,
) -> Result<Response> {
    static READS: Semaphore = Semaphore::const_new(4);
    let permit = READS.acquire().await.map_err(|_| Error::internal())?;
    let (access, version, json) = with_access(state, user, id, Action::Read, move |db, access| {
        let version = requested.unwrap_or(access.version);
        let json = version_json(db, &access, version)?;
        Ok((access, version, json))
    })
    .await?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let project: Project = serde_json::from_str(&json)?;
        drop(json);
        Ok(Json(Document {
            id: access.id,
            name: project.name.clone(),
            version,
            role: access.role,
            project,
        })
        .into_response())
    })
    .await
    .map_err(|_| Error::internal())?
}

struct Snapshot {
    project: Project,
    json: String,
}

impl Snapshot {
    fn new(input: &Project) -> Result<Self> {
        let project = cloud::snapshot(input).map_err(|msg| Error::bad(&msg))?;
        if project.requests.len() != input.requests.len()
            || project.scenarios.len() != input.scenarios.len()
            || project.suites.len() != input.suites.len()
        {
            return Err(Error::bad(
                "项目包含本机、内网或无法共享的请求，请检查地址后再保存",
            ));
        }
        if project.name.chars().count() > 256 || project.name.chars().any(char::is_control) {
            return Err(Error::bad("项目名称最多 256 个字符，不能包含控制字符"));
        }
        let json = serde_json::to_string(&project)?;
        if json.len() > MAX_BYTES {
            return Err(Error::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "项目快照超过 8 MiB",
            ));
        }
        Ok(Self { project, json })
    }

    fn save(self, db: &Connection, access: Access) -> Result<Document> {
        let Self { project, json } = self;
        let action = if access.version == 1 {
            "project.create"
        } else {
            "project.update"
        };
        access.record(db, action, None, None)?;
        let Access {
            id,
            actor,
            role,
            version,
        } = access;
        db.execute(
            "INSERT INTO project_versions(project_id,version,name,document,author_id,created_at)
             VALUES (?,?,?,?,?,?)",
            params![id, version, project.name, json, actor, now()],
        )?;
        db.execute(
            "DELETE FROM project_versions WHERE project_id=? AND version<=?",
            params![id, version - MAX_HISTORY],
        )?;
        Ok(Document {
            id,
            name: project.name.clone(),
            version,
            role,
            project,
        })
    }
}

#[derive(Deserialize)]
struct Create {
    project: Project,
}

async fn create(
    State(state): State<AppState>,
    user: User,
    Json(body): Json<Create>,
) -> Result<Json<Document>> {
    let snapshot = prepare(move || Snapshot::new(&body.project)).await?;
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let id = id();
            tx.execute("INSERT INTO projects(id,version) VALUES (?,1)", [&id])?;
            let inserted = tx.execute(
                "INSERT INTO project_members(project_id,user_id,role)
                 SELECT ?,id,'owner' FROM users WHERE id=? AND NOT disabled",
                params![id, user.id],
            )?;
            if inserted != 1 {
                return Err(Error::unauthorized());
            }
            let access = Access {
                id,
                actor: user.id,
                role: "owner".into(),
                version: 1,
            };
            let doc = snapshot.save(&tx, access)?;
            tx.commit()?;
            Ok(Json(doc))
        })
        .await
}

#[derive(Deserialize)]
struct Update {
    version: i64,
    project: Project,
}

async fn update(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Json(body): Json<Update>,
) -> Result<Json<Document>> {
    // Refuse unauthorized or stale updates before doing expensive work. The
    // final transaction rechecks both after preparation, including races with
    // another process demoting a member or publishing a new version.
    with_access(
        state.clone(),
        user.clone(),
        id.clone(),
        Action::CheckEdit,
        move |_, access| access.expect_version(body.version),
    )
    .await?;
    let snapshot = prepare(move || Snapshot::new(&body.project)).await?;
    with_access(state, user, id, Action::Write, move |db, mut access| {
        access.expect_version(body.version)?;
        access.version = access.version.checked_add(1).ok_or_else(Error::internal)?;
        db.execute(
            "UPDATE projects SET version=? WHERE id=?",
            params![access.version, access.id],
        )?;
        snapshot.save(db, access).map(Json)
    })
    .await
}

async fn current(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
) -> Result<Response> {
    read_document(state, user, id, None).await
}

async fn audit_log(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Query(cursor): Query<audit::Cursor>,
) -> Result<Json<Value>> {
    with_access(state, user, id, Action::Audit, move |db, access| {
        audit::list(db, &access.id, cursor)
    })
    .await
}

async fn historical(
    State(state): State<AppState>,
    user: User,
    Path((id, version)): Path<(String, i64)>,
) -> Result<Response> {
    read_document(state, user, id, Some(version)).await
}

const LIST_VERSIONS: &str = "SELECT v.version,u.username,v.created_at FROM project_versions v
     JOIN users u ON v.author_id=u.id WHERE project_id=? ORDER BY version DESC";

async fn versions(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    with_access(state, user, id, Action::Read, |db, access| {
        let mut stmt = db.prepare(LIST_VERSIONS)?;
        let versions = stmt
            .query_map([access.id], |r| {
                Ok(json!({
                    "version": r.get::<_, i64>(0)?, "username": r.get::<_, String>(1)?,
                    "created_at": r.get::<_, i64>(2)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(json!({"versions":versions})))
    })
    .await
}
