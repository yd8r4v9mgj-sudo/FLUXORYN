//! Multi-echelon supply chain simulation comparing a traditional,
//! forecast-driven replenishment policy with Demand Driven MRP (DDMRP).
//!
//! Chain (downstream -> upstream): Retailer -> Distributor -> Factory -> Supplier.
//! Both policies face the *same* end-customer demand series every day, so every
//! difference in the results comes from the replenishment logic alone.
//!
//! Daily sequence for each policy chain:
//! 1. Shipments in transit arrive (lead time elapsed).
//! 2. Walking upstream from the retailer, each node receives demand (customer
//!    demand at the retailer, the downstream node's order elsewhere), ships what
//!    it can (factory limited by capacity), and places its own replenishment order.
//! 3. The supplier orders from an unlimited raw-material source.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::params::SimParams;
use super::rng::SimRng;

pub const NODE_COUNT: usize = 4;
pub const NODE_NAMES: [&str; NODE_COUNT] = ["Retailer", "Distributor", "Factory", "Supplier"];
const FACTORY: usize = 2;
/// Order/demand variance is compared over two-week buckets so that DDMRP's
/// deliberate lot sizing (green zone) is not mistaken for amplification.
const BUCKET: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Traditional,
    DemandDriven,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Red,
    Yellow,
    Green,
    Excess,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BufferZones {
    pub top_of_red: f64,
    pub top_of_yellow: f64,
    pub top_of_green: f64,
    pub net_flow: f64,
    pub zone: Zone,
    pub adu: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeFrame {
    pub on_hand: f64,
    pub backlog: f64,
    pub on_order: f64,
    pub demand_in: f64,
    pub shipped: f64,
    pub received: f64,
    pub order: f64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub forecast: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub buffer: Option<BufferZones>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kpis {
    /// Share of customer demand served on the day it occurred (0..1).
    pub fill_rate: f64,
    /// Average total on-hand inventory across all echelons per day.
    pub avg_inventory: f64,
    pub holding_cost: f64,
    pub backorder_cost: f64,
    pub total_cost: f64,
    /// Days with unmet customer demand.
    pub stockout_days: u32,
    pub customer_backlog: f64,
    /// Bullwhip ratio per node: variance of two-week order totals / variance of
    /// two-week customer demand totals. `None` until enough history exists.
    pub bullwhip: Vec<Option<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolicyFrame {
    pub nodes: Vec<NodeFrame>,
    pub kpi: Kpis,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickFrame {
    pub day: u32,
    pub demand: f64,
    pub factory_capacity: f64,
    pub traditional: PolicyFrame,
    pub demand_driven: PolicyFrame,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Improvement {
    /// Positive = DDMRP holds less inventory.
    pub inventory_reduction_pct: f64,
    /// Positive = DDMRP is cheaper.
    pub cost_reduction_pct: f64,
    /// Positive = DDMRP serves more demand on time (percentage points).
    pub fill_rate_delta_pts: f64,
    /// Positive = less order amplification at the supplier.
    pub bullwhip_reduction_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub days: u32,
    pub traditional: Kpis,
    pub demand_driven: Kpis,
    pub improvement: Improvement,
}

#[derive(Debug, Clone)]
struct NodeState {
    on_hand: f64,
    backlog: f64,
    on_order: f64,
    pipeline: VecDeque<f64>,
    lead_time: u32,
    /// Cumulative lead time from this node to the end customer.
    horizon: u32,
    forecast: f64,
    usage: VecDeque<f64>,
    orders: Vec<f64>,
}

#[derive(Debug, Clone)]
struct Chain {
    policy: Policy,
    nodes: Vec<NodeState>,
    cum_demand: f64,
    cum_served: f64,
    cum_inventory: f64,
    holding: f64,
    backorder: f64,
    stockout_days: u32,
    days: u32,
}

/// Rounds to whole units while keeping f64 arithmetic.
fn units(x: f64) -> f64 {
    x.max(0.0).round()
}

fn variance(xs: &[f64]) -> f64 {
    if xs.len() < 2 {
        return 0.0;
    }
    let n = xs.len() as f64;
    let mean = xs.iter().sum::<f64>() / n;
    xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)
}

fn bucketed(xs: &[f64]) -> Vec<f64> {
    xs.chunks_exact(BUCKET).map(|c| c.iter().sum()).collect()
}

/// Bullwhip ratio over full buckets.
fn bullwhip(orders: &[f64], demand: &[f64]) -> Option<f64> {
    let w_orders = bucketed(orders);
    let w_demand = bucketed(demand);
    if w_demand.len() < 4 {
        return None;
    }
    let vd = variance(&w_demand);
    if vd <= f64::EPSILON {
        return None;
    }
    Some(variance(&w_orders) / vd)
}

fn shock_active(params: &SimParams, day: u32) -> bool {
    params
        .shock
        .as_ref()
        .map(|s| day >= s.start_day && day < s.start_day.saturating_add(s.duration))
        .unwrap_or(false)
}

/// Planned uplift visible within `horizon` days, if the promotion is known in advance.
fn planned_factor(params: &SimParams, day: u32, horizon: u32) -> f64 {
    if !params.known_promotion {
        return 1.0;
    }
    match &params.shock {
        Some(s) => {
            let end = s.start_day.saturating_add(s.duration);
            let window_end = day.saturating_add(horizon);
            if day < end && window_end >= s.start_day {
                s.multiplier.max(1.0)
            } else {
                1.0
            }
        }
        None => 1.0,
    }
}

struct Buffer {
    tor: f64,
    toy: f64,
    tog: f64,
    adu: f64,
}

fn ddmrp_buffer(params: &SimParams, node: &NodeState, day: u32) -> Buffer {
    let d = &params.ddmrp;
    let base_adu = if node.usage.is_empty() {
        params.base_demand
    } else {
        node.usage.iter().sum::<f64>() / node.usage.len() as f64
    };
    let adu = base_adu * planned_factor(params, day, node.horizon);
    let dlt = node.lead_time as f64;
    let red_base = adu * dlt * d.lead_time_factor;
    let red = red_base + red_base * d.variability_factor;
    let yellow = adu * dlt;
    let green = (adu * d.order_cycle_days as f64)
        .max(adu * dlt * d.lead_time_factor)
        .max(d.moq);
    Buffer {
        tor: red,
        toy: red + yellow,
        tog: red + yellow + green,
        adu,
    }
}

fn traditional_target(params: &SimParams, node: &NodeState, day: u32) -> f64 {
    let t = &params.traditional;
    let f = node.forecast * planned_factor(params, day, node.horizon);
    f * (node.lead_time as f64 + t.review_days as f64 + t.safety_days)
}

impl Chain {
    fn new(policy: Policy, params: &SimParams) -> Self {
        let lts = params.lead_times.as_array();
        let base = params.base_demand;
        let mut horizon = 0;
        let mut nodes = Vec::with_capacity(NODE_COUNT);
        for &lt in lts.iter() {
            horizon += lt;
            let mut node = NodeState {
                on_hand: 0.0,
                backlog: 0.0,
                on_order: base * lt as f64,
                pipeline: std::iter::repeat(base).take(lt as usize).collect(),
                lead_time: lt,
                horizon,
                forecast: base,
                // Pre-filled with steady-state history so buffers start calm.
                usage: std::iter::repeat(base).take(params.ddmrp.adu_window as usize).collect(),
                orders: Vec::with_capacity(params.days as usize),
            };
            // Steady-state starting inventory for each policy.
            node.on_hand = units(match policy {
                Policy::Traditional => traditional_target(params, &node, u32::MAX) - node.on_order,
                Policy::DemandDriven => {
                    let b = ddmrp_buffer(params, &node, u32::MAX);
                    // Start in the middle of the green zone.
                    (b.toy + b.tog) / 2.0 - node.on_order
                }
            });
            nodes.push(node);
        }
        Self {
            policy,
            nodes,
            cum_demand: 0.0,
            cum_served: 0.0,
            cum_inventory: 0.0,
            holding: 0.0,
            backorder: 0.0,
            stockout_days: 0,
            days: 0,
        }
    }

    fn step(&mut self, params: &SimParams, day: u32, demand: f64, capacity: f64) -> Vec<NodeFrame> {
        // 1. Arrivals.
        let mut received = [0.0; NODE_COUNT];
        for (i, node) in self.nodes.iter_mut().enumerate() {
            let arrived = node.pipeline.pop_front().unwrap_or(0.0);
            node.pipeline.push_back(0.0);
            node.on_hand += arrived;
            node.on_order = (node.on_order - arrived).max(0.0);
            received[i] = arrived;
        }

        // 2. Demand, shipping and ordering, walking upstream.
        let mut frames = Vec::with_capacity(NODE_COUNT);
        let mut incoming = demand;
        for i in 0..NODE_COUNT {
            let demand_in = incoming;
            let prev_backlog = self.nodes[i].backlog;
            let owed = prev_backlog + demand_in;
            let mut ship = self.nodes[i].on_hand.min(owed);
            if i == FACTORY {
                ship = ship.min(capacity);
            }
            ship = ship.max(0.0);
            {
                let node = &mut self.nodes[i];
                node.on_hand -= ship;
                node.backlog = owed - ship;
            }

            if i == 0 {
                // Backlog is served first (FIFO); the rest serves today's demand.
                let served_new = (ship - prev_backlog).clamp(0.0, demand_in);
                self.cum_demand += demand_in;
                self.cum_served += served_new;
                if self.nodes[0].backlog > 0.5 {
                    self.stockout_days += 1;
                }
            } else {
                // Ship downstream; arrives after the downstream node's lead time.
                let down = &mut self.nodes[i - 1];
                let slot = down.pipeline.len() - 1;
                down.pipeline[slot] += ship;
            }

            let (order, forecast, buffer) = self.place_order(params, i, day, demand_in);
            self.nodes[i].orders.push(order);
            self.nodes[i].on_order += order;
            if i == NODE_COUNT - 1 {
                // Raw-material source is unlimited: the order ships in full.
                let node = &mut self.nodes[i];
                let slot = node.pipeline.len() - 1;
                node.pipeline[slot] += order;
            }

            let node = &self.nodes[i];
            frames.push(NodeFrame {
                on_hand: node.on_hand,
                backlog: node.backlog,
                on_order: node.on_order,
                demand_in,
                shipped: ship,
                received: received[i],
                order,
                forecast,
                buffer,
            });
            incoming = order;
        }

        // 3. Costs and inventory.
        let total_on_hand: f64 = self.nodes.iter().map(|n| n.on_hand).sum();
        self.cum_inventory += total_on_hand;
        self.holding += total_on_hand * params.holding_cost;
        self.backorder += self.nodes[0].backlog * params.backorder_cost;
        self.days += 1;
        frames
    }

    fn place_order(
        &mut self,
        params: &SimParams,
        i: usize,
        day: u32,
        demand_in: f64,
    ) -> (f64, Option<f64>, Option<BufferZones>) {
        let adu_window = params.ddmrp.adu_window as usize;
        let node = &mut self.nodes[i];
        node.usage.push_back(demand_in);
        while node.usage.len() > adu_window {
            node.usage.pop_front();
        }
        match self.policy {
            Policy::Traditional => {
                let t = &params.traditional;
                node.forecast = t.alpha * demand_in + (1.0 - t.alpha) * node.forecast;
                let review = t.review_days.max(1);
                let order = if day % review == 0 {
                    let target = traditional_target(params, node, day);
                    let position = node.on_hand + node.on_order - node.backlog;
                    let mut q = (target - position).max(0.0);
                    if t.batch_size > 0.0 && q > 0.0 {
                        q = (q / t.batch_size).ceil() * t.batch_size;
                    }
                    units(q)
                } else {
                    0.0
                };
                (order, Some(node.forecast), None)
            }
            Policy::DemandDriven => {
                let b = ddmrp_buffer(params, node, day);
                // Net flow = on hand + on order - qualified (past due) demand.
                let nfp = node.on_hand + node.on_order - node.backlog;
                let order = if nfp <= b.toy { units(b.tog - nfp) } else { 0.0 };
                let zone = if nfp <= b.tor {
                    Zone::Red
                } else if nfp <= b.toy {
                    Zone::Yellow
                } else if nfp <= b.tog {
                    Zone::Green
                } else {
                    Zone::Excess
                };
                (
                    order,
                    None,
                    Some(BufferZones {
                        top_of_red: b.tor,
                        top_of_yellow: b.toy,
                        top_of_green: b.tog,
                        net_flow: nfp,
                        zone,
                        adu: b.adu,
                    }),
                )
            }
        }
    }

    fn kpis(&self, demand_history: &[f64]) -> Kpis {
        let days = self.days.max(1) as f64;
        Kpis {
            fill_rate: if self.cum_demand > 0.0 {
                self.cum_served / self.cum_demand
            } else {
                1.0
            },
            avg_inventory: self.cum_inventory / days,
            holding_cost: self.holding,
            backorder_cost: self.backorder,
            total_cost: self.holding + self.backorder,
            stockout_days: self.stockout_days,
            customer_backlog: self.nodes[0].backlog,
            bullwhip: self.nodes.iter().map(|n| bullwhip(&n.orders, demand_history)).collect(),
        }
    }
}

/// A running simulation. Call [`Simulation::step`] once per tick.
#[derive(Debug, Clone)]
pub struct Simulation {
    params: SimParams,
    rng: SimRng,
    day: u32,
    demand_history: Vec<f64>,
    traditional: Chain,
    demand_driven: Chain,
}

impl Simulation {
    pub fn new(params: SimParams) -> Result<Self, Vec<String>> {
        params.validate()?;
        Ok(Self {
            rng: SimRng::new(params.seed),
            day: 0,
            demand_history: Vec::with_capacity(params.days as usize),
            traditional: Chain::new(Policy::Traditional, &params),
            demand_driven: Chain::new(Policy::DemandDriven, &params),
            params,
        })
    }

    pub fn params(&self) -> &SimParams {
        &self.params
    }

    /// Next day to be simulated (0-based); equals the number of completed days.
    pub fn day(&self) -> u32 {
        self.day
    }

    pub fn is_finished(&self) -> bool {
        self.day >= self.params.days
    }

    fn demand_for(&mut self, day: u32) -> f64 {
        let p = &self.params;
        let season = 1.0 + p.seasonality * (2.0 * std::f64::consts::PI * day as f64 / p.season_period as f64).sin();
        let shock = if shock_active(p, day) {
            p.shock.as_ref().map(|s| s.multiplier).unwrap_or(1.0)
        } else {
            1.0
        };
        let noise = 1.0 + p.noise_cv * self.rng.normal();
        units(p.base_demand * season * shock * noise.max(0.0))
    }

    fn capacity_for(&self, day: u32) -> f64 {
        let p = &self.params;
        let factor = p
            .disruption
            .as_ref()
            .filter(|d| day >= d.start_day && day < d.start_day.saturating_add(d.duration))
            .map(|d| d.capacity_factor)
            .unwrap_or(1.0);
        p.factory_capacity * factor
    }

    /// Advances one day. Returns `None` once the configured horizon is reached.
    pub fn step(&mut self) -> Option<TickFrame> {
        if self.is_finished() {
            return None;
        }
        let day = self.day;
        let demand = self.demand_for(day);
        let capacity = self.capacity_for(day);
        self.demand_history.push(demand);
        let params = self.params.clone();
        let t_nodes = self.traditional.step(&params, day, demand, capacity);
        let d_nodes = self.demand_driven.step(&params, day, demand, capacity);
        self.day += 1;
        Some(TickFrame {
            day,
            demand,
            factory_capacity: capacity,
            traditional: PolicyFrame {
                nodes: t_nodes,
                kpi: self.traditional.kpis(&self.demand_history),
            },
            demand_driven: PolicyFrame {
                nodes: d_nodes,
                kpi: self.demand_driven.kpis(&self.demand_history),
            },
        })
    }

    /// Fast-forwards without producing frames (used to resume a run on another replica).
    pub fn fast_forward(&mut self, to_day: u32) {
        while self.day < to_day && !self.is_finished() {
            self.step();
        }
    }

    pub fn summary(&self) -> Summary {
        let t = self.traditional.kpis(&self.demand_history);
        let d = self.demand_driven.kpis(&self.demand_history);
        let pct = |a: f64, b: f64| {
            if a.abs() > f64::EPSILON {
                (a - b) / a * 100.0
            } else {
                0.0
            }
        };
        let bw = match (
            t.bullwhip.last().copied().flatten(),
            d.bullwhip.last().copied().flatten(),
        ) {
            (Some(a), Some(b)) => Some(pct(a, b)),
            _ => None,
        };
        Summary {
            days: self.day,
            improvement: Improvement {
                inventory_reduction_pct: pct(t.avg_inventory, d.avg_inventory),
                cost_reduction_pct: pct(t.total_cost, d.total_cost),
                fill_rate_delta_pts: (d.fill_rate - t.fill_rate) * 100.0,
                bullwhip_reduction_pct: bw,
            },
            traditional: t,
            demand_driven: d,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::params::{DemandShock, SupplyDisruption};

    fn run(params: SimParams) -> (Vec<TickFrame>, Summary) {
        let mut sim = Simulation::new(params).expect("valid params");
        let mut frames = Vec::new();
        while let Some(f) = sim.step() {
            frames.push(f);
        }
        let s = sim.summary();
        (frames, s)
    }

    #[test]
    fn deterministic_for_same_seed() {
        let (a, _) = run(SimParams::default());
        let (b, _) = run(SimParams::default());
        assert_eq!(a, b);
    }

    #[test]
    fn different_seeds_differ() {
        let (a, _) = run(SimParams::default());
        let (b, _) = run(SimParams {
            seed: 7,
            ..SimParams::default()
        });
        assert!(a.iter().zip(&b).any(|(x, y)| x.demand != y.demand));
    }

    #[test]
    fn produces_exactly_configured_days() {
        let (frames, s) = run(SimParams {
            days: 60,
            shock: None,
            ..SimParams::default()
        });
        assert_eq!(frames.len(), 60);
        assert_eq!(frames.last().unwrap().day, 59);
        assert_eq!(s.days, 60);
    }

    #[test]
    fn no_negative_quantities_and_kpis_in_range() {
        let params = SimParams {
            disruption: Some(SupplyDisruption::default()),
            ..SimParams::default()
        };
        let (frames, _) = run(params);
        for f in &frames {
            for pf in [&f.traditional, &f.demand_driven] {
                assert!((0.0..=1.0).contains(&pf.kpi.fill_rate));
                for n in &pf.nodes {
                    assert!(n.on_hand >= -1e-9, "on_hand {}", n.on_hand);
                    assert!(n.backlog >= -1e-9);
                    assert!(n.on_order >= -1e-9);
                    assert!(n.order >= 0.0 && n.shipped >= 0.0);
                }
            }
        }
    }

    #[test]
    fn factory_never_exceeds_capacity() {
        let params = SimParams {
            disruption: Some(SupplyDisruption::default()),
            ..SimParams::default()
        };
        let (frames, _) = run(params);
        for f in &frames {
            assert!(f.traditional.nodes[FACTORY].shipped <= f.factory_capacity + 1e-9);
            assert!(f.demand_driven.nodes[FACTORY].shipped <= f.factory_capacity + 1e-9);
        }
    }

    /// Units are conserved: initial stock + raw material in = final stock +
    /// in-transit + delivered to customers.
    #[test]
    fn conservation_of_units() {
        let params = SimParams::default();
        let mut sim = Simulation::new(params).unwrap();
        let initial: f64 = sim
            .traditional
            .nodes
            .iter()
            .map(|n| n.on_hand + n.pipeline.iter().sum::<f64>())
            .sum();
        let mut raw_in = 0.0;
        let mut delivered = 0.0;
        while let Some(f) = sim.step() {
            raw_in += f.traditional.nodes[NODE_COUNT - 1].order;
            delivered += f.traditional.nodes[0].shipped;
        }
        let end: f64 = sim
            .traditional
            .nodes
            .iter()
            .map(|n| n.on_hand + n.pipeline.iter().sum::<f64>())
            .sum();
        assert!((initial + raw_in - delivered - end).abs() < 1e-6);
    }

    #[test]
    fn traditional_amplifies_demand_upstream() {
        let (_, s) = run(SimParams {
            days: 365,
            ..SimParams::default()
        });
        let bw = &s.traditional.bullwhip;
        let retail = bw[0].unwrap();
        let supplier = bw[3].unwrap();
        assert!(supplier > retail, "supplier {supplier} retail {retail}");
        assert!(supplier > 2.0, "expected visible bullwhip, got {supplier}");
    }

    #[test]
    fn demand_driven_beats_traditional_on_default_scenario() {
        let (_, s) = run(SimParams {
            days: 365,
            ..SimParams::default()
        });
        let i = &s.improvement;
        assert!(i.inventory_reduction_pct > 0.0, "{i:?}");
        assert!(i.cost_reduction_pct > 0.0, "{i:?}");
        assert!(i.fill_rate_delta_pts > -0.5, "{i:?}");
        assert!(i.bullwhip_reduction_pct.unwrap() > 0.0, "{i:?}");
    }

    #[test]
    fn demand_driven_wins_across_seeds() {
        let mut wins = 0;
        for seed in 1..=10 {
            let (_, s) = run(SimParams {
                seed,
                days: 270,
                ..SimParams::default()
            });
            if s.improvement.cost_reduction_pct > 0.0 {
                wins += 1;
            }
        }
        assert!(wins >= 8, "DDMRP cheaper in only {wins}/10 seeds");
    }

    #[test]
    fn known_promotion_raises_ddmrp_buffers_before_shock() {
        let shock = DemandShock {
            start_day: 80,
            duration: 10,
            multiplier: 2.0,
        };
        let base = SimParams {
            shock: Some(shock.clone()),
            noise_cv: 0.0,
            seasonality: 0.0,
            ..SimParams::default()
        };
        let known = SimParams {
            known_promotion: true,
            ..base.clone()
        };
        let (f_unknown, _) = run(base);
        let (f_known, _) = run(known);
        // Each echelon looks ahead over its cumulative lead time to the customer:
        // the supplier (22 days) reacts by day 60, the retailer (2 days) only by day 78.
        let tog = |f: &Vec<TickFrame>, day: usize, node: usize| {
            f[day].demand_driven.nodes[node].buffer.as_ref().unwrap().top_of_green
        };
        assert!(tog(&f_known, 60, 3) > tog(&f_unknown, 60, 3) * 1.5);
        assert!(tog(&f_known, 78, 0) > tog(&f_unknown, 78, 0) * 1.5);
        assert_eq!(tog(&f_known, 70, 0), tog(&f_unknown, 70, 0));
    }

    #[test]
    fn fast_forward_matches_stepping() {
        let mut a = Simulation::new(SimParams::default()).unwrap();
        let mut b = Simulation::new(SimParams::default()).unwrap();
        for _ in 0..50 {
            a.step();
        }
        b.fast_forward(50);
        assert_eq!(a.step(), b.step());
    }

    #[test]
    fn invalid_params_rejected() {
        let p = SimParams {
            days: 5,
            base_demand: -1.0,
            ..SimParams::default()
        };
        let errs = Simulation::new(p).unwrap_err();
        assert!(errs.len() >= 2);
    }
}
