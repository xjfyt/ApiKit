use crate::{AppState, Error, Result, audit, auth, projects};
use apikit_core::{id, now};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State},
    http::{HeaderMap, StatusCode, request::Parts},
    response::Response,
    routing::{get, post, put},
};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) fn public() -> Router<AppState> {
    Router::new()
        .route("/api/status", get(status))
        .route("/api/bootstrap", post(bootstrap))
        .route("/api/login", post(login))
        .route("/api/pair/exchange", post(auth::exchange))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/users", get(list).post(create))
        .route("/api/users/{user_id}", put(update))
        .route("/api/admin/audit", get(audit_log))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

#[derive(Clone, Serialize)]
pub(crate) struct User {
    pub(crate) id: String,
    pub(crate) username: String,
    pub(crate) admin: bool,
    pub(crate) disabled: bool,
}

impl User {
    pub(super) fn read(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            username: r.get(1)?,
            admin: r.get(2)?,
            disabled: r.get(3)?,
        })
    }

    fn require_admin(&self) -> Result<()> {
        if self.admin && !self.disabled {
            Ok(())
        } else {
            Err(Error::forbidden())
        }
    }
}

impl FromRequestParts<AppState> for User {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self> {
        parts
            .extensions
            .get()
            .cloned()
            .ok_or_else(Error::unauthorized)
    }
}

fn by_id(db: &Connection, user_id: &str) -> Result<User> {
    db.query_row(
        "SELECT id,username,admin,disabled FROM users WHERE id=?",
        [user_id],
        User::read,
    )
    .optional()?
    .ok_or_else(|| Error::new(StatusCode::NOT_FOUND, "用户不存在"))
}

pub(super) fn empty(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("SELECT NOT EXISTS(SELECT 1 FROM users)", [], |r| r.get(0))
}

async fn status(State(state): State<AppState>) -> Result<Json<Value>> {
    let bootstrap = state.db(|db| Ok(empty(db)?)).await?;
    Ok(Json(
        json!({"bootstrap":bootstrap,"sso":state.sso.enabled()&&!bootstrap}),
    ))
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
    #[serde(default)]
    admin: bool,
}

#[derive(Deserialize)]
struct Update {
    admin: Option<bool>,
    disabled: Option<bool>,
    password: Option<String>,
}

fn username(name: &str) -> Result<String> {
    let name = name.trim();
    if !(1..=64).contains(&name.chars().count()) || name.chars().any(char::is_control) {
        return Err(Error::bad("用户名须为 1 至 64 个字符，不能包含控制字符"));
    }
    Ok(name.to_string())
}

fn credentials_error() -> Error {
    Error::new(StatusCode::UNAUTHORIZED, "账号或密码不正确，或账号已停用")
}

fn throttled() -> Error {
    Error::new(StatusCode::TOO_MANY_REQUESTS, "登录尝试过多，请稍后重试")
}

impl AppState {
    // Keep Argon2 off the asynchronous executor and outside the SQLite lock.
    async fn password_job<T: Send + 'static>(
        &self,
        password: String,
        job: impl FnOnce(&str) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        if !(8..=256).contains(&password.len()) || password.trim().is_empty() {
            return Err(Error::bad("密码长度须为 8 至 256 字节且不能全为空白"));
        }
        let permit = self
            .password_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| throttled())?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            job(&password)
        })
        .await
        .map_err(|_| Error::internal())?
    }
}

fn password_hash(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|v| v.to_string())
        .map_err(|_| Error::internal())
}

fn insert(db: &Connection, name: String, hash: String, admin: bool) -> Result<User> {
    let user = User {
        id: id(),
        username: name,
        admin,
        disabled: false,
    };
    let changed = db.execute(
        "INSERT INTO users(id,username,password_hash,admin) VALUES(?,?,?,?)
         ON CONFLICT(username) DO NOTHING",
        params![user.id, user.username, hash, user.admin],
    )?;
    if changed == 0 {
        return Err(Error::new(StatusCode::CONFLICT, "用户名已存在"));
    }
    Ok(user)
}

async fn bootstrap(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Credentials>,
) -> Result<Response> {
    let name = username(&input.username)?;
    let desktop = auth::desktop(&headers);
    if state.secure {
        return Err(Error::forbidden());
    }
    let initialized = || Error::new(StatusCode::CONFLICT, "管理员已创建，请改用登录");
    if !state.db(|db| Ok(empty(db)?)).await? {
        return Err(initialized());
    }
    let hash = state.password_job(input.password, password_hash).await?;
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if !empty(&tx)? {
                return Err(initialized());
            }
            let user = insert(&tx, name, hash, true)?;
            audit::site(&tx, &user.id, "account.bootstrap", None)?;
            let response = auth::issue(&tx, &user, desktop, false)?;
            tx.commit()?;
            Ok(response)
        })
        .await
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Credentials>,
) -> Result<Response> {
    let name = username(&input.username)?;
    let desktop = auth::desktop(&headers);
    let account = state
        .db(move |db| {
            Ok(db
                .query_row(
                    "SELECT id,password_hash,retry_at FROM users
                     WHERE username=? AND NOT disabled AND password_hash IS NOT NULL",
                    [name],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, u64>(2)?,
                        ))
                    },
                )
                .optional()?)
        })
        .await?;
    if account.as_ref().is_some_and(|(_, _, retry)| *retry > now()) {
        return Err(throttled());
    }
    let (uid, hash, valid) = state
        .password_job(input.password, move |password| {
            let Some((uid, hash, _)) = account else {
                // Run the same memory-hard work for an unknown password account.
                password_hash(password)?;
                return Err(credentials_error());
            };
            let parsed = PasswordHash::new(&hash).map_err(|_| Error::internal())?;
            let valid = Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok();
            Ok((uid, hash, valid))
        })
        .await?;
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            // A simultaneous password reset or disable must invalidate an in-flight login.
            let user = tx
                .query_row(
                    "SELECT id,username,admin,disabled FROM users
                     WHERE id=? AND password_hash=? AND NOT disabled AND retry_at<=?",
                    params![uid, hash, now()],
                    User::read,
                )
                .optional()?
                .ok_or_else(credentials_error)?;
            if !valid {
                tx.execute(
                    "UPDATE users SET retry_at=CASE WHEN failures>=4 THEN ? ELSE 0 END,
                     failures=(failures+1)%5 WHERE id=?",
                    params![now() + 60, uid],
                )?;
                tx.commit()?;
                return Err(credentials_error());
            }
            tx.execute("UPDATE users SET failures=0,retry_at=0 WHERE id=?", [uid])?;
            let response = auth::issue(&tx, &user, desktop, state.secure)?;
            tx.commit()?;
            Ok(response)
        })
        .await
}

async fn audit_log(
    State(state): State<AppState>,
    user: User,
    Query(cursor): Query<audit::Cursor>,
) -> Result<Json<Value>> {
    user.require_admin()?;
    state
        .db(move |db| {
            let tx = db.transaction()?;
            by_id(&tx, &user.id)?.require_admin()?;
            let page = audit::list(&tx, audit::SITE, cursor)?;
            tx.commit()?;
            Ok(page)
        })
        .await
}

async fn list(State(state): State<AppState>, user: User) -> Result<Json<Value>> {
    state
        .db(move |db| {
            let tx = db.transaction()?;
            let current = by_id(&tx, &user.id)?;
            if current.disabled || !(current.admin || projects::manages_members(&tx, &current.id)?)
            {
                return Err(Error::forbidden());
            }
            let users = tx
                .prepare(
                    "SELECT id,username,admin,disabled,password_hash IS NULL
                     FROM users ORDER BY username",
                )?
                .query_map([], |row| {
                    let mut record = json!(User::read(row)?);
                    record["sso"] = json!(row.get::<_, bool>(4)?);
                    Ok(record)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            tx.commit()?;
            Ok(Json(json!({"users":users})))
        })
        .await
}

async fn create(
    State(state): State<AppState>,
    user: User,
    Json(input): Json<Credentials>,
) -> Result<Json<Value>> {
    user.require_admin()?;
    let name = username(&input.username)?;
    let hash = state.password_job(input.password, password_hash).await?;
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            by_id(&tx, &user.id)?.require_admin()?;
            let created = insert(&tx, name, hash, input.admin)?;
            audit::site(&tx, &user.id, "account.create", Some(&created.id))?;
            if created.admin {
                audit::site(&tx, &user.id, "account.promote", Some(&created.id))?;
            }
            tx.commit()?;
            Ok(Json(json!({"user":created})))
        })
        .await
}

async fn update(
    State(state): State<AppState>,
    user: User,
    Path(uid): Path<String>,
    Json(input): Json<Update>,
) -> Result<Json<Value>> {
    user.require_admin()?;
    if user.id == uid && (input.disabled == Some(true) || input.admin == Some(false)) {
        return Err(Error::bad("不能停用自己的账号或移除自己的管理员权限"));
    }
    let hash = match input.password {
        Some(password) => Some(state.password_job(password, password_hash).await?),
        None => None,
    };
    state
        .db(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            by_id(&tx, &user.id)?.require_admin()?;
            let target = by_id(&tx, &uid)?;
            if let Some(hash) = &hash {
                let changed = tx.execute(
                    "UPDATE users SET password_hash=?,failures=0,retry_at=0
                     WHERE id=? AND password_hash IS NOT NULL",
                    params![hash, uid],
                )?;
                if changed == 0 {
                    return Err(Error::bad("单点登录账号不提供本地密码"));
                }
                audit::site(&tx, &user.id, "account.password", Some(&uid))?;
            }
            let disabled = input.disabled.unwrap_or(target.disabled);
            let admin = input.admin.unwrap_or(target.admin);
            tx.execute(
                "UPDATE users SET admin=?,disabled=? WHERE id=?",
                params![admin, disabled, uid],
            )?;
            if disabled || admin != target.admin || hash.is_some() {
                tx.execute("DELETE FROM sessions WHERE user_id=?", [&uid])?;
            }
            if disabled != target.disabled {
                let action = if disabled {
                    "account.disable"
                } else {
                    "account.enable"
                };
                audit::site(&tx, &user.id, action, Some(&uid))?;
            }
            if admin != target.admin {
                let action = if admin {
                    "account.promote"
                } else {
                    "account.demote"
                };
                audit::site(&tx, &user.id, action, Some(&uid))?;
            }
            let changed = by_id(&tx, &uid)?;
            tx.commit()?;
            Ok(Json(json!({"user":changed})))
        })
        .await
}
