//! Single-file, local-only projects. Each persisted document is a filtered copy.
//! Callers retain their live credentials. A stale save never recreates a missing
//! project, overwrites a concurrent edit or advances the in-memory revision.

use crate::{History, Project, Request, Response, now};
use directories::ProjectDirs;
use rusqlite::{Connection, Row as SqlRow, TransactionBehavior, params, params_from_iter};
use serde::de::DeserializeOwned;
use std::{fs, path::Path, time::Duration};

mod privacy;
mod summary;
pub(crate) use privacy::redact_for_code;
pub use privacy::{PRIVATE, has_private, redact, redact_with_models, sanitized, sensitive};
pub use summary::ProjectSummary;

#[cfg(test)]
mod tests;

const VERSION: i64 = 1;
const MAX_AGE: u64 = 30 * 24 * 60 * 60;
const MAX_HISTORY: usize = 1_000;
const MAX_REPORTS: usize = 100;

fn database() -> Result<Database, String> {
    let dir = match std::env::var_os("APIKIT_HOME") {
        Some(v) if v.is_empty() => return Err("APIKIT_HOME 不能为空".into()),
        Some(v) => v.into(),
        None => ProjectDirs::from("dev", "ApiKit", "ApiKit")
            .ok_or("找不到本地应用目录")?
            .data_local_dir()
            .to_owned(),
    };
    Database::open(&dir)
}

fn db_error(e: rusqlite::Error) -> String {
    format!("ApiKit 本地数据库操作失败：{e}")
}

struct Database(Connection);

fn decode<T: DeserializeOwned>(
    row: &SqlRow<'_>,
    identity: impl FnOnce(&T) -> (&str, u64),
) -> Result<T, String> {
    let text = |column| {
        row.get_ref(column)
            .map_err(db_error)?
            .as_str()
            .map_err(|_| "项目数据不是有效文本".to_string())
    };
    let value = serde_json::from_str(text(2)?).map_err(|e| {
        format!(
            "项目记录损坏（第 {} 行，第 {} 列），已保留原记录",
            e.line(),
            e.column()
        )
    })?;
    let (id, revision) = identity(&value);
    if id != text(0)? || revision != row.get::<_, u64>(1).map_err(db_error)? {
        return Err("项目标识或版本不一致，已保留原记录".into());
    }
    Ok(value)
}

fn project_row(row: &SqlRow<'_>, cutoff: u64) -> Result<Project, String> {
    let mut p = decode(row, |p: &Project| (&p.id, p.revision))?;
    p.history.retain(|item| item.created >= cutoff);
    Ok(p)
}

impl Database {
    fn open(dir: &Path) -> Result<Self, String> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(dir)
            .map_err(|e| format!("无法创建 ApiKit 数据目录：{e}"))?;
        let mut db = Self(Connection::open(dir.join("apikit.sqlite3")).map_err(db_error)?);
        db.0.busy_timeout(Duration::from_secs(3))
            .map_err(db_error)?;
        db.0.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;")
            .map_err(db_error)?;
        let version = Self::version(&db.0)?;
        if version == 0 {
            // Recheck behind the lock in case another process initialized first.
            let tx =
                db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(db_error)?;
            if Self::version(&tx)? == 0 {
                let tables: i64 = tx
                    .query_row(
                        "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(db_error)?;
                if tables != 0 {
                    return Err("未识别的数据库，已保留原文件".into());
                }
                tx.execute_batch(
                    "CREATE TABLE projects(
                        id TEXT NOT NULL PRIMARY KEY,
                        revision INTEGER NOT NULL CHECK (revision > 0),
                        document TEXT NOT NULL
                     ) STRICT;
                     CREATE TABLE session(
                        singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
                        document TEXT NOT NULL
                     ) STRICT;
                     PRAGMA user_version = 1;",
                )
                .map_err(db_error)?;
            }
            tx.commit().map_err(db_error)?;
        }
        Ok(db)
    }

    fn version(db: &Connection) -> Result<i64, String> {
        let v: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db_error)?;
        if !(0..=VERSION).contains(&v) {
            return Err(format!(
                "不支持的数据库版本 {v}，请升级 ApiKit。原文件未改动"
            ));
        }
        Ok(v)
    }

    fn read_rows(
        &self,
        id: Option<&str>,
        mut visit: impl FnMut(&SqlRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        // Keep the primary-key lookup separate. An optional predicate such as
        // (?1 IS NULL OR id=?1) also scans unrelated projects on scoped reads.
        let sql = match id {
            Some(_) => "SELECT id, revision, document FROM projects WHERE id=?1",
            None => "SELECT id, revision, document FROM projects ORDER BY rowid",
        };
        let mut stmt = self.0.prepare(sql).map_err(db_error)?;
        let mut rows = stmt.query(params_from_iter(id)).map_err(db_error)?;
        while let Some(row) = rows.next().map_err(db_error)? {
            visit(row)?;
        }
        Ok(())
    }

    fn projects(&self) -> Result<Vec<Project>, String> {
        let mut projects = Vec::new();
        let cutoff = now().saturating_sub(MAX_AGE);
        self.read_rows(None, |row| {
            projects.push(project_row(row, cutoff)?);
            Ok(())
        })?;
        Ok(projects)
    }

    fn load_project(&self, id: &str) -> Result<Option<Project>, String> {
        let mut project = None;
        self.read_rows(Some(id), |row| {
            project = Some(project_row(row, now().saturating_sub(MAX_AGE))?);
            Ok(())
        })?;
        Ok(project)
    }

    fn project_summaries(&self, id: Option<&str>) -> Result<Vec<ProjectSummary>, String> {
        let mut summaries = Vec::new();
        self.read_rows(id, |row| {
            summaries.push(summary::read(row)?);
            Ok(())
        })?;
        Ok(summaries)
    }

    fn save(&mut self, p: &mut Project) -> Result<bool, String> {
        if p.id.trim().is_empty() {
            return Err("请先为项目分配唯一标识".into());
        }
        let next = p
            .revision
            .checked_add(1)
            .filter(|v| *v <= i64::MAX as u64)
            .ok_or("项目版本号超出范围")?;
        // Prepare before acquiring the writer lock. No unredacted document even
        // momentarily reaches SQLite's pages, journal or temporary tables.
        let (mut snapshot, private) = privacy::local_copy(p);
        snapshot.revision = next;
        let json = serde_json::to_string(&snapshot).map_err(|_| "无法编码本地项目")?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_error)?;
        let changed = if p.revision == 0 {
            tx.execute(
                "INSERT INTO projects(id, revision, document) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO NOTHING",
                params![p.id, next, json],
            )
        } else {
            tx.execute(
                "UPDATE projects SET revision=?2, document=?3 WHERE id=?1 AND revision=?4",
                params![p.id, next, json, p.revision],
            )
        }
        .map_err(db_error)?;
        if changed != 1 {
            return Err("项目版本冲突，请重新载入或另存副本。未覆盖其他窗口的修改".into());
        }
        tx.commit().map_err(db_error)?;
        p.revision = next;
        Ok(private)
    }

    fn session(&self) -> Result<String, String> {
        self.0
            .query_row(
                "SELECT COALESCE((SELECT document FROM session WHERE singleton=1), '{}')",
                [],
                |r| r.get(0),
            )
            .map_err(db_error)
    }

    fn save_session(&self, json: &str) -> Result<(), String> {
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|_| "会话状态不是有效 JSON")?;
        if !privacy::session_is_safe(&value) {
            return Err("会话中含未脱敏的输入，原会话未更改".into());
        }
        self.0
            .execute(
                "INSERT INTO session(singleton,document) VALUES(1,?1)
             ON CONFLICT(singleton) DO UPDATE SET document=excluded.document",
                [json],
            )
            .map_err(db_error)?;
        Ok(())
    }
}

/// Returns projects in their original creation order. A new database starts empty.
pub fn load() -> Result<Vec<Project>, String> {
    database()?.projects()
}

/// Fetch one saved project by primary key. Missing IDs never fall back to another project.
pub fn load_project(id: &str) -> Result<Option<Project>, String> {
    database()?.load_project(id)
}

/// Read the saved project index in creation order, optionally scoped to one ID.
pub fn project_summaries(id: Option<&str>) -> Result<Vec<ProjectSummary>, String> {
    database()?.project_summaries(id)
}

/// Save only if the caller still holds the current revision. Zero means create.
pub fn save(p: &mut Project) -> Result<(), String> {
    save_with_feedback(p).map(|_| ())
}

/// As [save], returning whether there are session-only inputs. This avoids a
/// separate scan and copy of a large project just to display a save warning.
pub fn save_with_feedback(p: &mut Project) -> Result<bool, String> {
    database()?.save(p)
}

/// Returns `{}` until the first session save.
pub fn load_session() -> Result<String, String> {
    database()?.session()
}

/// Store only non-sensitive UI state. Call [redact] on any request drafts first.
pub fn save_session(json: &str) -> Result<(), String> {
    database()?.save_session(json)
}

/// A replayable, unexpanded draft; never records the response body or headers.
pub fn history(req: &Request, resp: &Response) -> History {
    history_with_models(req, resp, &Default::default())
}

/// Filter the body using project schemas before discarding design metadata.
pub fn history_with_models(
    req: &Request,
    resp: &Response,
    models: &std::collections::BTreeMap<String, serde_json::Value>,
) -> History {
    History {
        created: now(),
        request: privacy::history_request(req, models),
        status: resp.status,
        elapsed_ms: resp.elapsed_ms,
        size: resp.size,
        error: privacy::summary(&resp.error),
    }
}
