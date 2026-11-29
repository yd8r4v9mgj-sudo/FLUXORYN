//! FLUXORYN backend library: HTTP/WebSocket API, simulation runner and
//! simulation engine. `main.rs` wires it to the environment.

pub mod auth;
pub mod bus;
pub mod config;
pub mod error;
pub mod models;
pub mod routes;
pub mod runner;
pub mod sim;
pub mod state;

use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use tokio::sync::watch;

use crate::auth::JwtKeys;
use crate::bus::Bus;
use crate::config::Config;
use crate::runner::Runner;
use crate::state::AppState;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

pub async fn connect_db(cfg: &Config) -> anyhow::Result<sqlx::PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(cfg.db_max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&cfg.database_url)
        .await?;
    Ok(pool)
}

/// Runs migrations. SQLx takes a Postgres advisory lock, so concurrent
/// replicas starting at once are safe.
pub async fn migrate(pool: &sqlx::PgPool) -> anyhow::Result<()> {
    MIGRATOR.run(pool).await?;
    Ok(())
}

/// Builds application state and starts background tasks (Redis subscriber,
/// run dispatcher). Returns the state and the shutdown trigger.
pub async fn build_state(cfg: Config) -> anyhow::Result<(AppState, watch::Sender<bool>)> {
    let db = connect_db(&cfg).await?;
    if cfg.run_migrations {
        migrate(&db).await?;
    }
    let bus = Bus::connect(&cfg.redis_url).await?;
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let runner = Runner::new(
        db.clone(),
        bus.clone(),
        cfg.instance_id.clone(),
        cfg.max_concurrent_runs,
        shutdown_rx.clone(),
    );
    tokio::spawn(bus.clone().run_subscriber(shutdown_rx.clone()));
    tokio::spawn(runner.clone().dispatch_loop());
    let state = AppState {
        jwt: JwtKeys::new(&cfg.jwt_secret, cfg.jwt_ttl_hours),
        cfg: Arc::new(cfg),
        db,
        bus,
        runner,
        started_at: chrono::Utc::now(),
        shutdown: shutdown_rx,
    };
    Ok((state, shutdown_tx))
}
