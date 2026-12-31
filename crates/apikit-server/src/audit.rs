//! Audit entries contain only controlled event keys, local account IDs and
//! project metadata. An ID is scoped to one feed, so page gaps cannot reveal
//! activity on other projects. All appends share the caller's write transaction.
use crate::{Error, Result};
use axum::Json;
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const SITE: &str = ""; // Project IDs are non-empty server-generated UUIDs.
const RETAIN: i64 = 10_000;
const PAGE: usize = 50;

pub(super) fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS audit_events (
            scope TEXT NOT NULL,
            id INTEGER NOT NULL,
            created INTEGER NOT NULL,
            actor TEXT NOT NULL REFERENCES users(id),
            action TEXT NOT NULL,
            target TEXT REFERENCES users(id),
            version INTEGER,
            role TEXT,
            PRIMARY KEY(scope,id)
        ) WITHOUT ROWID;",
    )
}

pub(super) fn site(
    db: &Connection,
    actor: &str,
    action: &'static str,
    target: Option<&str>,
) -> Result<()> {
    append(db, SITE, actor, action, target, None, None)
}

pub(super) fn append(
    db: &Connection,
    scope: &str,
    actor: &str,
    action: &'static str,
    target: Option<&str>,
    version: Option<i64>,
    role: Option<&str>,
) -> Result<()> {
    debug_assert!(!db.is_autocommit());
    let id: i64 = db.query_row(
        "INSERT INTO audit_events(scope,id,created,actor,action,target,version,role)
         VALUES (?1, (SELECT COALESCE(MAX(id),0)+1 FROM audit_events WHERE scope=?1),
                 ?2,?3,?4,?5,?6,?7) RETURNING id",
        params![
            scope,
            apikit_core::now(),
            actor,
            action,
            target,
            version,
            role
        ],
        |row| row.get(0),
    )?;
    if id > RETAIN {
        db.execute(
            "DELETE FROM audit_events WHERE scope=? AND id<=?",
            params![scope, id - RETAIN],
        )?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct Cursor {
    pub(super) before: Option<i64>,
}

/// Read after checking privileges in the same transaction. Both the feed
/// selector and the actor identities come from the server, never a query.
pub(super) fn list(db: &Connection, scope: &str, cursor: Cursor) -> Result<Json<Value>> {
    let before = cursor.before.unwrap_or(i64::MAX);
    if before < 1 {
        return Err(Error::bad("审计记录游标无效"));
    }
    let mut stmt = db.prepare(
        "SELECT e.id,e.created,a.username,e.action,t.username,e.version,e.role
         FROM audit_events e JOIN users a ON a.id=e.actor
         LEFT JOIN users t ON t.id=e.target
         WHERE e.scope=? AND e.id<? ORDER BY e.id DESC LIMIT ?",
    )?;
    let mut events = stmt
        .query_map(params![scope, before, PAGE + 1], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "created": row.get::<_, i64>(1)?,
                "actor": row.get::<_, String>(2)?,
                "action": row.get::<_, String>(3)?,
                "target": row.get::<_, Option<String>>(4)?,
                "version": row.get::<_, Option<i64>>(5)?,
                "role": row.get::<_, Option<String>>(6)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next = if events.len() > PAGE {
        events.truncate(PAGE);
        events[PAGE - 1]["id"].as_i64()
    } else {
        None
    };
    Ok(Json(json!({"events":events, "next":next})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_and_cursors_are_independent_per_feed() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::init(&mut db).unwrap();
        let tx = db.transaction().unwrap();
        tx.execute("INSERT INTO users(id,username) VALUES ('a','Alice')", [])
            .unwrap();
        // Start just below the retention boundary without making 10k writes.
        site(&tx, "a", "account.bootstrap", None).unwrap();
        site(&tx, "a", "session.web", None).unwrap();
        tx.execute(
            "UPDATE audit_events SET id=? WHERE id=2",
            [RETAIN - PAGE as i64],
        )
        .unwrap();
        for _ in 0..=PAGE {
            site(&tx, "a", "session.web", None).unwrap();
        }
        append(&tx, "project", "a", "project.create", None, Some(1), None).unwrap();
        let first = list(&tx, SITE, Cursor { before: None }).unwrap().0;
        assert_eq!(first["events"].as_array().unwrap().len(), PAGE);
        assert_eq!(first["events"][0]["id"], RETAIN + 1);
        assert_eq!(first["next"], RETAIN - PAGE as i64 + 2);
        // Concurrent events must not shift an existing page cursor.
        site(&tx, "a", "session.desktop", None).unwrap();
        let older = list(
            &tx,
            SITE,
            Cursor {
                before: first["next"].as_i64(),
            },
        )
        .unwrap()
        .0;
        assert_eq!(older["events"].as_array().unwrap().len(), 2);
        assert!(older["next"].is_null());
        assert_eq!(older["events"][0]["id"], RETAIN - PAGE as i64 + 1);
        let project = list(&tx, "project", Cursor { before: None }).unwrap().0;
        assert_eq!(project["events"][0]["id"], 1);
        assert_eq!(project["events"][0]["actor"], "Alice");
        assert!(list(&tx, SITE, Cursor { before: Some(0) }).is_err());
        tx.rollback().unwrap();
        assert_eq!(
            list(&db, SITE, Cursor { before: None }).unwrap().0["events"],
            json!([])
        );
    }
}
