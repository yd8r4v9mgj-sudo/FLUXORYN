# Architecture

```
            ┌──────────────┐  HTTPS (static)   ┌─────────────────────────┐
 Browser ──▶│  web (nginx) │                   │ api replica 1..N (Rust) │
    │       └──────────────┘                   │  Axum HTTP + WebSocket  │
    │  REST /api/*, WS /ws/runs/:id  ─────────▶│  Runner (sim tasks)     │
    │                                          │  Hub (local fan-out)    │
    │                                          └───┬───────────────┬─────┘
    │                                              │ SQLx          │ redis-rs
    │                                       ┌──────▼─────┐  ┌──────▼──────┐
    │                                       │ PostgreSQL │  │    Redis    │
    │                                       │ users,     │  │ Pub/Sub,    │
    │                                       │ scenarios, │  │ leases,     │
    │                                       │ runs,      │  │ recent      │
    │                                       │ run_frames │  │ frames,     │
    │                                       └────────────┘  │ rate limits │
    │                                                       └─────────────┘
```

| Service | Technology | Role |
|---|---|---|
| `web` | nginx 1.27 + static ES modules | UI; runtime config (`/config.js`) generated from `API_BASE_URL` at container start |
| `api` | Rust, Axum 0.7, Tokio, SQLx 0.8, redis-rs 0.27, Serde, Tracing | REST API, WebSockets, simulation execution, auth |
| PostgreSQL | Railway Postgres | Durable state: users, scenarios, runs, per-day frames |
| Redis | Railway Redis | Cross-replica messaging and coordination (no durable data) |
| Migrations | SQLx migrator embedded in the binary | Applied at startup under a Postgres advisory lock, or via `fluxoryn migrate` |
| Auth | JWT (HS256) + Argon2id | Guest / user / admin roles |

## Statelessness and horizontal scaling

No request or WebSocket depends on which replica serves it.

1. **Run creation**: `POST /api/runs` inserts a `queued` row, then tries to claim it locally. If this replica is full (`MAX_CONCURRENT_RUNS`), the run stays queued and the **dispatcher** on any replica (every 3 s) claims it.
2. **Claiming = lease**: `SET fluxoryn:lease:{run} <token> NX PX 15000`. The owner renews it every 4 s with a compare-and-set Lua script. All DB writes by the owner are fenced with `WHERE instance_id = $me`.
3. **Execution**: the owner steps the engine at the run's speed and, per tick:
   - `PUBLISH fluxoryn:run:{id}` with `{"type":"tick","day":N,"frame":{...}}`
   - pushes the frame to `fluxoryn:recent:{id}` (last 64 frames)
   - buffers frames and flushes every 10 days into `run_frames` (one batched `INSERT … UNNEST`).
4. **Fan-out**: every replica keeps **one** `PSUBSCRIBE fluxoryn:run:*` connection and forwards messages into an in-process broadcast hub keyed by run id. WebSocket sessions subscribe to the hub, so viewers on any replica receive the same stream.
5. **Late joiners**: a session subscribes first, then sends a snapshot (DB frames + recent Redis frames, deduplicated by day), then forwards live ticks newer than the snapshot. Nothing is missed or duplicated.
6. **Failover**: if a replica crashes or is redeployed, its lease expires (or is released on SIGTERM). The dispatcher on another replica finds a `running` run without a lease, claims it, re-simulates silently up to `current_day` (the engine is deterministic for a given params + seed), and continues publishing. `resume_count` records this. Ticks re-published after a resume are deduplicated client-side.
7. **Graceful shutdown**: on SIGTERM, runners flush and release leases, WebSockets close with code 1012, and the browser reconnects (exponential backoff with jitter) to a healthy replica.

### Capacity notes

- Services run in Railway's Amsterdam region (ams). Each replica executes up to `MAX_CONCURRENT_RUNS` simulations; a run costs microseconds of CPU per tick, so the limit is mostly about DB write rate (one batched insert per 10 days per run).
- Because each replica pattern-subscribes to all runs, Pub/Sub traffic grows with *total* live runs × replicas. This is fine for hundreds of concurrent live runs. Beyond that, switch the hub to per-run `SUBSCRIBE` on demand (the hub already knows which runs have local viewers).
- Postgres connections: `replicas × DB_MAX_CONNECTIONS` must stay below the Postgres limit.
- Backpressure: at most 500 queued runs globally; per-user and per-IP rate limits in Redis.

## Data model

```
users(id, email?, password_hash?, display_name, role guest|user|admin, created_at, last_seen_at)
scenarios(id, owner_id?, name, description, params jsonb, is_preset, is_public, sort_order, ...)
runs(id, scenario_id?, owner_id?, label, params jsonb, status, speed, total_days,
     current_day, instance_id, resume_count, summary jsonb, error, created_at, started_at, finished_at)
run_frames(run_id, day, frame jsonb)  PK (run_id, day)
```

- All ids are UUIDv4 generated in Rust; all timestamps are `timestamptz` in UTC.
- `runs.params` is the fully normalized parameter set (all defaults filled in), so a run is reproducible even if defaults change later.
- Run status lifecycle: `queued → running → completed | cancelled | failed`.

## Security

- Passwords: Argon2id (default parameters), hashed on a blocking thread.
- Tokens: HS256 JWT with `sub`, `role`, `exp`; accepted as `Authorization: Bearer` or `?token=` (WebSocket handshakes only need it for future private streams; all runs are public today).
- Authorization: anonymous users can read; guests can start runs; registered users can save scenarios; owners or admins can cancel or delete; only admins manage presets.
- Rate limits (Redis fixed window): guest creation 30/h per IP, registration 10/h per IP, login 10/15 min per IP+email, runs per user per hour (configurable).
- Input validation: every simulation parameter is range-checked; unknown fields are rejected; request bodies are capped at 64 KiB; WebSocket messages at 64 KiB.
- CORS allow-list from `FRONTEND_ORIGINS`; nginx sends CSP, `X-Frame-Options: DENY`, `nosniff`, Referrer-Policy and Permissions-Policy.
- The backend container runs as an unprivileged user.

## Observability

- Structured JSON logs (`LOG_FORMAT=json`) via `tracing`, HTTP request spans via `tower-http`.
- `/health/live` (process up) and `/health/ready` (Postgres + Redis reachable, plus active runs, capacity, instance id).
