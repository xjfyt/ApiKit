use super::*;

pub(super) async fn list(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    with_access(state, user, id, Action::Read, |db, access| {
        let mut stmt = db.prepare(
            "SELECT u.id,u.username,m.role,u.disabled FROM project_members m
             JOIN users u ON m.user_id=u.id WHERE m.project_id=?
             ORDER BY m.role='owner' DESC, u.username",
        )?;
        let members = stmt
            .query_map([access.id], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?, "username": r.get::<_, String>(1)?,
                    "role": r.get::<_, String>(2)?, "disabled": r.get::<_, bool>(3)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(json!({"members":members})))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Membership {
    role: String,
}

pub(super) async fn upsert(
    State(state): State<AppState>,
    user: User,
    Path((id, target)): Path<(String, String)>,
    Json(body): Json<Membership>,
) -> Result<Json<Value>> {
    with_access(state, user, id, Action::Manage, move |db, access| {
        if !matches!(body.role.as_str(), "editor" | "viewer") {
            return Err(Error::bad("成员角色必须是 editor 或 viewer"));
        }
        if access.actor == target {
            return Err(Error::forbidden());
        }
        let changed = db.execute(
            "INSERT INTO project_members(project_id,user_id,role)
             SELECT ?,id,? FROM users WHERE id=? AND NOT disabled
             ON CONFLICT(project_id,user_id) DO UPDATE SET role=excluded.role WHERE role!='owner'",
            params![access.id, body.role, target],
        )?;
        if changed == 0 {
            return Err(Error::new(StatusCode::NOT_FOUND, "用户不存在或已停用"));
        }
        Ok(Json(json!({"ok":true})))
    })
    .await
}

pub(super) async fn remove(
    State(state): State<AppState>,
    user: User,
    Path((id, target)): Path<(String, String)>,
) -> Result<Json<Value>> {
    with_access(state, user, id, Action::Manage, move |db, access| {
        if access.actor == target {
            return Err(Error::forbidden());
        }
        if db.execute(
            "DELETE FROM project_members WHERE project_id=? AND user_id=? AND role!='owner'",
            params![access.id, target],
        )? == 0
        {
            return Err(Error::new(StatusCode::NOT_FOUND, "项目成员不存在"));
        }
        Ok(Json(json!({"ok":true})))
    })
    .await
}
