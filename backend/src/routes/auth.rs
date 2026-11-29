use axum::{extract::State, http::HeaderMap, http::StatusCode, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{client_ip, ApiJson};
use crate::auth::{hash_password, verify_password, AuthUser, MaybeAuthUser};
use crate::error::{AppError, AppResult};
use crate::models::{Role, UserDto, UserRow};
use crate::state::AppState;

const USER_COLUMNS: &str = "id, email, password_hash, display_name, role, created_at";

#[derive(Debug, Deserialize)]
pub struct RegisterBody {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginBody {
    pub email: String,
    pub password: String,
}

fn validate_registration(b: &RegisterBody) -> Result<(), AppError> {
    let mut errors = Vec::new();
    let email = b.email.trim();
    let at = email.find('@');
    if email.len() > 254 || at.is_none() || at == Some(0) || !email[at.unwrap_or(0)..].contains('.') {
        errors.push("email must be a valid address".to_string());
    }
    let pw_len = b.password.chars().count();
    if !(10..=128).contains(&pw_len) {
        errors.push("password must be 10 to 128 characters".to_string());
    }
    let name_len = b.display_name.trim().chars().count();
    if !(1..=60).contains(&name_len) {
        errors.push("display_name must be 1 to 60 characters".to_string());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(AppError::Validation(errors))
    }
}

fn token_response(state: &AppState, user: UserRow) -> AppResult<Json<Value>> {
    let role = Role::parse(&user.role).ok_or_else(|| AppError::Internal(anyhow::anyhow!("bad role")))?;
    let token = state.jwt.issue(user.id, role, &user.display_name)?;
    Ok(Json(json!({ "token": token, "user": UserDto::from(user) })))
}

/// One-click anonymous identity so the public can start simulations.
pub async fn guest(State(state): State<AppState>, headers: HeaderMap) -> AppResult<(StatusCode, Json<Value>)> {
    let ip = client_ip(&headers);
    if !state.bus.rate_limit(&format!("guest:{ip}"), 30, 3600).await? {
        return Err(AppError::RateLimited);
    }
    let id = Uuid::new_v4();
    let name = format!("Guest-{}", &id.simple().to_string()[..6]);
    let user: UserRow = sqlx::query_as(&format!(
        "INSERT INTO users (id, display_name, role) VALUES ($1, $2, 'guest') RETURNING {USER_COLUMNS}"
    ))
    .bind(id)
    .bind(&name)
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, token_response(&state, user)?))
}

/// Registers an account. A caller holding a guest token is upgraded in place,
/// keeping the runs they already started.
pub async fn register(
    State(state): State<AppState>,
    MaybeAuthUser(current): MaybeAuthUser,
    headers: HeaderMap,
    ApiJson(body): ApiJson<RegisterBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    validate_registration(&body)?;
    let ip = client_ip(&headers);
    if !state.bus.rate_limit(&format!("register:{ip}"), 10, 3600).await? {
        return Err(AppError::RateLimited);
    }
    let email = body.email.trim().to_lowercase();
    let role = if state.cfg.admin_emails.contains(&email) {
        Role::Admin
    } else {
        Role::User
    };
    let password = body.password.clone();
    let hash = tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|e| AppError::Internal(e.into()))??;
    let name = body.display_name.trim().to_string();

    let upgraded: Option<UserRow> = match current.as_ref().filter(|u| u.role == Role::Guest) {
        Some(guest) => sqlx::query_as(&format!(
            "UPDATE users SET email = $2, password_hash = $3, display_name = $4, role = $5, last_seen_at = now() \
             WHERE id = $1 AND role = 'guest' RETURNING {USER_COLUMNS}"
        ))
        .bind(guest.id)
        .bind(&email)
        .bind(&hash)
        .bind(&name)
        .bind(role.as_str())
        .fetch_optional(&state.db)
        .await
        .map_err(email_conflict)?,
        None => None,
    };

    let user = match upgraded {
        Some(u) => u,
        None => sqlx::query_as(&format!(
            "INSERT INTO users (id, email, password_hash, display_name, role) VALUES ($1, $2, $3, $4, $5) \
             RETURNING {USER_COLUMNS}"
        ))
        .bind(Uuid::new_v4())
        .bind(&email)
        .bind(&hash)
        .bind(&name)
        .bind(role.as_str())
        .fetch_one(&state.db)
        .await
        .map_err(email_conflict)?,
    };
    Ok((StatusCode::CREATED, token_response(&state, user)?))
}

fn email_conflict(e: sqlx::Error) -> AppError {
    match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("an account with this email already exists".into()),
        other => other,
    }
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<LoginBody>,
) -> AppResult<Json<Value>> {
    let email = body.email.trim().to_lowercase();
    let ip = client_ip(&headers);
    if !state.bus.rate_limit(&format!("login:{ip}:{email}"), 10, 900).await? {
        return Err(AppError::RateLimited);
    }
    let user: Option<UserRow> = sqlx::query_as(&format!(
        "SELECT {USER_COLUMNS} FROM users WHERE lower(email) = $1 AND role <> 'guest'"
    ))
    .bind(&email)
    .fetch_optional(&state.db)
    .await?;
    let invalid = || AppError::Forbidden("invalid email or password".into());
    let user = user.ok_or_else(invalid)?;
    let hash = user.password_hash.clone().unwrap_or_default();
    let password = body.password;
    let ok = tokio::task::spawn_blocking(move || verify_password(&password, &hash))
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if !ok {
        return Err(invalid());
    }
    sqlx::query("UPDATE users SET last_seen_at = now() WHERE id = $1")
        .bind(user.id)
        .execute(&state.db)
        .await?;
    token_response(&state, user)
}

pub async fn me(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<UserDto>> {
    let row: Option<UserRow> = sqlx::query_as(&format!("SELECT {USER_COLUMNS} FROM users WHERE id = $1"))
        .bind(user.id)
        .fetch_optional(&state.db)
        .await?;
    row.map(|r| Json(UserDto::from(r))).ok_or(AppError::Unauthorized)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(email: &str, pw: &str, name: &str) -> RegisterBody {
        RegisterBody {
            email: email.into(),
            password: pw.into(),
            display_name: name.into(),
        }
    }

    #[test]
    fn registration_validation() {
        assert!(validate_registration(&body("ada@example.com", "0123456789", "Ada")).is_ok());
        assert!(validate_registration(&body("nope", "0123456789", "Ada")).is_err());
        assert!(validate_registration(&body("@x.com", "0123456789", "Ada")).is_err());
        assert!(validate_registration(&body("a@b.com", "short", "Ada")).is_err());
        assert!(validate_registration(&body("a@b.com", "0123456789", "  ")).is_err());
    }
}
