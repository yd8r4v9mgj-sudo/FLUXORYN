//! "Start a Conversation" enquiries from the public website.

use axum::{extract::State, http::HeaderMap, http::StatusCode, Json};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use super::{client_ip, ApiJson, ApiQuery};
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::models::Role;
use crate::state::AppState;

pub const TOPICS: [&str; 5] = ["platform", "consulting", "solutions", "broadcast", "other"];

#[derive(Debug, Deserialize)]
pub struct InquiryBody {
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub role: String,
    pub topic: String,
    pub message: String,
    /// Honeypot: real visitors never fill it in.
    #[serde(default)]
    pub website: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct InquiryRow {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub company: String,
    pub role: String,
    pub topic: String,
    pub message: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
}

fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && domain.rsplit('.').next().map(|tld| tld.len() >= 2).unwrap_or(false)
        && !email.chars().any(char::is_whitespace)
}

pub fn validate(b: &InquiryBody) -> Result<(), AppError> {
    let mut e = Vec::new();
    let len = |s: &str| s.trim().chars().count();
    if !(2..=120).contains(&len(&b.name)) {
        e.push("name must be 2 to 120 characters".to_string());
    }
    let email = b.email.trim();
    if email.len() > 254 || !valid_email(email) {
        e.push("email must be a valid address".to_string());
    }
    if len(&b.company) > 160 {
        e.push("company must be at most 160 characters".to_string());
    }
    if len(&b.role) > 120 {
        e.push("role must be at most 120 characters".to_string());
    }
    if !TOPICS.contains(&b.topic.as_str()) {
        e.push(format!("topic must be one of: {}", TOPICS.join(", ")));
    }
    if !(10..=4000).contains(&len(&b.message)) {
        e.push("message must be 10 to 4000 characters".to_string());
    }
    if e.is_empty() {
        Ok(())
    } else {
        Err(AppError::Validation(e))
    }
}

/// Public: stores an enquiry. Rate limited per client IP.
pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<InquiryBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    if !body.website.trim().is_empty() {
        // Looks like a bot: answer as if accepted, store nothing.
        return Ok((StatusCode::ACCEPTED, Json(json!({ "status": "received" }))));
    }
    validate(&body)?;
    let ip = client_ip(&headers);
    if !state.bus.rate_limit(&format!("inquiry:{ip}"), 5, 3600).await? {
        return Err(AppError::RateLimited);
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO inquiries (id, name, email, company, role, topic, message) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(body.name.trim())
    .bind(body.email.trim())
    .bind(body.company.trim())
    .bind(body.role.trim())
    .bind(&body.topic)
    .bind(body.message.trim())
    .execute(&state.db)
    .await?;
    tracing::info!(inquiry_id = %id, topic = %body.topic, "inquiry received");
    Ok((StatusCode::ACCEPTED, Json(json!({ "status": "received", "id": id }))))
}

/// Admin only: newest enquiries first.
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    ApiQuery(q): ApiQuery<ListQuery>,
) -> AppResult<Json<Vec<InquiryRow>>> {
    user.require(Role::Admin)?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let rows: Vec<InquiryRow> = sqlx::query_as(
        "SELECT id, name, email, company, role, topic, message, status, created_at \
         FROM inquiries ORDER BY created_at DESC LIMIT $1",
    )
    .bind(limit)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(name: &str, email: &str, topic: &str, message: &str) -> InquiryBody {
        InquiryBody {
            name: name.into(),
            email: email.into(),
            company: String::new(),
            role: String::new(),
            topic: topic.into(),
            message: message.into(),
            website: String::new(),
        }
    }

    #[test]
    fn accepts_a_valid_enquiry() {
        assert!(validate(&body(
            "Ada Lovelace",
            "ada@example.com",
            "consulting",
            "Inventory decisions are too slow."
        ))
        .is_ok());
    }

    #[test]
    fn rejects_invalid_fields() {
        assert!(validate(&body("A", "ada@example.com", "platform", "long enough text")).is_err());
        assert!(validate(&body("Ada", "ada@example", "platform", "long enough text")).is_err());
        assert!(validate(&body("Ada", "ada @example.com", "platform", "long enough text")).is_err());
        assert!(validate(&body("Ada", "ada@example.com", "pricing", "long enough text")).is_err());
        assert!(validate(&body("Ada", "ada@example.com", "platform", "short")).is_err());
        match validate(&body("A", "x", "nope", "")) {
            Err(AppError::Validation(d)) => assert_eq!(d.len(), 4),
            other => panic!("unexpected {other:?}"),
        }
    }
}
