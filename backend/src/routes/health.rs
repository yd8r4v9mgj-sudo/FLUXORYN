use std::time::Duration;

use axum::{extract::State, http::StatusCode, Json};
use serde_json::{json, Value};

use crate::state::AppState;

/// Liveness: the process is up and serving.
pub async fn live() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

/// Readiness: dependencies reachable. Used as Railway health check.
pub async fn ready(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let timeout = Duration::from_secs(2);
    let db_ok = matches!(
        tokio::time::timeout(timeout, sqlx::query("SELECT 1").execute(&state.db)).await,
        Ok(Ok(_))
    );
    let redis_ok = matches!(tokio::time::timeout(timeout, state.bus.ping()).await, Ok(Ok(())));
    let ok = db_ok && redis_ok;
    let body = json!({
        "status": if ok { "ok" } else { "degraded" },
        "database": db_ok,
        "redis": redis_ok,
        "instance": state.cfg.instance_id,
        "active_runs": state.runner.active_count(),
        "run_capacity": state.runner.capacity(),
        "local_ws_channels": state.bus.hub.local_channels(),
        "started_at": state.started_at,
        "version": env!("CARGO_PKG_VERSION"),
    });
    let code = if ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, Json(body))
}
