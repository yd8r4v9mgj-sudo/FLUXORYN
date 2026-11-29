//! Redis-backed coordination between stateless replicas:
//!
//! - **Pub/Sub fan-out**: the replica executing a run publishes every tick on
//!   `fluxoryn:run:{id}`. Every replica keeps one pattern subscription and
//!   forwards messages to its locally connected WebSocket clients via an
//!   in-process broadcast hub, so a viewer may be connected to any replica.
//! - **Leases**: a run is executed by exactly one replica, which holds a
//!   renewable lease key. If that replica dies the lease expires and another
//!   replica resumes the run (the engine is deterministic).
//! - **Recent frames**: a short list of the latest frames bridges the gap
//!   between batched database writes and live messages for late joiners.
//! - Cancel flags, viewer counters and rate limits.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use redis::{aio::ConnectionManager, AsyncCommands, Script};
use tokio::sync::{broadcast, watch};
use uuid::Uuid;

const PREFIX: &str = "fluxoryn";
const RECENT_FRAMES: isize = 64;
const KEY_TTL_SECS: i64 = 6 * 3600;

const RENEW_LUA: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
  return redis.call('PEXPIRE', KEYS[1], ARGV[2])
else
  return 0
end"#;

const RELEASE_LUA: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
  return redis.call('DEL', KEYS[1])
else
  return 0
end"#;

pub fn run_channel(id: Uuid) -> String {
    format!("{PREFIX}:run:{id}")
}
fn lease_key(id: Uuid) -> String {
    format!("{PREFIX}:lease:{id}")
}
fn cancel_key(id: Uuid) -> String {
    format!("{PREFIX}:cancel:{id}")
}
fn recent_key(id: Uuid) -> String {
    format!("{PREFIX}:recent:{id}")
}
fn viewers_key(id: Uuid) -> String {
    format!("{PREFIX}:viewers:{id}")
}

/// In-process fan-out from the single Redis subscription to WebSocket sessions.
#[derive(Default)]
pub struct Hub {
    channels: Mutex<HashMap<Uuid, broadcast::Sender<Arc<str>>>>,
}

impl Hub {
    pub fn subscribe(&self, run_id: Uuid) -> broadcast::Receiver<Arc<str>> {
        let mut map = self.channels.lock().expect("hub lock poisoned");
        map.entry(run_id)
            .or_insert_with(|| broadcast::channel(1024).0)
            .subscribe()
    }

    pub fn dispatch(&self, run_id: Uuid, payload: Arc<str>) {
        let map = self.channels.lock().expect("hub lock poisoned");
        if let Some(tx) = map.get(&run_id) {
            let _ = tx.send(payload);
        }
    }

    /// Drops channels without local subscribers.
    pub fn gc(&self) {
        let mut map = self.channels.lock().expect("hub lock poisoned");
        map.retain(|_, tx| tx.receiver_count() > 0);
    }

    pub fn local_channels(&self) -> usize {
        self.channels.lock().map(|m| m.len()).unwrap_or(0)
    }
}

#[derive(Clone)]
pub struct Bus {
    client: redis::Client,
    conn: ConnectionManager,
    pub hub: Arc<Hub>,
    renew: Arc<Script>,
    release: Arc<Script>,
}

impl Bus {
    pub async fn connect(url: &str) -> anyhow::Result<Self> {
        let client = redis::Client::open(url)?;
        let conn = client.get_connection_manager().await?;
        Ok(Self {
            client,
            conn,
            hub: Arc::new(Hub::default()),
            renew: Arc::new(Script::new(RENEW_LUA)),
            release: Arc::new(Script::new(RELEASE_LUA)),
        })
    }

    fn conn(&self) -> ConnectionManager {
        self.conn.clone()
    }

    pub async fn ping(&self) -> redis::RedisResult<()> {
        let mut c = self.conn();
        let pong: String = redis::cmd("PING").query_async(&mut c).await?;
        if pong == "PONG" {
            Ok(())
        } else {
            Err(redis::RedisError::from((
                redis::ErrorKind::ResponseError,
                "unexpected PING reply",
            )))
        }
    }

    /// Publishes a message to all replicas and stores tick frames in the
    /// short "recent" list for late joiners.
    pub async fn publish(&self, run_id: Uuid, message: &str) -> redis::RedisResult<()> {
        let mut c = self.conn();
        let _: () = c.publish(run_channel(run_id), message).await?;
        Ok(())
    }

    pub async fn push_recent(&self, run_id: Uuid, frame_json: &str) -> redis::RedisResult<()> {
        let mut c = self.conn();
        let key = recent_key(run_id);
        let _: () = redis::pipe()
            .rpush(&key, frame_json)
            .ignore()
            .ltrim(&key, -RECENT_FRAMES, -1)
            .ignore()
            .expire(&key, KEY_TTL_SECS)
            .ignore()
            .query_async(&mut c)
            .await?;
        Ok(())
    }

    pub async fn recent(&self, run_id: Uuid) -> redis::RedisResult<Vec<String>> {
        let mut c = self.conn();
        let frames: Vec<String> = c.lrange(recent_key(run_id), 0, -1).await?;
        Ok(frames)
    }

    pub async fn try_acquire_lease(&self, run_id: Uuid, token: &str, ttl: Duration) -> redis::RedisResult<bool> {
        let mut c = self.conn();
        let reply: Option<String> = redis::cmd("SET")
            .arg(lease_key(run_id))
            .arg(token)
            .arg("NX")
            .arg("PX")
            .arg(ttl.as_millis() as u64)
            .query_async(&mut c)
            .await?;
        Ok(reply.is_some())
    }

    /// Extends the lease only if we still own it.
    pub async fn renew_lease(&self, run_id: Uuid, token: &str, ttl: Duration) -> redis::RedisResult<bool> {
        let mut c = self.conn();
        let n: i64 = self
            .renew
            .key(lease_key(run_id))
            .arg(token)
            .arg(ttl.as_millis() as u64)
            .invoke_async(&mut c)
            .await?;
        Ok(n == 1)
    }

    pub async fn release_lease(&self, run_id: Uuid, token: &str) -> redis::RedisResult<()> {
        let mut c = self.conn();
        let _: i64 = self
            .release
            .key(lease_key(run_id))
            .arg(token)
            .invoke_async(&mut c)
            .await?;
        Ok(())
    }

    pub async fn has_lease(&self, run_id: Uuid) -> redis::RedisResult<bool> {
        let mut c = self.conn();
        let exists: bool = c.exists(lease_key(run_id)).await?;
        Ok(exists)
    }

    pub async fn request_cancel(&self, run_id: Uuid) -> redis::RedisResult<()> {
        let mut c = self.conn();
        let _: () = c.set_ex(cancel_key(run_id), "1", KEY_TTL_SECS as u64).await?;
        Ok(())
    }

    pub async fn is_cancel_requested(&self, run_id: Uuid) -> redis::RedisResult<bool> {
        let mut c = self.conn();
        let exists: bool = c.exists(cancel_key(run_id)).await?;
        Ok(exists)
    }

    /// Adjusts the cross-replica viewer counter and broadcasts the new value.
    pub async fn change_viewers(&self, run_id: Uuid, delta: i64) -> redis::RedisResult<i64> {
        let mut c = self.conn();
        let key = viewers_key(run_id);
        let mut n: i64 = c.incr(&key, delta).await?;
        if n < 0 {
            let _: () = c.set(&key, 0).await?;
            n = 0;
        }
        let _: () = c.expire(&key, KEY_TTL_SECS).await?;
        let msg = format!(r#"{{"type":"viewers","count":{n}}}"#);
        self.publish(run_id, &msg).await?;
        Ok(n)
    }

    /// Fixed-window rate limit. Returns `true` if the action is allowed.
    pub async fn rate_limit(&self, key: &str, limit: u32, window_secs: i64) -> redis::RedisResult<bool> {
        let mut c = self.conn();
        let full = format!("{PREFIX}:rl:{key}");
        let n: i64 = c.incr(&full, 1).await?;
        if n == 1 {
            let _: () = c.expire(&full, window_secs).await?;
        }
        Ok(n <= limit as i64)
    }

    /// Keeps one pattern subscription per replica alive and feeds the hub.
    /// Reconnects with backoff; exits when `shutdown` flips to true.
    pub async fn run_subscriber(self, mut shutdown: watch::Receiver<bool>) {
        let pattern = format!("{PREFIX}:run:*");
        let prefix_len = format!("{PREFIX}:run:").len();
        let mut backoff = Duration::from_millis(250);
        loop {
            let stopping = *shutdown.borrow();
            if stopping {
                return;
            }
            match self.client.get_async_pubsub().await {
                Ok(mut pubsub) => {
                    if let Err(e) = pubsub.psubscribe(&pattern).await {
                        tracing::warn!(error = %e, "redis psubscribe failed");
                    } else {
                        tracing::info!(%pattern, "redis subscriber connected");
                        backoff = Duration::from_millis(250);
                        let mut stream = pubsub.on_message();
                        let mut gc = tokio::time::interval(Duration::from_secs(30));
                        loop {
                            tokio::select! {
                                _ = shutdown.changed() => return,
                                _ = gc.tick() => self.hub.gc(),
                                msg = stream.next() => {
                                    let Some(msg) = msg else { break };
                                    let channel = msg.get_channel_name().to_string();
                                    let Ok(run_id) = Uuid::parse_str(channel.get(prefix_len..).unwrap_or("")) else { continue };
                                    match msg.get_payload::<String>() {
                                        Ok(payload) => self.hub.dispatch(run_id, Arc::from(payload)),
                                        Err(e) => tracing::warn!(error = %e, "bad pubsub payload"),
                                    }
                                }
                            }
                        }
                        tracing::warn!("redis subscription stream ended, reconnecting");
                    }
                }
                Err(e) => tracing::warn!(error = %e, "redis pubsub connect failed"),
            }
            tokio::select! {
                _ = shutdown.changed() => return,
                _ = tokio::time::sleep(backoff) => {}
            }
            backoff = (backoff * 2).min(Duration::from_secs(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hub_fans_out_and_collects_garbage() {
        let hub = Hub::default();
        let id = Uuid::new_v4();
        let mut a = hub.subscribe(id);
        let mut b = hub.subscribe(id);
        hub.dispatch(id, Arc::from("hello"));
        assert_eq!(&*a.recv().await.unwrap(), "hello");
        assert_eq!(&*b.recv().await.unwrap(), "hello");
        // Messages for unknown runs are dropped silently.
        hub.dispatch(Uuid::new_v4(), Arc::from("x"));
        drop(a);
        drop(b);
        hub.gc();
        assert_eq!(hub.local_channels(), 0);
    }

    #[test]
    fn channel_names_are_namespaced() {
        let id = Uuid::nil();
        assert_eq!(run_channel(id), "fluxoryn:run:00000000-0000-0000-0000-000000000000");
    }
}
