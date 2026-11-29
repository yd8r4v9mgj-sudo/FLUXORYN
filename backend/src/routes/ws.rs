//! WebSocket stream for one run. Works on any replica:
//! 1. subscribe to the local hub (fed by Redis Pub/Sub) *before* reading history,
//! 2. send `hello` (run metadata) and a `snapshot` (persisted + recent frames),
//! 3. forward live messages, skipping ticks already contained in the snapshot.
//!
//! Server -> client messages: `hello`, `snapshot`, `tick`, `status`, `viewers`, `lagged`, `pong`.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::Response,
};
use futures::{SinkExt, StreamExt};
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

use super::runs::load_run;
use super::ApiPath;
use crate::error::AppResult;
use crate::models::RunRow;
use crate::sim::NODE_NAMES;
use crate::state::AppState;

const TICK_PREFIX: &str = r#"{"type":"tick","day":"#;

/// Extracts the day from a tick message without parsing the whole frame.
pub fn tick_day(msg: &str) -> Option<i64> {
    let rest = msg.strip_prefix(TICK_PREFIX)?;
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    rest[..end].parse().ok()
}

pub async fn run_socket(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<Uuid>,
) -> AppResult<Response> {
    let run = load_run(&state, id).await?;
    Ok(ws
        .max_message_size(64 * 1024)
        .on_upgrade(move |socket| session(socket, state, run)))
}

async fn snapshot(state: &AppState, run_id: Uuid) -> anyhow::Result<(String, i64)> {
    let mut frames: BTreeMap<i64, String> = BTreeMap::new();
    let rows: Vec<(i32, String)> =
        sqlx::query_as("SELECT day, frame::text FROM run_frames WHERE run_id = $1 ORDER BY day")
            .bind(run_id)
            .fetch_all(&state.db)
            .await?;
    for (day, f) in rows {
        frames.insert(day as i64, f);
    }
    for f in state.bus.recent(run_id).await? {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&f) {
            if let Some(day) = v.get("day").and_then(|d| d.as_i64()) {
                frames.entry(day).or_insert(f);
            }
        }
    }
    let last = frames.keys().next_back().copied().unwrap_or(-1);
    let joined = frames.into_values().collect::<Vec<_>>().join(",");
    Ok((format!(r#"{{"type":"snapshot","frames":[{joined}]}}"#), last))
}

async fn session(socket: WebSocket, state: AppState, run: RunRow) {
    let run_id = run.id;
    let (mut tx, mut rx) = socket.split();
    let mut live = state.bus.hub.subscribe(run_id);
    let viewers = state.bus.change_viewers(run_id, 1).await.unwrap_or(1);

    let hello = serde_json::json!({
        "type": "hello",
        "run": run,
        "nodes": NODE_NAMES,
        "viewers": viewers,
        "instance": state.cfg.instance_id,
    });
    let mut last_day = -1i64;
    let ok = async {
        tx.send(Message::Text(hello.to_string())).await?;
        match snapshot(&state, run_id).await {
            Ok((msg, last)) => {
                last_day = last;
                tx.send(Message::Text(msg)).await?;
            }
            Err(e) => tracing::warn!(run_id = %run_id, error = ?e, "snapshot failed"),
        }
        Ok::<_, axum::Error>(())
    }
    .await
    .is_ok();

    if ok {
        let mut heartbeat = tokio::time::interval(Duration::from_secs(25));
        heartbeat.tick().await;
        let mut shutdown = state.shutdown.clone();
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    // 1012 = service restart: the client reconnects elsewhere.
                    let frame = axum::extract::ws::CloseFrame { code: 1012, reason: "server restarting".into() };
                    let _ = tx.send(Message::Close(Some(frame))).await;
                    break;
                }
                msg = live.recv() => match msg {
                    Ok(payload) => {
                        if let Some(day) = tick_day(&payload) {
                            if day <= last_day {
                                continue;
                            }
                            last_day = day;
                        }
                        if tx.send(Message::Text(payload.to_string())).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(n)) => {
                        let msg = format!(r#"{{"type":"lagged","skipped":{n}}}"#);
                        if tx.send(Message::Text(msg)).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                },
                incoming = rx.next() => match incoming {
                    Some(Ok(Message::Text(t))) if t.trim() == "ping" => {
                        if tx.send(Message::Text(r#"{"type":"pong"}"#.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                },
                _ = heartbeat.tick() => {
                    if tx.send(Message::Ping(Vec::new())).await.is_err() {
                        break;
                    }
                }
            }
        }
    }

    drop(live);
    let _ = state.bus.change_viewers(run_id, -1).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_day_parses_prefix_only() {
        assert_eq!(tick_day(r#"{"type":"tick","day":42,"frame":{}}"#), Some(42));
        assert_eq!(tick_day(r#"{"type":"status","status":"running"}"#), None);
        assert_eq!(tick_day(r#"{"type":"tick","day":x}"#), None);
    }
}
