use axum::{extract::State, Json};
use serde_json::{json, Value};

use crate::sim::{
    params::{MAX_DAYS, MIN_DAYS},
    SimParams, NODE_NAMES,
};
use crate::state::AppState;

/// Static information the frontend needs to build its controls.
pub async fn meta(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "name": "FLUXORYN",
        "version": env!("CARGO_PKG_VERSION"),
        "nodes": NODE_NAMES,
        "defaults": SimParams::default(),
        "limits": {
            "min_days": MIN_DAYS,
            "max_days": MAX_DAYS,
            "min_speed": 1,
            "max_speed": 60,
            "run_rate_limit_per_hour": state.cfg.run_rate_limit_per_hour,
            "guest_run_rate_limit_per_hour": state.cfg.guest_run_rate_limit_per_hour,
        },
        "policies": {
            "traditional": "Forecast-driven push: each echelon forecasts the orders it receives and orders up to a forecast-based target.",
            "demand_driven": "DDMRP: decoupled stock buffers with red/yellow/green zones replenished on actual demand (net flow position)."
        }
    }))
}
