use crate::{AppState, Error, Result, audit, projects};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{path::Path, time::Duration};

const DB_ID: i64 = 0x41504B53; // APKS

/// The cloud server never opens a desktop workspace as its database, or handles
/// file names supplied by an HTTP client. Only initialize a new/empty file.
pub(super) fn open(path: &Path) -> std::result::Result<Connection, String> {
    if path == Path::new(":memory:") {
        let mut conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        init(&mut conn).map_err(|e| e.to_string())?;
        return Ok(conn);
    }
    let file = path.file_name().ok_or("请输入数据库文件名")?;
    // macOS temporary directories commonly contain a /var -> /private/var
    // symlink. Resolve only the trusted parent, not the database file itself.
    #[cfg(unix)]
    let path = {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        parent
            .canonicalize()
            .map_err(|e| format!("无法读取服务端数据库目录，{e}"))?
            .join(file)
    };
    #[cfg(not(unix))]
    let _ = file;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if let Err(err) = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            && err.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(format!("无法创建独立服务端数据库，{err}"));
        }
    }
    let flags = OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let mut conn = Connection::open_with_flags(path, flags)
        .map_err(|e| format!("无法打开服务端数据库，{e}"))?;
    init(&mut conn)
        .map_err(|e| format!("不能初始化服务端数据库，请使用独立空库或已有服务端数据。{e}"))?;
    Ok(conn)
}

pub(super) fn init(conn: &mut Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;")?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let db_id: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    match (db_id, version) {
        (DB_ID, 1 | 2) => (),
        (0, 0)
            if !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                r.get::<_, bool>(0)
            })? =>
        {
            tx.pragma_update(None, "application_id", DB_ID)?;
        }
        _ => return Err(rusqlite::Error::InvalidQuery),
    }
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS users (
          id TEXT PRIMARY KEY NOT NULL,
          username TEXT UNIQUE NOT NULL COLLATE NOCASE,
          password_hash TEXT,
          admin INTEGER NOT NULL DEFAULT 0,
          disabled INTEGER NOT NULL DEFAULT 0,
          failures INTEGER NOT NULL DEFAULT 0,
          retry_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS identities (
          issuer TEXT NOT NULL, subject TEXT NOT NULL,
          user_id TEXT NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
          PRIMARY KEY (issuer,subject)
        );
        CREATE TABLE IF NOT EXISTS sessions (
          hash BLOB PRIMARY KEY NOT NULL,
          user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          desktop INTEGER NOT NULL,
          expires INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS sessions_user ON sessions(user_id);
        CREATE INDEX IF NOT EXISTS sessions_expiration ON sessions(expires);
        CREATE TABLE IF NOT EXISTS pairs (
          hash BLOB PRIMARY KEY NOT NULL,
          session_hash BLOB NOT NULL UNIQUE REFERENCES sessions(hash) ON DELETE CASCADE,
          expires INTEGER NOT NULL
        );
    ",
    )?;
    if version == 1 {
        // SQLite cannot widen the existing role CHECK in place. Replace
        // only the membership table; keep the old rows until the copy has
        // succeeded, and commit the version change with the migration.
        tx.execute_batch(
            "ALTER TABLE project_members RENAME TO members_v1;
             DROP INDEX IF EXISTS one_project_owner;
             DROP INDEX IF EXISTS projects_by_member;",
        )?;
    }
    projects::init(&tx)?;
    if version == 1 {
        tx.execute_batch(
            "INSERT INTO project_members(project_id,user_id,role)
             SELECT project_id,user_id,role FROM members_v1;
             DROP TABLE members_v1;",
        )?;
    }
    audit::init(&tx)?;
    if version < 2 {
        tx.pragma_update(None, "user_version", 2)?;
    }
    tx.commit()
}

impl AppState {
    pub(crate) async fn db<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        // Waiting for this SQLite connection must not consume blocking-pool
        // threads, even when multiple clients submit snapshots at once.
        let mut conn = self.db.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || f(&mut conn))
            .await
            .map_err(|_| Error::internal())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_membership_constraints_migrate_without_changing_owners_or_history() {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "application_id", DB_ID).unwrap();
        db.execute_batch(
            "PRAGMA user_version=1;
             CREATE TABLE users(id TEXT PRIMARY KEY, username TEXT UNIQUE NOT NULL);
             INSERT INTO users VALUES('1','owner'),('2','editor'),('3','reader');
             CREATE TABLE project_members (
                project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                user_id TEXT NOT NULL REFERENCES users(id),
                role TEXT NOT NULL CHECK(role IN ('owner','editor','viewer')),
                PRIMARY KEY(project_id,user_id)
             );
             CREATE UNIQUE INDEX one_project_owner ON project_members(project_id) WHERE role='owner';
             CREATE INDEX projects_by_member ON project_members(user_id, role);"
        ).unwrap();
        projects::init(&db).unwrap();
        db.execute_batch(
            "BEGIN;
             INSERT INTO projects VALUES('sample',1);
             INSERT INTO project_versions VALUES('sample',1,'name','{}','1',100);
             INSERT INTO project_members VALUES('sample','1','owner'),('sample','2','editor'),('sample','3','viewer');
             COMMIT;"
        ).unwrap();
        init(&mut db).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM project_members", [], |r| r
                .get::<_, usize>(0))
                .unwrap(),
            3
        );
        assert_eq!(
            db.execute(
                "UPDATE project_members SET role='maintainer' WHERE role='editor'",
                []
            )
            .unwrap(),
            1
        );
        assert_eq!(
            db.execute(
                "UPDATE project_members SET role='runner' WHERE role='viewer'",
                []
            )
            .unwrap(),
            1
        );
        assert!(
            db.execute(
                "UPDATE project_members SET role='owner' WHERE user_id='2'",
                []
            )
            .is_err()
        );
        assert!(
            db.execute(
                "UPDATE project_members SET role='admin' WHERE user_id='2'",
                []
            )
            .is_err()
        );
        init(&mut db).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT document FROM project_versions WHERE project_id='sample' AND version=1",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "{}"
        );
        assert!(
            !db.prepare("PRAGMA foreign_key_check")
                .unwrap()
                .exists([])
                .unwrap()
        );
    }
}
