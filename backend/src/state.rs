use std::sync::Arc;

use chrono::{DateTime, Utc};
use sqlx::PgPool;
use tokio::sync::watch;

use crate::auth::JwtKeys;
use crate::bus::Bus;
use crate::config::Config;
use crate::runner::Runner;

/// Shared, cheaply clonable application state. Holds no per-user or
/// per-simulation state that would pin a client to one replica.
#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub db: PgPool,
    pub bus: Bus,
    pub jwt: JwtKeys,
    pub runner: Runner,
    pub started_at: DateTime<Utc>,
    /// Flips to `true` on SIGTERM; long-lived WebSocket sessions close so
    /// clients reconnect to a healthy replica.
    pub shutdown: watch::Receiver<bool>,
}
