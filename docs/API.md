# API reference

Base URL: the `api` service, for example `https://api-production-xxxx.up.railway.app`.
All bodies are JSON. Timestamps are ISO-8601 UTC. Ids are UUIDs.

**Errors** always look like:

```json
{ "error": { "code": "validation_failed", "message": "validation failed", "details": ["days must be between 28 and 730"] } }
```

Codes: `bad_request` 400, `unauthorized` 401, `forbidden` 403, `not_found` 404, `conflict` 409, `validation_failed` 422, `rate_limited` 429, `unavailable` 503, `internal` 500.

**Auth**: `Authorization: Bearer <jwt>`. Roles: `guest` < `user` < `admin`.

## Health

| Method | Path | Description |
|---|---|---|
| GET | `/health/live` | Process alive |
| GET | `/health/ready` | 200 if Postgres and Redis are reachable, else 503. Includes instance id and active runs |

## Meta

`GET /api/meta` returns node names, default parameters, limits and policy descriptions.

## Auth

| Method | Path | Auth | Body | Result |
|---|---|---|---|---|
| POST | `/api/auth/guest` | none | – | 201 `{token, user}` (guest) |
| POST | `/api/auth/register` | optional guest token (upgrades in place) | `{email, password (10–128), display_name}` | 201 `{token, user}` |
| POST | `/api/auth/login` | none | `{email, password}` | 200 `{token, user}` |
| GET | `/api/auth/me` | any | – | user |

## Scenarios

| Method | Path | Auth | Notes |
|---|---|---|---|
| GET | `/api/scenarios` | optional | Presets, public scenarios and your own |
| GET | `/api/scenarios/:id` | optional | |
| POST | `/api/scenarios` | user | `{name, description?, params, is_public?, is_preset? (admin)}`; params are validated and normalized |
| PUT | `/api/scenarios/:id` | owner/admin | Presets: admin only |
| DELETE | `/api/scenarios/:id` | owner/admin | 204 |

## Runs

| Method | Path | Auth | Notes |
|---|---|---|---|
| GET | `/api/runs?status=&limit=&mine=` | optional | `status` ∈ queued, running, completed, cancelled, failed, active |
| POST | `/api/runs` | guest+ | `{scenario_id?, params?, speed? (1–60, default 10), label?}`. `params` are deep-merged over the scenario's. 201 with the run (`queued` or `running`) |
| GET | `/api/runs/:id` | none | Includes `summary` once completed |
| GET | `/api/runs/:id/frames?from=&to=` | none | `{run_id, frames: [TickFrame…]}` |
| POST | `/api/runs/:id/cancel` | owner/admin | 200 if it was queued, 202 if signalled to the executing replica |
| DELETE | `/api/runs/:id` | registered owner/admin | Only finished runs |

Example:

```bash
TOKEN=$(curl -s -X POST $API/api/auth/guest | jq -r .token)
curl -s -X POST $API/api/runs -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"scenario_id":"00000000-0000-4000-8000-000000000001","params":{"noise_cv":0.4},"speed":20}'
```

## Enquiries ("Start a Conversation")

| Method | Path | Auth | Notes |
|---|---|---|---|
| POST | `/api/inquiries` | none | `{name, email, company?, role?, topic, message}`; topic ∈ platform, consulting, solutions, broadcast, other. 202 `{status, id}`. 5 per hour per IP; a filled `website` honeypot is acknowledged but not stored |
| GET | `/api/inquiries?limit=` | admin | Newest first (default 100, max 500) |

## WebSocket: `GET /ws/runs/:id`

Connect to any replica. Server → client messages:

| type | Payload | When |
|---|---|---|
| `hello` | `{run, nodes, viewers, instance}` | First message |
| `snapshot` | `{frames: [TickFrame…]}` | Second message: all frames so far |
| `tick` | `{day, frame: TickFrame}` | Each simulated day |
| `status` | `{status, day?, summary?, error?}` | running, completed, cancelled or failed |
| `viewers` | `{count}` | Someone joined or left (across all replicas) |
| `lagged` | `{skipped}` | The client was too slow and frames were dropped |
| `pong` | – | Reply to a text `ping` |

The server sends WebSocket pings every 25 s and closes with code **1012** on shutdown; clients should reconnect and will receive `hello` + `snapshot` again.

### TickFrame

```json
{
  "day": 42, "demand": 118, "factory_capacity": 170,
  "traditional": {
    "nodes": [ { "on_hand": 310, "backlog": 0, "on_order": 260, "demand_in": 118,
                 "shipped": 118, "received": 95, "order": 160, "forecast": 109.2 }, "… 4 nodes" ],
    "kpi": { "fill_rate": 0.998, "avg_inventory": 3510.4, "holding_cost": 73718, "backorder_cost": 20,
             "total_cost": 73738, "stockout_days": 1, "customer_backlog": 0,
             "bullwhip": [1.4, 4.9, 12.1, 88.0] }
  },
  "demand_driven": {
    "nodes": [ { "…": "…", "buffer": { "top_of_red": 150, "top_of_yellow": 350, "top_of_green": 450,
                                     "net_flow": 402, "zone": "green", "adu": 100.3 } } ],
    "kpi": { "…": "…" }
  }
}
```

Node order is always `[Retailer, Distributor, Factory, Supplier]`. `bullwhip` entries are `null` until 8 weeks of history exist.
