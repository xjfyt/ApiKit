use crate::{AppState, Error, Result, User, audit};
use apikit_core::now;
use axum::{
    Extension, Json, Router,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::{RngCore, rngs::OsRng};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const SESSION_COOKIE: &str = "apikit_session";
const BROWSER_SECONDS: u64 = 12 * 3600;
const DESKTOP_SECONDS: u64 = 30 * 86400;
const PAIR_SECONDS: u64 = 300;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/me", get(me))
        .route("/api/logout", post(logout))
        .route("/api/pair", post(pair))
}

#[derive(Clone)]
struct Session {
    user: User,
    hash: [u8; 32],
    desktop: bool,
    csrf: String,
}

pub(super) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut matching = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .filter(|(key, _)| *key == name);
    let (_, value) = matching.next()?;
    matching.next().is_none().then_some(value)
}

pub(super) fn set_cookie(
    response: &mut Response,
    name: &str,
    value: &str,
    ttl: u64,
    secure: bool,
) -> Result<()> {
    let suffix = if secure { "; Secure" } else { "" };
    let text = format!("{name}={value}; Path=/; Max-Age={ttl}; HttpOnly; SameSite=Lax{suffix}");
    let value = HeaderValue::from_str(&text).map_err(|_| Error::internal())?;
    response.headers_mut().append(header::SET_COOKIE, value);
    Ok(())
}

pub(super) fn desktop(headers: &HeaderMap) -> bool {
    headers
        .get("x-apikit-client")
        .is_some_and(|v| v == "desktop")
        || headers.contains_key(header::AUTHORIZATION)
}

fn digest(value: &str) -> [u8; 32] {
    Sha256::digest(value.as_bytes()).into()
}

fn random_value(bytes: usize) -> Result<String> {
    let mut random = vec![0u8; bytes];
    OsRng
        .try_fill_bytes(&mut random)
        .map_err(|_| Error::internal())?;
    Ok(URL_SAFE_NO_PAD.encode(random))
}

fn csrf(token: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&format!("csrf:{token}")))
}

/// Applied only to authenticated routes. Never accept a cookie as bearer
/// credentials, or let a browser script opt out of same-origin protection.
pub(super) async fn require_session(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response> {
    let headers = request.headers();
    let desktop = desktop(headers);
    let token = if desktop {
        headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
    } else {
        cookie(headers, SESSION_COOKIE)
    }
    .ok_or_else(Error::unauthorized)?;
    let hash = digest(token);
    let csrf = csrf(token);
    let user = state
        .db(move |db| {
            db.query_row(
                "SELECT u.id, u.username, u.admin, u.disabled FROM users u
            JOIN sessions s ON s.user_id=u.id
             WHERE s.hash=? AND s.desktop=? AND s.expires>? AND NOT u.disabled",
                params![hash, desktop, now()],
                User::read,
            )
            .optional()?
            .ok_or_else(Error::unauthorized)
        })
        .await?;
    if !desktop
        && !matches!(request.method(), &Method::GET | &Method::HEAD)
        && !headers
            .get("x-csrf-token")
            .is_some_and(|v| v.as_bytes() == csrf.as_bytes())
    {
        return Err(Error::forbidden());
    }
    request.extensions_mut().insert(user.clone());
    request.extensions_mut().insert(Session {
        user,
        hash,
        desktop,
        csrf,
    });
    Ok(next.run(request).await)
}

/// Call inside the same transaction as provisioning/verifying the user.
pub(super) fn issue(db: &Connection, user: &User, desktop: bool, secure: bool) -> Result<Response> {
    if user.disabled {
        return Err(Error::unauthorized());
    }
    let token = random_value(32)?;
    let ttl = if desktop {
        DESKTOP_SECONDS
    } else {
        BROWSER_SECONDS
    };
    let current = now();
    db.execute("DELETE FROM sessions WHERE expires<=?", [current])?;
    db.execute("DELETE FROM pairs WHERE expires<=?", [current])?;
    db.execute(
        "INSERT INTO sessions(hash,user_id,desktop,expires) VALUES (?,?,?,?)",
        params![digest(&token), user.id, desktop, current + ttl],
    )?;
    let action = if desktop {
        "session.desktop"
    } else {
        "session.web"
    };
    audit::site(db, &user.id, action, None)?;
    if desktop {
        return Ok(Json(json!({"user":user,"token":token})).into_response());
    }
    let mut response = Json(json!({"user":user,"csrf":csrf(&token)})).into_response();
    set_cookie(&mut response, SESSION_COOKIE, &token, ttl, secure)?;
    Ok(response)
}

async fn me(Extension(session): Extension<Session>) -> Json<Value> {
    Json(
        json!({"user":session.user, "csrf":session.csrf, "allowed_origins":crate::execute::allowed_origins()}),
    )
}

async fn logout(
    State(state): State<AppState>,
    Extension(session): Extension<Session>,
) -> Result<Response> {
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if tx.execute("DELETE FROM sessions WHERE hash=?", [session.hash])? == 1 {
                audit::site(&tx, &session.user.id, "session.logout", None)?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    let mut response = Json(json!({"ok":true})).into_response();
    if !session.desktop {
        set_cookie(&mut response, SESSION_COOKIE, "", 0, state.secure)?;
    }
    Ok(response)
}

async fn pair(
    State(state): State<AppState>,
    Extension(session): Extension<Session>,
) -> Result<Json<Value>> {
    if session.desktop {
        return Err(Error::forbidden());
    }
    let code = random_value(18)?;
    let hash = digest(&code);
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let issued = now();
            let count = tx.execute(
                "INSERT OR REPLACE INTO pairs(hash,session_hash,expires)
                 SELECT ?,hash,? FROM sessions WHERE hash=? AND expires>? AND NOT desktop",
                params![hash, issued + PAIR_SECONDS, session.hash, issued],
            )?;
            if count != 1 {
                return Err(Error::unauthorized());
            }
            audit::site(&tx, &session.user.id, "pair.create", None)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({"code":code,"expires_in":PAIR_SECONDS})))
}

#[derive(Deserialize)]
pub(super) struct Exchange {
    code: String,
}

pub(super) async fn exchange(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Exchange>,
) -> Result<Response> {
    if !headers
        .get("x-apikit-client")
        .is_some_and(|v| v == "desktop")
    {
        return Err(Error::forbidden());
    }
    let hash = digest(input.code.trim());
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let user = tx
                .query_row(
                    "SELECT u.id,u.username,u.admin,u.disabled FROM pairs p
            JOIN sessions s ON p.session_hash=s.hash JOIN users u ON s.user_id=u.id
            WHERE p.hash=?1 AND p.expires>?2 AND s.expires>?2 AND NOT s.desktop AND NOT u.disabled",
                    params![hash, now()],
                    User::read,
                )
                .optional()?
                .ok_or_else(Error::unauthorized)?;
            tx.execute("DELETE FROM pairs WHERE hash=?", [hash])?;
            audit::site(&tx, &user.id, "pair.exchange", None)?;
            let response = issue(&tx, &user, true, state.secure)?;
            tx.commit()?;
            Ok(response)
        })
        .await
}
