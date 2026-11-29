# FLUXORYN

**Orchestrating the Autonomous Supply Chain.**

The FLUXORYN website (Home, Platform, Consulting, Solutions, Broadcast, Perspectives, Company, Start a Conversation) plus the **Simulation Lab** at `/lab`: live proof of demand-driven decisions.

FLUXORYN is a public web application that runs real-time, shared simulations of a four-echelon supply chain (Supplier → Factory → Distributor → Retailer → Customers). Each simulation runs two chains side by side on the **same customer demand**:

| | Traditional (forecast push) | Demand-driven (DDMRP) |
|---|---|---|
| Signal | Each echelon forecasts the *orders it receives* (exponential smoothing) | Actual consumption (ADU) and the net flow position |
| Replenishment | Order up to `forecast × (lead time + review + safety days)` | Order up to top-of-green when net flow ≤ top-of-yellow |
| Typical result | Bullwhip: order swings amplify upstream | Decoupled buffers absorb variability |

Visitors watch an animated flow of goods and orders, live KPI cards (fill rate, inventory, cost, bullwhip ratio) and charts. Every run is public and shareable: everyone watching a run sees the same simulation in real time, from any backend replica.

## Features

- **Real-time simulation** streamed over WebSockets (1–60 simulated days per second).
- **Animated visualization**: material particles, order arcs, inventory gauges, DDMRP red/yellow/green buffer zones with a net-flow marker, plus four live charts.
- **Multi-user**: shared live runs, a viewer counter, deep links (`#run=<id>`), and late joiners catch up instantly.
- **Persistent results**: every simulated day is stored, so finished runs replay from the database.
- **Horizontal scaling**: stateless replicas coordinate through Redis Pub/Sub and leases. If a replica dies mid-run, another resumes the run (the engine is deterministic).
- **Auth**: one-click guest identity for the public, registered accounts (Argon2id + JWT) for saving scenarios, and an admin role for presets.
- **Five curated scenarios**: demand spike, steady business (the control case), planned promotion, factory disruption, volatile market.

## Repository layout

```
backend/            Rust (Axum, Tokio, SQLx, redis-rs): API, WebSockets, runner, engine
  src/sim/          Pure deterministic simulation engine (no I/O)
  migrations/       SQLx migrations (schema + presets), embedded in the binary
  tests/api.rs      End-to-end tests against real Postgres + Redis
frontend/           Static site served by nginx (clean URLs, no build step in the container)
  src/              Page sources + shared layout; `python3 tools/build_pages.py` writes public/*.html
  public/           Generated pages, css/site.css (brand system), styles.css (Lab), assets/ (logo)
  public/js/        site, hero animation, contact form, Lab app, flow animation, charts, API/WebSocket clients
  tests/            node:test unit tests
.railway/railway.ts Railway Infrastructure-as-Code (api, web, Postgres, Redis)
docker-compose.yml  Full local stack with two backend replicas
docs/               Architecture, API, simulation model, deployment
```

## Quick start (local)

```bash
cp .env.example .env            # only needed when running the backend outside Docker
docker compose up --build
open http://localhost:5173
```

This starts Postgres, Redis, **two** backend replicas (`:8080`, `:8081`) and the frontend. To see failover, start a long run, then `docker compose stop api-1`: `api-2` resumes the run within about 15 seconds and viewers reconnect automatically.

Without Docker:

```bash
# backend (needs Rust stable, Postgres 14+, Redis 6+)
cd backend && cp ../.env.example .env && set -a && . ./.env && set +a
cargo run                        # migrations run automatically

# frontend
cd frontend && npm run serve     # http://localhost:5173 (uses public/config.js)
```

## Editing website pages

Edit `frontend/src/pages/*.html` (front matter on top) or `frontend/src/layout.html`, then run `python3 frontend/tools/build_pages.py` and commit both the sources and the generated `public/*.html`. Brand colours live at the top of `frontend/public/css/site.css`.

## Tests

```bash
cd backend && cargo test                         # unit tests (engine, auth, routing helpers)
TEST_DATABASE_URL=postgres://... TEST_REDIS_URL=redis://... cargo test --test api   # end-to-end
cd frontend && npm test                          # node:test unit tests
```

CI (`.github/workflows/ci.yml`) runs fmt, clippy, all tests with Postgres and Redis service containers, and builds both Docker images.

## Deployment

See [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) for step-by-step Railway instructions (Infrastructure as Code or dashboard).

## Documentation

- [Architecture](docs/ARCHITECTURE.md): services, scaling, failover, data model, security
- [Simulation model](docs/SIMULATION.md): equations, KPIs, assumptions and limits
- [API reference](docs/API.md): REST and WebSocket protocol
- [Deployment](docs/DEPLOYMENT.md): Railway, environment variables, operations

## License

MIT
