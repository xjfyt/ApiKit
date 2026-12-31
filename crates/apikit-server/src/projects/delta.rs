//! A base version has meaning only within this project. Read both documents
//! and the membership from one SQLite snapshot, then release SQLite before
//! parsing and diffing either document.
use super::*;

#[derive(Deserialize)]
pub(super) struct Base {
    base: i64,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Pull {
    Full(Box<Document>),
    Changes {
        id: String,
        name: String,
        role: String,
        version: i64,
        base: i64,
        delta: Value,
    },
}

pub(super) async fn pull(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Query(Base { base }): Query<Base>,
) -> Result<Json<Pull>> {
    let (access, current, previous) =
        with_access(state, user, id, Action::Read, move |db, access| {
            if base == access.version {
                let current = version_json(db, &access, access.version)?;
                return Ok((access, current, None));
            }
            let (current, previous) = db.query_row(
                "SELECT h.document,b.document FROM project_versions h
                 LEFT JOIN project_versions b ON b.project_id=h.project_id AND b.version=?
                 WHERE h.project_id=? AND h.version=?",
                params![base, access.id, access.version],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )?;
            Ok((access, current, previous))
        })
        .await?;
    prepare(move || {
        let full_len = current.len();
        let project: Project = serde_json::from_str(&current)?;
        drop(current);
        let previous = previous.and_then(|raw| serde_json::from_str::<Project>(&raw).ok());
        let source = if base == access.version {
            Some(&project)
        } else {
            previous.as_ref()
        };
        if let Some(source) = source {
            let delta = cloud::delta::between(source, &project);
            if !delta.is_null() && serde_json::to_vec(&delta)?.len() < full_len {
                return Ok(Json(Pull::Changes {
                    id: access.id,
                    name: project.name,
                    role: access.role,
                    version: access.version,
                    base,
                    delta,
                }));
            }
        }
        Ok(Json(Pull::Full(Box::new(Document {
            id: access.id,
            name: project.name.clone(),
            role: access.role,
            version: access.version,
            project,
        }))))
    })
    .await
}
