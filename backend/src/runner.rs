//! Executes simulation runs. Any replica may claim a queued run, or resume a
//! running one whose lease expired (owner crashed or was redeployed).
//!
//! Lifecycle: `queued` -> `running` -> `completed` | `cancelled` | `failed`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use sqlx::PgPool;
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;
use uuid::Uuid;

use crate::bus::Bus;
use crate::models::{RunRow, RunStatus, RUN_COLUMNS};
use crate::sim::{SimParams, Simulation};

const LEASE_TTL: Duration = Duration::from_secs(15);
const LEASE_RENEW_EVERY: Duration = Duration::from_secs(4);
const FLUSH_EVERY_FRAMES: usize = 10;
const CANCEL_CHECK_EVERY: u32 = 4;
const DISPATCH_EVERY: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct Runner {
    inner: Arc<Inner>,
}

struct Inner {
    db: PgPool,
    bus: Bus,
    instance_id: String,
    max_concurrent: usize,
    active: Mutex<HashSet<Uuid>>,
    shutdown: watch::Receiver<bool>,
}

enum Outcome {
    Completed,
    Cancelled,
    /// Shutdown or lost lease: leave the run for another replica.
    Handover,
}

/// Removes the run from the active set even if the task panics.
struct ActiveGuard {
    inner: Arc<Inner>,
    id: Uuid,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.inner.active.lock() {
            set.remove(&self.id);
        }
    }
}

impl Runner {
    pub fn new(
        db: PgPool,
        bus: Bus,
        instance_id: String,
        max_concurrent: usize,
        shutdown: watch::Receiver<bool>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                db,
                bus,
                instance_id,
                max_concurrent: max_concurrent.max(1),
                active: Mutex::new(HashSet::new()),
                shutdown,
            }),
        }
    }

    pub fn active_count(&self) -> usize {
        self.inner.active.lock().map(|s| s.len()).unwrap_or(0)
    }

    pub fn capacity(&self) -> usize {
        self.inner.max_concurrent
    }

    /// Tries to start (or resume) a run on this replica. Returns whether it was claimed.
    pub async fn try_claim(&self, run_id: Uuid) -> anyhow::Result<bool> {
        let stopping = *self.inner.shutdown.borrow();
        if stopping {
            return Ok(false);
        }
        let busy = {
            let set = self.inner.active.lock().expect("active lock poisoned");
            set.contains(&run_id) || set.len() >= self.inner.max_concurrent
        };
        if busy {
            return Ok(false);
        }
        let token = format!("{}:{}", self.inner.instance_id, Uuid::new_v4());
        if !self.inner.bus.try_acquire_lease(run_id, &token, LEASE_TTL).await? {
            return Ok(false);
        }

        let claimed: Option<RunRow> = sqlx::query_as::<_, RunRow>(&format!(
            "UPDATE runs SET status = 'running', instance_id = $2, \
                 started_at = COALESCE(started_at, now()), \
                 resume_count = resume_count + CASE WHEN status = 'running' THEN 1 ELSE 0 END \
             WHERE id = $1 AND status IN ('queued', 'running') \
             RETURNING {RUN_COLUMNS}"
        ))
        .bind(run_id)
        .bind(&self.inner.instance_id)
        .fetch_optional(&self.inner.db)
        .await?;

        let Some(run) = claimed else {
            self.inner.bus.release_lease(run_id, &token).await.ok();
            return Ok(false);
        };

        let inserted = {
            let mut set = self.inner.active.lock().expect("active lock poisoned");
            set.len() < self.inner.max_concurrent && set.insert(run_id)
        };
        if !inserted {
            self.inner.bus.release_lease(run_id, &token).await.ok();
            return Ok(false);
        }

        let inner = self.inner.clone();
        tokio::spawn(async move {
            let _guard = ActiveGuard {
                inner: inner.clone(),
                id: run_id,
            };
            tracing::info!(run_id = %run_id, resume_from = run.current_day, "run claimed");
            let result = execute(&inner, &run, &token).await;
            match result {
                Ok(Outcome::Completed) => tracing::info!(run_id = %run_id, "run completed"),
                Ok(Outcome::Cancelled) => tracing::info!(run_id = %run_id, "run cancelled"),
                Ok(Outcome::Handover) => tracing::info!(run_id = %run_id, "run handed over"),
                Err(e) => {
                    tracing::error!(run_id = %run_id, error = ?e, "run failed");
                    let msg = format!("{e:#}");
                    let _ = sqlx::query(
                        "UPDATE runs SET status = 'failed', error = $2, finished_at = now() \
                         WHERE id = $1 AND instance_id = $3 AND status = 'running'",
                    )
                    .bind(run_id)
                    .bind(&msg)
                    .bind(&inner.instance_id)
                    .execute(&inner.db)
                    .await;
                    let payload = serde_json::json!({"type": "status", "status": "failed", "error": msg});
                    let _ = inner.bus.publish(run_id, &payload.to_string()).await;
                }
            }
            inner.bus.release_lease(run_id, &token).await.ok();
        });
        Ok(true)
    }

    /// Periodically claims queued runs and orphaned running runs.
    pub async fn dispatch_loop(self) {
        let mut shutdown = self.inner.shutdown.clone();
        let mut tick = tokio::time::interval(DISPATCH_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = shutdown.changed() => return,
                _ = tick.tick() => {
                    if let Err(e) = self.dispatch_once().await {
                        tracing::warn!(error = ?e, "dispatch failed");
                    }
                }
            }
        }
    }

    async fn dispatch_once(&self) -> anyhow::Result<()> {
        let free = self.inner.max_concurrent.saturating_sub(self.active_count());
        if free == 0 {
            return Ok(());
        }
        let candidates: Vec<(Uuid,)> =
            sqlx::query_as("SELECT id FROM runs WHERE status IN ('queued', 'running') ORDER BY created_at LIMIT 100")
                .fetch_all(&self.inner.db)
                .await?;
        let mut claimed = 0;
        for (id,) in candidates {
            if claimed >= free {
                break;
            }
            let already_local = self.inner.active.lock().map(|s| s.contains(&id)).unwrap_or(true);
            if already_local {
                continue;
            }
            if self.inner.bus.has_lease(id).await? {
                continue;
            }
            if self.try_claim(id).await? {
                claimed += 1;
            }
        }
        Ok(())
    }

    /// Waits (bounded) for local runs to hand over during shutdown.
    pub async fn drain(&self, timeout: Duration) {
        let start = Instant::now();
        while self.active_count() > 0 && start.elapsed() < timeout {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

async fn flush(inner: &Inner, run_id: Uuid, buffer: &mut Vec<(i32, String)>) -> anyhow::Result<()> {
    if buffer.is_empty() {
        return Ok(());
    }
    let days: Vec<i32> = buffer.iter().map(|(d, _)| *d).collect();
    let frames: Vec<String> = buffer.iter().map(|(_, f)| f.clone()).collect();
    let next_day = days.iter().max().copied().unwrap_or(0) + 1;
    let mut tx = inner.db.begin().await?;
    sqlx::query(
        "INSERT INTO run_frames (run_id, day, frame) \
         SELECT $1, d, f::jsonb FROM UNNEST($2::int4[], $3::text[]) AS t(d, f) \
         ON CONFLICT (run_id, day) DO NOTHING",
    )
    .bind(run_id)
    .bind(&days)
    .bind(&frames)
    .execute(&mut *tx)
    .await
    .context("insert frames")?;
    sqlx::query("UPDATE runs SET current_day = GREATEST(current_day, $2) WHERE id = $1 AND instance_id = $3")
        .bind(run_id)
        .bind(next_day)
        .bind(&inner.instance_id)
        .execute(&mut *tx)
        .await
        .context("update progress")?;
    tx.commit().await?;
    buffer.clear();
    Ok(())
}

async fn execute(inner: &Inner, run: &RunRow, token: &str) -> anyhow::Result<Outcome> {
    let run_id = run.id;
    let params: SimParams = serde_json::from_value(run.params.clone()).context("stored params are invalid")?;
    let mut sim = Simulation::new(params).map_err(|e| anyhow::anyhow!("invalid params: {}", e.join("; ")))?;
    sim.fast_forward(run.current_day.max(0) as u32);

    let status_msg = serde_json::json!({
        "type": "status", "status": RunStatus::Running.as_str(), "day": sim.day(),
    });
    inner.bus.publish(run_id, &status_msg.to_string()).await?;

    let speed = run.speed.clamp(1, 60) as u64;
    let mut ticker = tokio::time::interval(Duration::from_millis(1000 / speed));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut shutdown = inner.shutdown.clone();
    let mut buffer: Vec<(i32, String)> = Vec::with_capacity(FLUSH_EVERY_FRAMES);
    let mut last_renew = Instant::now();
    let mut ticks: u32 = 0;

    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                flush(inner, run_id, &mut buffer).await.ok();
                return Ok(Outcome::Handover);
            }
            _ = ticker.tick() => {}
        }

        if last_renew.elapsed() >= LEASE_RENEW_EVERY {
            if !inner.bus.renew_lease(run_id, token, LEASE_TTL).await? {
                tracing::warn!(run_id = %run_id, "lease lost; stopping without further writes");
                return Ok(Outcome::Handover);
            }
            last_renew = Instant::now();
        }

        ticks = ticks.wrapping_add(1);
        if ticks % CANCEL_CHECK_EVERY == 0 && inner.bus.is_cancel_requested(run_id).await? {
            flush(inner, run_id, &mut buffer).await?;
            sqlx::query(
                "UPDATE runs SET status = 'cancelled', finished_at = now() \
                 WHERE id = $1 AND instance_id = $2 AND status = 'running'",
            )
            .bind(run_id)
            .bind(&inner.instance_id)
            .execute(&inner.db)
            .await?;
            let msg = serde_json::json!({"type": "status", "status": "cancelled", "day": sim.day()});
            inner.bus.publish(run_id, &msg.to_string()).await?;
            return Ok(Outcome::Cancelled);
        }

        let Some(frame) = sim.step() else { break };
        let day = frame.day as i32;
        let frame_json = serde_json::to_string(&frame)?;
        // `day` is placed first so WebSocket sessions can deduplicate cheaply.
        let message = format!(r#"{{"type":"tick","day":{day},"frame":{frame_json}}}"#);
        inner.bus.publish(run_id, &message).await?;
        inner.bus.push_recent(run_id, &frame_json).await?;
        buffer.push((day, frame_json));
        if buffer.len() >= FLUSH_EVERY_FRAMES {
            flush(inner, run_id, &mut buffer).await?;
        }
    }

    flush(inner, run_id, &mut buffer).await?;
    let summary = serde_json::to_value(sim.summary())?;
    let updated = sqlx::query(
        "UPDATE runs SET status = 'completed', summary = $2, finished_at = now(), current_day = total_days \
         WHERE id = $1 AND instance_id = $3 AND status = 'running'",
    )
    .bind(run_id)
    .bind(&summary)
    .bind(&inner.instance_id)
    .execute(&inner.db)
    .await?;
    if updated.rows_affected() == 0 {
        // Another replica took over, or the run was cancelled meanwhile.
        return Ok(Outcome::Handover);
    }
    let msg = serde_json::json!({"type": "status", "status": "completed", "summary": summary});
    inner.bus.publish(run_id, &msg.to_string()).await?;
    Ok(Outcome::Completed)
}
