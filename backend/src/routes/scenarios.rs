use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;
use uuid::Uuid;

use super::{ApiJson, ApiPath};
use crate::auth::{AuthUser, MaybeAuthUser};
use crate::error::{AppError, AppResult};
use crate::models::{Role, ScenarioRow, SCENARIO_COLUMNS};
use crate::sim::SimParams;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct ScenarioBody {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub params: serde_json::Value,
    #[serde(default = "default_true")]
    pub is_public: bool,
    /// Admin only.
    #[serde(default)]
    pub is_preset: bool,
}

fn default_true() -> bool {
    true
}

/// Parses and validates simulation params; returns the normalized JSON
/// (all defaults filled in) so stored scenarios are explicit.
pub fn normalize_params(value: serde_json::Value) -> AppResult<(SimParams, serde_json::Value)> {
    let params: SimParams =
        serde_json::from_value(value).map_err(|e| AppError::Validation(vec![format!("params: {e}")]))?;
    params.validate().map_err(AppError::Validation)?;
    let normalized = serde_json::to_value(&params).map_err(|e| AppError::Internal(e.into()))?;
    Ok((params, normalized))
}

fn validate_body(b: &ScenarioBody) -> AppResult<()> {
    let mut e = Vec::new();
    let n = b.name.trim().chars().count();
    if !(1..=120).contains(&n) {
        e.push("name must be 1 to 120 characters".to_string());
    }
    if b.description.chars().count() > 2000 {
        e.push("description must be at most 2000 characters".to_string());
    }
    if e.is_empty() {
        Ok(())
    } else {
        Err(AppError::Validation(e))
    }
}

fn visible(s: &ScenarioRow, user: Option<&AuthUser>) -> bool {
    s.is_preset || s.is_public || user.map(|u| u.can_modify(s.owner_id)).unwrap_or(false)
}

pub async fn list(
    State(state): State<AppState>,
    MaybeAuthUser(user): MaybeAuthUser,
) -> AppResult<Json<Vec<ScenarioRow>>> {
    let uid = user.as_ref().map(|u| u.id);
    let rows: Vec<ScenarioRow> = sqlx::query_as(&format!(
        "SELECT {SCENARIO_COLUMNS} FROM scenarios \
         WHERE is_preset OR is_public OR owner_id = $1 \
         ORDER BY is_preset DESC, sort_order, created_at DESC LIMIT 200"
    ))
    .bind(uid)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn load_visible(state: &AppState, id: Uuid, user: Option<&AuthUser>) -> AppResult<ScenarioRow> {
    let row: Option<ScenarioRow> = sqlx::query_as(&format!("SELECT {SCENARIO_COLUMNS} FROM scenarios WHERE id = $1"))
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    match row {
        Some(s) if visible(&s, user) => Ok(s),
        _ => Err(AppError::NotFound("scenario")),
    }
}

pub async fn get_one(
    State(state): State<AppState>,
    MaybeAuthUser(user): MaybeAuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> AppResult<Json<ScenarioRow>> {
    Ok(Json(load_visible(&state, id, user.as_ref()).await?))
}

pub async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<ScenarioBody>,
) -> AppResult<(StatusCode, Json<ScenarioRow>)> {
    user.require(Role::User)?;
    validate_body(&body)?;
    if body.is_preset && !user.is_admin() {
        return Err(AppError::Forbidden("only administrators can create presets".into()));
    }
    let (_, params) = normalize_params(body.params)?;
    let row: ScenarioRow = sqlx::query_as(&format!(
        "INSERT INTO scenarios (id, owner_id, name, description, params, is_public, is_preset) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {SCENARIO_COLUMNS}"
    ))
    .bind(Uuid::new_v4())
    .bind(user.id)
    .bind(body.name.trim())
    .bind(&body.description)
    .bind(&params)
    .bind(body.is_public || body.is_preset)
    .bind(body.is_preset)
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row)))
}

async fn load_modifiable(state: &AppState, id: Uuid, user: &AuthUser) -> AppResult<ScenarioRow> {
    let s = load_visible(state, id, Some(user)).await?;
    if s.is_preset && !user.is_admin() {
        return Err(AppError::Forbidden(
            "presets can only be changed by administrators".into(),
        ));
    }
    if !user.can_modify(s.owner_id) {
        return Err(AppError::Forbidden("you can only change your own scenarios".into()));
    }
    Ok(s)
}

pub async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ScenarioBody>,
) -> AppResult<Json<ScenarioRow>> {
    user.require(Role::User)?;
    validate_body(&body)?;
    let existing = load_modifiable(&state, id, &user).await?;
    let is_preset = if user.is_admin() {
        body.is_preset
    } else {
        existing.is_preset
    };
    let (_, params) = normalize_params(body.params)?;
    let row: ScenarioRow = sqlx::query_as(&format!(
        "UPDATE scenarios SET name = $2, description = $3, params = $4, is_public = $5, is_preset = $6, \
         updated_at = now() WHERE id = $1 RETURNING {SCENARIO_COLUMNS}"
    ))
    .bind(id)
    .bind(body.name.trim())
    .bind(&body.description)
    .bind(&params)
    .bind(body.is_public || is_preset)
    .bind(is_preset)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(row))
}

pub async fn delete(
    State(state): State<AppState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> AppResult<StatusCode> {
    user.require(Role::User)?;
    load_modifiable(&state, id, &user).await?;
    sqlx::query("DELETE FROM scenarios WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalize_fills_defaults_and_rejects_bad_input() {
        let (p, v) = normalize_params(json!({"days": 90})).unwrap();
        assert_eq!(p.days, 90);
        assert_eq!(v["base_demand"], json!(100.0));
        assert!(matches!(
            normalize_params(json!({"days": 2})),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            normalize_params(json!({"dayz": 90})),
            Err(AppError::Validation(_))
        ));
    }

    #[test]
    fn preset_migration_params_are_valid() {
        let sql = include_str!("../../migrations/20261129000002_presets.sql");
        let mut count = 0;
        for chunk in sql.split("'{").skip(1) {
            let json_str = format!("{{{}", chunk.split("}',").next().unwrap()) + "}";
            let value: serde_json::Value = serde_json::from_str(&json_str).expect("preset json parses");
            normalize_params(value).expect("preset params valid");
            count += 1;
        }
        assert_eq!(count, 5);
    }
}
