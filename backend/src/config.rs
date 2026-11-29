//! Configuration from environment variables (12-factor). See `.env.example`.

use anyhow::{bail, Context, Result};

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub database_url: String,
    pub redis_url: String,
    pub jwt_secret: String,
    pub jwt_ttl_hours: i64,
    /// Allowed browser origins for CORS (exact match). Empty = deny cross-origin.
    pub frontend_origins: Vec<String>,
    /// Emails that receive the `admin` role on registration.
    pub admin_emails: Vec<String>,
    pub db_max_connections: u32,
    pub run_migrations: bool,
    /// Simulations executed concurrently by one replica.
    pub max_concurrent_runs: usize,
    /// Runs a single user may start per hour.
    pub run_rate_limit_per_hour: u32,
    /// Runs a guest may start per hour.
    pub guest_run_rate_limit_per_hour: u32,
    pub instance_id: String,
    pub log_json: bool,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn parse_or<T: std::str::FromStr>(name: &str, default: T) -> Result<T> {
    match var(name) {
        Some(v) => v
            .parse::<T>()
            .map_err(|_| anyhow::anyhow!("{name} has an invalid value: {v}")),
        None => Ok(default),
    }
}

fn list(name: &str) -> Vec<String> {
    var(name)
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let jwt_secret = var("JWT_SECRET").context("JWT_SECRET is required")?;
        if jwt_secret.len() < 32 {
            bail!("JWT_SECRET must be at least 32 characters");
        }
        let instance_id = var("INSTANCE_ID")
            .or_else(|| var("RAILWAY_REPLICA_ID"))
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let mut frontend_origins = list("FRONTEND_ORIGINS");
        frontend_origins.iter_mut().for_each(|o| {
            if !o.starts_with("http://") && !o.starts_with("https://") {
                *o = format!("https://{o}");
            }
        });
        Ok(Self {
            port: parse_or("PORT", 8080)?,
            database_url: var("DATABASE_URL").context("DATABASE_URL is required")?,
            redis_url: var("REDIS_URL").context("REDIS_URL is required")?,
            jwt_secret,
            jwt_ttl_hours: parse_or("JWT_TTL_HOURS", 24 * 7)?,
            frontend_origins,
            admin_emails: list("ADMIN_EMAILS").into_iter().map(|e| e.to_lowercase()).collect(),
            db_max_connections: parse_or("DB_MAX_CONNECTIONS", 10)?,
            run_migrations: parse_or("RUN_MIGRATIONS", true)?,
            max_concurrent_runs: parse_or("MAX_CONCURRENT_RUNS", 16)?,
            run_rate_limit_per_hour: parse_or("RUN_RATE_LIMIT_PER_HOUR", 60)?,
            guest_run_rate_limit_per_hour: parse_or("GUEST_RUN_RATE_LIMIT_PER_HOUR", 20)?,
            instance_id,
            log_json: var("LOG_FORMAT").map(|v| v == "json").unwrap_or(true),
        })
    }
}
