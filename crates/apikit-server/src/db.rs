use crate::{AppState, Error, Result, projects};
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
        (DB_ID, 1) => (),
        (0, 0)
            if !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                r.get::<_, bool>(0)
            })? =>
        {
            tx.pragma_update(None, "application_id", DB_ID)?;
            tx.pragma_update(None, "user_version", 1)?;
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
    projects::init(&tx)?;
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
