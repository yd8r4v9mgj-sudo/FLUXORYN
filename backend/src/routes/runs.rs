use axum::{
    extract::State,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::scenarios::{load_visible, normalize_params};
use super::{ApiJson, ApiPath, ApiQuery};
use crate::auth::{AuthUser, MaybeAuthUser};
use crate::error::{AppError, AppResult};
use crate::models::{Role, RunRow, RunStatus, RUN_COLUMNS};
use crate::state::AppState;

/// Upper bound on queued runs across the whole deployment (backpressure).
const MAX_QUEUED_RUNS: i64 = 500;
const DEFAULT_SPEED: i32 = 10;

#[derive(Debug, Deserialize)]
pub struct CreateRunBody {
    pub scenario_id: Option<Uuid>,
    /// Full or partial params; overrides the scenario's params when both are given.
    pub params: Option<Value>,
    pub speed: Option<i32>,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub status: Option<String>,
    pub limit: Option<i64>,
    #[serde(default)]
    pub mine: bool,
}

#[derive(Debug, Deserialize)]
pub struct FramesQuery {
    pub from: Option<i32>,
    pub to: Option<i32>,
}

/// Merges `overrides` into `base` recursively (objects only).
fn merge(base: &mut Value, overrides: Value) {
    match (base, overrides) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                let nested = v.is_object() && b.get(&k).map(Value::is_object).unwrap_or(false);
                if nested {
                    if let Some(existing) = b.get_mut(&k) {
                        merge(existing, v);
                    }
                } else {
                    b.insert(k, v);
                }
            }
        }
        (b, o) => *b = o,
    }
}

pub async fn load_run(state: &AppState, id: Uuid) -> AppResult<RunRow> {
    let row: Option<RunRow> = sqlx::query_as(&format!("SELECT {RUN_COLUMNS} FROM runs WHERE id = $1"))
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    row.ok_or(AppError::NotFound("run"))
}

pub async fn list(
    State(state): State<AppState>,
    MaybeAuthUser(user): MaybeAuthUser,
    ApiQuery(q): ApiQuery<ListQuery>,
) -> AppResult<Json<Vec<RunRow>>> {
    let limit = q.limit.unwrap_or(30).clamp(1, 100);
    if let Some(s) = &q.status {
        let allowed = ["queued", "running", "completed", "cancelled", "failed", "active"];
        if !allowed.contains(&s.as_str()) {
            return Err(AppError::BadRequest(format!("unknown status filter: {s}")));
        }
    }
    let owner = if q.mine {
        Some(user.as_ref().map(|u| u.id).ok_or(AppError::Unauthorized)?)
    } else {
        None
    };
    // Runs are public: anyone may browse and watch them. `summary` is included,
    // per-run frames are fetched separately.
    let rows: Vec<RunRow> = sqlx::query_as(&format!(
        "SELECT {RUN_COLUMNS} FROM runs \
         WHERE ($1::text IS NULL \
                OR ($1 = 'active' AND status IN ('queued', 'running')) \
                OR status = $1) \
           AND ($2::uuid IS NULL OR owner_id = $2) \
         ORDER BY created_at DESC LIMIT $3"
    ))
    .bind(q.status.as_deref())
    .bind(owner)
    .bind(limit)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    ApiJson(body): ApiJson<CreateRunBody>,
) -> AppResult<(StatusCode, Json<RunRow>)> {
    let limit = if user.role == Role::Guest {
        state.cfg.guest_run_rate_limit_per_hour
    } else {
        state.cfg.run_rate_limit_per_hour
    };
    if !user.is_admin() && !state.bus.rate_limit(&format!("runs:{}", user.id), limit, 3600).await? {
        return Err(AppError::RateLimited);
    }
    if body.label.chars().count() > 120 {
        return Err(AppError::Validation(
            vec!["label must be at most 120 characters".into()],
        ));
    }
    let speed = body.speed.unwrap_or(DEFAULT_SPEED);
    if !(1..=60).contains(&speed) {
        return Err(AppError::Validation(vec![
            "speed must be between 1 and 60 days per second".into(),
        ]));
    }

    let mut params = json!({});
    let mut label = body.label.trim().to_string();
    if let Some(sid) = body.scenario_id {
        let scenario = load_visible(&state, sid, Some(&user)).await?;
        params = scenario.params;
        if label.is_empty() {
            label = scenario.name;
        }
    }
    if let Some(overrides) = body.params {
        if !overrides.is_object() {
            return Err(AppError::Validation(vec!["params must be an object".into()]));
        }
        merge(&mut params, overrides);
    }
    let (sim_params, normalized) = normalize_params(params)?;
    if label.is_empty() {
        label = "Custom scenario".into();
    }

    let (queued,): (i64,) = sqlx::query_as("SELECT count(*) FROM runs WHERE status = 'queued'")
        .fetch_one(&state.db)
        .await?;
    if queued >= MAX_QUEUED_RUNS {
        return Err(AppError::Unavailable(
            "simulation queue is full, try again shortly".into(),
        ));
    }

    let id = Uuid::new_v4();
    let row: RunRow = sqlx::query_as(&format!(
        "INSERT INTO runs (id, scenario_id, owner_id, label, params, status, speed, total_days) \
         VALUES ($1, $2, $3, $4, $5, 'queued', $6, $7) RETURNING {RUN_COLUMNS}"
    ))
    .bind(id)
    .bind(body.scenario_id)
    .bind(user.id)
    .bind(&label)
    .bind(&normalized)
    .bind(speed)
    .bind(sim_params.days as i32)
    .fetch_one(&state.db)
    .await?;

    // Start immediately on this replica if it has capacity; otherwise the
    // dispatcher of any replica picks it up.
    if let Err(e) = state.runner.try_claim(id).await {
        tracing::warn!(run_id = %id, error = ?e, "immediate claim failed; left queued");
    }
    Ok((StatusCode::CREATED, Json(row)))
}

pub async fn get_one(State(state): State<AppState>, ApiPath(id): ApiPath<Uuid>) -> AppResult<Json<RunRow>> {
    Ok(Json(load_run(&state, id).await?))
}

/// Raw frames for replay. Response is assembled from stored JSON without re-parsing.
pub async fn frames(
    State(state): State<AppState>,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(q): ApiQuery<FramesQuery>,
) -> AppResult<Response> {
    let run = load_run(&state, id).await?;
    let from = q.from.unwrap_or(0).max(0);
    let to = q.to.unwrap_or(run.total_days).min(run.total_days);
    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT frame::text FROM run_frames WHERE run_id = $1 AND day >= $2 AND day < $3 ORDER BY day")
            .bind(id)
            .bind(from)
            .bind(to)
            .fetch_all(&state.db)
            .await?;
    let mut body = String::with_capacity(rows.iter().map(|r| r.0.len() + 1).sum::<usize>() + 64);
    body.push_str(&format!(r#"{{"run_id":"{id}","frames":["#));
    for (i, (f,)) in rows.iter().enumerate() {
        if i > 0 {
            body.push(',');
        }
        body.push_str(f);
    }
    body.push_str("]}");
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

pub async fn cancel(
    State(state): State<AppState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let run = load_run(&state, id).await?;
    if !user.can_modify(run.owner_id) {
        return Err(AppError::Forbidden(
            "only the owner or an administrator can cancel this run".into(),
        ));
    }
    if RunStatus::is_terminal(&run.status) {
        return Err(AppError::Conflict(format!("run is already {}", run.status)));
    }
    let res =
        sqlx::query("UPDATE runs SET status = 'cancelled', finished_at = now() WHERE id = $1 AND status = 'queued'")
            .bind(id)
            .execute(&state.db)
            .await?;
    if res.rows_affected() == 1 {
        let msg = json!({"type": "status", "status": "cancelled", "day": 0});
        state.bus.publish(id, &msg.to_string()).await?;
        return Ok((StatusCode::OK, Json(json!({"status": "cancelled"}))));
    }
    // Running on some replica: signal it through Redis.
    state.bus.request_cancel(id).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"status": "cancelling"}))))
}

pub async fn delete(
    State(state): State<AppState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> AppResult<StatusCode> {
    let run = load_run(&state, id).await?;
    if !user.can_modify(run.owner_id) || user.role == Role::Guest {
        return Err(AppError::Forbidden(
            "only the owner (registered) or an administrator can delete runs".into(),
        ));
    }
    if !RunStatus::is_terminal(&run.status) {
        return Err(AppError::Conflict("cancel the run before deleting it".into()));
    }
    sqlx::query("DELETE FROM runs WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_overrides_nested_fields() {
        let mut base = json!({"days": 180, "lead_times": {"retailer": 2, "supplier": 10}, "shock": {"start_day": 60}});
        merge(&mut base, json!({"lead_times": {"supplier": 20}, "shock": null}));
        assert_eq!(base["lead_times"], json!({"retailer": 2, "supplier": 20}));
        assert_eq!(base["shock"], Value::Null);
        assert_eq!(base["days"], json!(180));
    }
}
