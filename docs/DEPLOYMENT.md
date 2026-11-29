# Deploying FLUXORYN on Railway

The project deploys as four Railway resources from one Git repository:

| Resource | Source | Public domain |
|---|---|---|
| `postgres` | Railway PostgreSQL | no |
| `redis` | Railway Redis | no |
| `api` | `backend/` (Dockerfile) | yes |
| `web` | `frontend/` (Dockerfile) | yes |

> Railway has deprecated per-service Config as Code (`railway.toml` / `railway.json`); new services cannot opt into it. FLUXORYN therefore ships **Infrastructure as Code** in `.railway/railway.ts` instead. Each service builds from its own `Dockerfile`, which Railway detects automatically in the service's root directory.

## 0. Prerequisites

1. Push this repository to GitHub (for example `your-user/fluxoryn`).
2. Connect your GitHub account to Railway (Account → Integrations).
3. Install or upgrade the Railway CLI and run `railway login`.

## Option A: Infrastructure as Code (recommended)

1. In `.railway/railway.ts`, set `GITHUB_REPO` to your repository.
2. Create and link a project:
   ```bash
   railway init --name fluxoryn     # or: railway link
   ```
3. Preview, then apply:
   ```bash
   railway config plan
   railway config apply
   ```
4. Set the two secrets once (they are `preserve()`d, so later applies keep them):
   ```bash
   railway variables --service api --set "JWT_SECRET=$(openssl rand -base64 48)"
   railway variables --service api --set "ADMIN_EMAILS=you@example.com"
   ```
5. Generate public domains for `api` and `web` (dashboard → service → Settings → Networking → Generate Domain, or `railway domain --service api` / `--service web`).
6. Redeploy `web` once so it picks up the API domain (`railway redeploy --service web`).

`FRONTEND_ORIGINS` and `API_BASE_URL` use Railway reference variables (`${{web.RAILWAY_PUBLIC_DOMAIN}}`, `${{api.RAILWAY_PUBLIC_DOMAIN}}`), so custom domains keep working once you attach them. If `railway config plan` rejects reference strings in your CLI version, set those two variables in the dashboard instead.

## Option B: Dashboard

1. **New Project → Deploy PostgreSQL**, then **+ New → Database → Redis**.
2. **+ New → GitHub Repo →** your repo. Name the service `api`. Under Settings set **Root Directory = `backend`**. Health check path: `/health/ready`.
3. Variables for `api`:

   | Variable | Value |
   |---|---|
   | `DATABASE_URL` | `${{Postgres.DATABASE_URL}}` |
   | `REDIS_URL` | `${{Redis.REDIS_URL}}` |
   | `JWT_SECRET` | 48+ random characters (`openssl rand -base64 48`) |
   | `FRONTEND_ORIGINS` | `https://${{web.RAILWAY_PUBLIC_DOMAIN}}` (add custom domains comma-separated) |
   | `ADMIN_EMAILS` | your email (optional) |
   | `LOG_FORMAT` | `json` |

4. **+ New → GitHub Repo →** same repo, name `web`, **Root Directory = `frontend`**, health check `/healthz`, variable `API_BASE_URL = https://${{api.RAILWAY_PUBLIC_DOMAIN}}`.
5. Generate domains for `api` and `web`, then open the `web` domain.
6. Scale: `api` → Settings → Replicas → 2 or more. `web` can also run several replicas.

## Migrations

Migrations are embedded in the binary and run at startup (`RUN_MIGRATIONS=true`). SQLx holds a Postgres advisory lock while migrating, so several replicas starting at once are safe. If you prefer a separate step, set `RUN_MIGRATIONS=false` and configure a pre-deploy command of `/app/fluxoryn migrate` on the `api` service.

New migrations: add `backend/migrations/<timestamp>_<name>.sql`. Never edit an applied migration; SQLx verifies checksums.

## Environment variables

| Variable | Service | Default | Description |
|---|---|---|---|
| `DATABASE_URL` | api | required | Postgres connection string |
| `REDIS_URL` | api | required | Redis connection string |
| `JWT_SECRET` | api | required | ≥ 32 characters |
| `PORT` | api, web | 8080 | Set by Railway |
| `FRONTEND_ORIGINS` | api | empty | CORS allow-list (comma-separated; `https://` assumed if omitted) |
| `ADMIN_EMAILS` | api | empty | Emails that get the admin role on registration |
| `JWT_TTL_HOURS` | api | 168 | Token lifetime |
| `DB_MAX_CONNECTIONS` | api | 10 | Pool size per replica |
| `RUN_MIGRATIONS` | api | true | Apply migrations at startup |
| `MAX_CONCURRENT_RUNS` | api | 16 | Simulations per replica |
| `RUN_RATE_LIMIT_PER_HOUR` | api | 60 | Runs per registered user per hour |
| `GUEST_RUN_RATE_LIMIT_PER_HOUR` | api | 20 | Runs per guest per hour |
| `LOG_FORMAT` | api | json | `json` or `text` |
| `RUST_LOG` | api | info | Tracing filter |
| `INSTANCE_ID` | api | `RAILWAY_REPLICA_ID` or random | Replica identity in logs, leases and health |
| `API_BASE_URL` | web | `http://localhost:8080` | Public API URL (`https://` assumed if no scheme) |
| `WS_BASE_URL` | web | derived | Override the WebSocket URL |

## Verifying a deployment

```bash
curl https://<api-domain>/health/ready      # {"status":"ok","database":true,"redis":true,...}
curl https://<api-domain>/api/meta
curl https://<web-domain>/config.js          # shows the API URL the browser will use
```

Open the web domain in two browsers, start a run in one and join it from the run list in the other: both should show the same day and a viewer count of 2.

**Failover check** (with 2+ api replicas): start a 365-day run at speed 2 and restart the replica that executes it (its id is in `/health/ready` and in logs as `run claimed`). Within about 15 s another replica logs `run claimed` with `resume_from > 0`, the run's `resume_count` increments, and viewers continue after reconnecting.

## Operations

- **Logs**: JSON lines with `run_id`, `instance`, HTTP spans. Filter in Railway Observability.
- **Rollback**: redeploy a previous deployment from the service's Deployments tab. Migrations are forward-only, so keep schema changes backwards compatible for one release.
- **Backups**: enable Railway Postgres backups. Redis holds no durable data; flushing it only interrupts live streams for a few seconds.
- **Data retention**: `run_frames` grows by about 1.5 KB per simulated day. To prune old runs:
  `DELETE FROM runs WHERE finished_at < now() - interval '90 days';` (frames cascade).
- **First build**: the Rust build takes several minutes; Docker layer caching keeps later builds faster. Commit `backend/Cargo.lock` after the first successful build for reproducible dependency versions.
