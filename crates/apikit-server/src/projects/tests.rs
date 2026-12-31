use super::*;

#[test]
fn legacy_history_listing_uses_only_indexed_metadata_after_upgrade() {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::init(&mut db).unwrap();
    db.execute_batch(
        "DROP INDEX project_version_headers;
         INSERT INTO users(id,username) VALUES ('author','Alice');
         BEGIN;
         INSERT INTO projects(id,version) VALUES ('a',2),('b',1);
         INSERT INTO project_versions VALUES
          ('a',1,'a1','{}','author',10),
          ('b',1,'b1','{}','author',20),
          ('a',2,'a2','{}','author',30);
         COMMIT;",
    )
    .unwrap();
    crate::db::init(&mut db).unwrap();
    let details = db
        .prepare(&format!("EXPLAIN QUERY PLAN {LIST_VERSIONS}"))
        .unwrap()
        .query_map(["a"], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(
        details
            .iter()
            .any(|s| s.contains("COVERING INDEX project_version_headers")),
        "{details:?}"
    );
    assert!(
        details.iter().all(|s| !s.contains("TEMP B-TREE")),
        "{details:?}"
    );
    let entries = db
        .prepare(LIST_VERSIONS)
        .unwrap()
        .query_map(["a"], |row| {
            Ok((
                row.get::<_, u64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, u64>(2)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(entries, [(2, "Alice".into(), 30), (1, "Alice".into(), 10)]);
}

/// Testing the persistence boundary directly avoids issuing 100 HTTP requests.
#[test]
fn history_is_bounded_and_cannot_lose_its_current_revision() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE users (id TEXT PRIMARY KEY);
         INSERT INTO users(id) VALUES ('alice');",
    )
    .unwrap();
    init(&db).unwrap();
    audit::init(&db).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute("INSERT INTO projects(id,version) VALUES ('demo',1)", [])
        .unwrap();
    for version in 1..=MAX_HISTORY + 1 {
        let access = Access {
            id: "demo".into(),
            actor: "alice".into(),
            role: "owner".into(),
            version,
        };
        tx.execute("UPDATE projects SET version=? WHERE id='demo'", [version])
            .unwrap();
        Snapshot::new(&Project {
            name: format!("项目 {version}"),
            ..Project::default()
        })
        .unwrap()
        .save(&tx, access)
        .unwrap();
    }
    tx.commit().unwrap();
    let bounds: (i64, i64, i64) = db
        .query_row(
            "SELECT COUNT(*),MIN(version),MAX(version) FROM project_versions",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(bounds, (MAX_HISTORY, 2, MAX_HISTORY + 1));
    assert!(
        db.execute("DELETE FROM project_versions WHERE version=?", [bounds.2])
            .is_err()
    );
}

#[test]
fn imported_curl_is_a_public_draft_without_attachments() {
    let draft = tools::draft(
        "curl 'https://shop.example.invalid/search?token=demo-private&q=visible' \
         -H 'Authorization: Bearer demo-private' -H 'Key: demo-private' -b 'sid=demo-private'",
    )
    .unwrap()
    .0;
    assert!(!draft.to_string().contains("demo-private"));
    assert!(
        draft["request"]["url"]
            .as_str()
            .unwrap()
            .contains("q=visible")
    );
    assert!(!draft["warnings"].as_array().unwrap().is_empty());
    for command in [
        "curl http://localhost:4000/",
        "curl -F 'upload=@/tmp/demo.txt' https://example.invalid/",
        "curl --data-binary '@/tmp/demo.txt' https://example.invalid/",
    ] {
        assert!(tools::draft(command).is_err());
    }
}
