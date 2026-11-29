//! Authentication (JWT, Argon2id password hashing) and authorization helpers.
//!
//! - Anonymous visitors can browse scenarios and watch any run.
//! - Guests (one click, no credentials) can start runs with a lower rate limit.
//! - Registered users can also save scenarios.
//! - Admins can manage presets and delete any run or scenario.

use argon2::{
    password_hash::{rand_core::OsRng, SaltString},
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
};
use axum::{
    async_trait,
    extract::FromRequestParts,
    http::{header::AUTHORIZATION, request::Parts},
};
use chrono::Utc;
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::AppError;
use crate::models::Role;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub role: Role,
    pub name: String,
    pub iat: i64,
    pub exp: i64,
}

#[derive(Clone)]
pub struct JwtKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
    ttl_hours: i64,
}

impl JwtKeys {
    pub fn new(secret: &str, ttl_hours: i64) -> Self {
        Self {
            encoding: EncodingKey::from_secret(secret.as_bytes()),
            decoding: DecodingKey::from_secret(secret.as_bytes()),
            ttl_hours,
        }
    }

    pub fn issue(&self, user_id: Uuid, role: Role, name: &str) -> Result<String, AppError> {
        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: user_id,
            role,
            name: name.to_string(),
            iat: now,
            exp: now + self.ttl_hours * 3600,
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("jwt encode: {e}")))
    }

    pub fn verify(&self, token: &str) -> Result<Claims, AppError> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.leeway = 30;
        decode::<Claims>(token, &self.decoding, &validation)
            .map(|d| d.claims)
            .map_err(|_| AppError::Unauthorized)
    }
}

pub fn hash_password(password: &str) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(anyhow::anyhow!("password hash: {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok(),
        Err(_) => false,
    }
}

/// An authenticated principal (guest, user or admin).
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: Uuid,
    pub role: Role,
    pub name: String,
}

impl AuthUser {
    pub fn require(&self, min: Role) -> Result<(), AppError> {
        if self.role >= min {
            Ok(())
        } else {
            Err(AppError::Forbidden(match min {
                Role::User => "a registered account is required".into(),
                Role::Admin => "administrator role required".into(),
                Role::Guest => "authentication required".into(),
            }))
        }
    }

    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin
    }

    /// Owner or admin.
    pub fn can_modify(&self, owner: Option<Uuid>) -> bool {
        self.is_admin() || owner == Some(self.id)
    }
}

/// Optional authentication: `None` for anonymous visitors.
#[derive(Debug, Clone)]
pub struct MaybeAuthUser(pub Option<AuthUser>);

fn token_from_parts(parts: &Parts) -> Option<String> {
    if let Some(value) = parts.headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(t) = value.strip_prefix("Bearer ") {
            return Some(t.trim().to_string());
        }
    }
    // Browsers cannot set headers on WebSocket handshakes, so `?token=` is accepted too.
    parts.uri.query().and_then(|q| {
        q.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k == "token" && !v.is_empty()).then(|| v.to_string())
        })
    })
}

fn principal(state: &AppState, parts: &Parts) -> Result<Option<AuthUser>, AppError> {
    match token_from_parts(parts) {
        None => Ok(None),
        Some(token) => {
            let c = state.jwt.verify(&token)?;
            Ok(Some(AuthUser {
                id: c.sub,
                role: c.role,
                name: c.name,
            }))
        }
    }
}

#[async_trait]
impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        principal(state, parts)?.ok_or(AppError::Unauthorized)
    }
}

#[async_trait]
impl FromRequestParts<AppState> for MaybeAuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        // An invalid or expired token is treated as anonymous for read-only routes.
        Ok(MaybeAuthUser(principal(state, parts).unwrap_or(None)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwt_roundtrip_and_tamper_detection() {
        let keys = JwtKeys::new("0123456789abcdef0123456789abcdef", 1);
        let id = Uuid::new_v4();
        let token = keys.issue(id, Role::User, "Ada").unwrap();
        let claims = keys.verify(&token).unwrap();
        assert_eq!(claims.sub, id);
        assert_eq!(claims.role, Role::User);

        let other = JwtKeys::new("another-secret-another-secret-xx", 1);
        assert!(other.verify(&token).is_err());
        assert!(keys.verify("not.a.token").is_err());
    }

    #[test]
    fn password_hash_verifies() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(verify_password("correct horse battery", &h));
        assert!(!verify_password("wrong", &h));
        assert!(!verify_password("x", "garbage"));
    }

    #[test]
    fn role_ordering_drives_authorization() {
        let guest = AuthUser {
            id: Uuid::new_v4(),
            role: Role::Guest,
            name: "g".into(),
        };
        let admin = AuthUser {
            id: Uuid::new_v4(),
            role: Role::Admin,
            name: "a".into(),
        };
        assert!(guest.require(Role::Guest).is_ok());
        assert!(guest.require(Role::User).is_err());
        assert!(admin.require(Role::User).is_ok());
        assert!(admin.can_modify(Some(guest.id)));
        assert!(!guest.can_modify(Some(admin.id)));
        assert!(guest.can_modify(Some(guest.id)));
    }
}
