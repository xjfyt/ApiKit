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

// Older servers require "role" and ignore extra fields. Giving create-only
// requests their own key makes those servers reject them instead of upserting.
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Membership {
    Add { create_role: String },
    Upsert { role: String },
}

/// Check the target under the same immediate transaction as the change.
/// Maintainers cannot change one another, even by overwriting via upsert.
fn changeable_role(db: &Connection, access: &Access, target: &str) -> Result<Option<String>> {
    let role = db
        .query_row(
            "SELECT role FROM project_members WHERE project_id=? AND user_id=?",
            params![access.id, target],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    if access.actor == target
        || role.as_deref() == Some("owner")
        || (access.role != "owner" && role.as_deref() == Some("maintainer"))
    {
        return Err(Error::forbidden());
    }
    Ok(role)
}

pub(super) async fn upsert(
    State(state): State<AppState>,
    user: User,
    Path((id, target)): Path<(String, String)>,
    Json(body): Json<Membership>,
) -> Result<Json<Value>> {
    with_access(state, user, id, Action::Manage, move |db, access| {
        let (role, create_only) = match body {
            Membership::Add { create_role } => (create_role, true),
            Membership::Upsert { role } => (role, false),
        };
        if !matches!(role.as_str(), "maintainer" | "editor" | "runner" | "viewer") {
            return Err(Error::bad("请选择维护者、编辑者、执行者或只读成员"));
        }
        if role == "maintainer" && access.role != "owner" {
            return Err(Error::forbidden());
        }
        let before = changeable_role(db, &access, &target)?;
        if create_only && before.is_some() {
            return Err(Error::new(
                StatusCode::CONFLICT,
                "已是项目成员，原角色保持不变",
            ));
        }
        let changed = db.execute(
            "INSERT INTO project_members(project_id,user_id,role)
             SELECT ?,id,? FROM users WHERE id=? AND NOT disabled
             ON CONFLICT(project_id,user_id) DO UPDATE SET role=excluded.role WHERE role!='owner'",
            params![access.id, role, target],
        )?;
        if changed == 0 {
            return Err(Error::new(StatusCode::NOT_FOUND, "用户不存在或已停用"));
        }
        if before.as_ref() != Some(&role) {
            let action = if before.is_some() {
                "member.role"
            } else {
                "member.add"
            };
            access.record(db, action, Some(&target), Some(&role))?;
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
        let before = changeable_role(db, &access, &target)?
            .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "项目成员不存在"))?;
        db.execute(
            "DELETE FROM project_members WHERE project_id=? AND user_id=? AND role!='owner'",
            params![access.id, target],
        )?;
        access.record(db, "member.remove", Some(&target), Some(&before))?;
        Ok(Json(json!({"ok":true})))
    })
    .await
}
