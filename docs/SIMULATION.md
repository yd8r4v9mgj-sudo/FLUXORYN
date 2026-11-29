# Simulation model

The engine (`backend/src/sim`) is pure Rust with no I/O and a built-in deterministic RNG (SplitMix64 + Box-Muller). Identical parameters and seed always produce identical frames, which is what makes cross-replica resume possible.

## Chain and daily sequence

Echelons, downstream → upstream: **Retailer (0) → Distributor (1) → Factory (2) → Supplier (3)**. The supplier orders from an unlimited raw-material source.

Each simulated day, for each policy chain:

1. In-transit shipments whose lead time has elapsed arrive (`on_hand += arrived`, `on_order −= arrived`).
2. Walking upstream from the retailer, each node:
   - receives demand: customer demand at the retailer, otherwise the order just placed by its downstream neighbour;
   - ships `min(on_hand, backlog + demand)` (backlog first, FIFO); the factory is additionally limited by its daily capacity;
   - places its own replenishment order according to its policy.
3. Costs accrue: holding cost on all on-hand stock; backorder cost on unmet customer demand.

Shipments arrive after the receiving node's lead time. `on_order` covers everything ordered but not yet received, including quantities the upstream node still owes.

## Customer demand

```
demand(t) = round( base × (1 + seasonality × sin(2πt / period)) × shock(t) × max(0, 1 + noise_cv × N(0,1)) )
```

`shock(t)` is the multiplier during the shock window, else 1. A **factory disruption** multiplies factory capacity by `capacity_factor` during its window.

## Traditional policy (forecast push)

```
forecast ← α × demand_in + (1 − α) × forecast
target    = forecast × planned_uplift × (lead_time + review_days + safety_days)
position  = on_hand + on_order − backlog
order     = max(0, target − position)          (on review days; optional lot size)
```

Each echelon forecasts *the orders it receives*, not end-customer demand. A rise in demand raises the forecast **and** the target, so the order exceeds the demand change: the classic bullwhip mechanism.

## Demand-driven policy (DDMRP)

Every echelon holds a decoupled buffer. With `ADU` = average daily usage over a rolling window and `DLT` = the node's lead time:

```
red_base   = ADU × DLT × LTF
red        = red_base × (1 + VF)
yellow     = ADU × DLT
green      = max(ADU × order_cycle, ADU × DLT × LTF, MOQ)
TOR = red,  TOY = red + yellow,  TOG = TOY + green

net_flow = on_hand + on_order − qualified_demand(backlog)
if net_flow ≤ TOY: order = TOG − net_flow
```

The ADU window starts pre-filled with steady-state history.

**Planned promotions** (`known_promotion = true`): both policies may plan for the shock. Traditional applies the multiplier to its forecast, DDMRP applies it as a demand adjustment factor to ADU. Each echelon starts adjusting once the promotion falls within its cumulative lead time to the customer. This keeps the comparison fair.

## KPIs (cumulative, reported every tick)

| KPI | Definition |
|---|---|
| Fill rate | Share of customer demand served on the day it occurred |
| Average inventory | Mean of total on-hand stock across all echelons per day |
| Holding / backorder / total cost | Σ on-hand × holding cost; Σ customer backlog × backorder cost |
| Stockout days | Days with unmet customer demand |
| Bullwhip ratio (per node) | Var(14-day order totals) ÷ Var(14-day customer demand totals); needs at least 4 buckets |

Two-week buckets keep DDMRP's deliberate lot sizing (green zone) from being mistaken for amplification.

`Summary.improvement` reports the inventory and cost reduction (%), fill-rate delta (percentage points) and bullwhip reduction at the supplier (%), DDMRP vs. traditional.

## What the model shows, honestly

Results from the default parameters (verified by the engine's test suite):

- **Calm demand**: both policies perform similarly; on short horizons DDMRP can even hold slightly more stock. The "Steady business" preset is the control case.
- **Volatility, shocks, long lead times**: the traditional chain's supplier sees order variance tens to hundreds of times the customer's; DDMRP cuts that amplification by roughly 40–95% and typically needs roughly 5–65% less inventory at equal or near-equal fill rate.
- **Capacity disruption**: both chains suffer similar service losses (the constraint is physical); DDMRP recovers with less excess stock afterwards.

## Simplifications

- One product, a serial chain, no transport capacity limits, no lost sales (backorders only).
- No information delay between placing and receiving an order.
- Policies use textbook parameters; real implementations add adjustments (spike horizons, dynamic zones, sales and operations planning). Parameters are adjustable in the API.

## Parameters

See `SimParams` in `backend/src/sim/params.rs` or `GET /api/meta` (`defaults`). All fields are optional on input; unknown fields are rejected; every field is range-checked.
