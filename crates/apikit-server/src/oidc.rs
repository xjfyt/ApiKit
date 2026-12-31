//! Connect browser authorization to the local account directory. No e-mail
//! linking, implicit admin roles or password fallbacks on federated accounts.
use crate::{AppState, Error, Result, User, auth, sso::Identity, users};
use axum::{
    Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use uuid::Uuid;

const BINDING: &str = "apikit_oidc";
pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/oidc/start", get(start))
        .route("/auth/oidc/callback", get(callback))
}

async fn start(State(state): State<AppState>) -> Result<Response> {
    if !state.sso.enabled() || state.db(|db| Ok(users::empty(db)?)).await? {
        return Err(Error::forbidden());
    }
    let (location, binding) = state
        .sso
        .start()
        .await
        .map_err(|e| Error::new(StatusCode::BAD_GATEWAY, e))?;
    let mut response = Redirect::to(&location).into_response();
    auth::set_cookie(&mut response, BINDING, &binding, 300, state.secure)?;
    Ok(response)
}

#[derive(Deserialize)]
struct Callback {
    #[serde(default)]
    state: String,
    #[serde(default)]
    code: String,
}

async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<Callback>,
) -> Result<Response> {
    let binding = auth::cookie(&headers, BINDING).unwrap_or_default();
    let mut response = finish(&state, binding, query).await.into_response();
    auth::set_cookie(&mut response, BINDING, "", 0, state.secure)?;
    Ok(response)
}

async fn finish(state: &AppState, binding: &str, query: Callback) -> Result<Response> {
    if binding.is_empty() || query.state.is_empty() {
        return Err(Error::unauthorized());
    }
    let identity = state
        .sso
        .callback(binding, &query.state, &query.code)
        .await
        .map_err(|e| Error::new(StatusCode::UNAUTHORIZED, e))?;
    let secure = state.secure;
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let user = provision(&tx, identity)?;
            let issued = auth::issue(&tx, &user, false, secure)?;
            tx.commit()?;
            let mut response = Redirect::to("/").into_response();
            response.headers_mut().append(
                header::SET_COOKIE,
                issued.headers()[header::SET_COOKIE].clone(),
            );
            Ok(response)
        })
        .await
}

fn provision(db: &Connection, identity: Identity) -> Result<User> {
    if users::empty(db)? {
        return Err(Error::forbidden());
    }
    if let Some(user) = db
        .query_row(
            "SELECT u.id,u.username,u.admin,u.disabled FROM users u
        JOIN identities i ON i.user_id=u.id WHERE i.issuer=? AND i.subject=?",
            params![identity.issuer, identity.subject],
            User::read,
        )
        .optional()?
    {
        if user.disabled {
            return Err(Error::forbidden());
        }
        return Ok(user);
    }
    let uid = Uuid::new_v4().to_string();
    let display = identity.email.as_deref().unwrap_or(&identity.name);
    let label: String = display
        .chars()
        .filter(|ch| !ch.is_control())
        .take(48)
        .collect();
    let username = format!("{} · {}", label.trim(), &uid[..8]);
    db.execute(
        "INSERT INTO users(id,username) VALUES(?,?)",
        params![uid, username],
    )?;
    db.execute(
        "INSERT INTO identities(issuer,subject,user_id) VALUES(?,?,?)",
        params![identity.issuer, identity.subject, uid],
    )?;
    Ok(User {
        id: uid,
        username,
        admin: false,
        disabled: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_issuer_and_subject_map_an_account() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::init(&mut db).unwrap();
        let identity = |issuer: &str, subject: &str| Identity {
            issuer: issuer.into(),
            subject: subject.into(),
            name: "local".into(),
            email: Some("local@example.invalid".into()),
        };
        assert!(provision(&db, identity("a", "u")).is_err());
        db.execute(
            "INSERT INTO users(id,username,admin) VALUES('local','local@example.invalid',1)",
            [],
        )
        .unwrap();
        let first = provision(&db, identity("a", "u")).unwrap();
        assert!(!first.admin);
        assert_ne!(first.id, "local");
        assert_eq!(first.id, provision(&db, identity("a", "u")).unwrap().id);
        assert_ne!(first.id, provision(&db, identity("b", "u")).unwrap().id);
        assert_ne!(first.id, provision(&db, identity("a", "v")).unwrap().id);
        db.execute("UPDATE users SET disabled=1 WHERE id=?", [first.id])
            .unwrap();
        assert!(provision(&db, identity("a", "u")).is_err());
    }
}
