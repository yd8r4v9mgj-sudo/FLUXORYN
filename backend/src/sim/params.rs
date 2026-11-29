//! Simulation parameters. Every field has a default, so clients may send partial
//! JSON; unknown fields are rejected to catch typos early.

use serde::{Deserialize, Serialize};

pub const MAX_DAYS: u32 = 730;
pub const MIN_DAYS: u32 = 28;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimParams {
    /// Simulated days (1 tick = 1 day).
    pub days: u32,
    /// RNG seed; identical params + seed => identical run.
    pub seed: u64,
    /// Average end-customer demand per day at the retailer.
    pub base_demand: f64,
    /// Seasonality amplitude as a fraction of base demand (0 = flat).
    pub seasonality: f64,
    /// Length of one seasonal cycle in days.
    pub season_period: u32,
    /// Coefficient of variation of daily demand noise.
    pub noise_cv: f64,
    /// Optional demand shock (promotion, panic buying, ...).
    pub shock: Option<DemandShock>,
    /// Optional capacity disruption at the factory.
    pub disruption: Option<SupplyDisruption>,
    /// Replenishment lead time (days) of each echelon.
    pub lead_times: LeadTimes,
    /// Factory throughput limit per day (units).
    pub factory_capacity: f64,
    /// Holding cost per unit per day (all echelons).
    pub holding_cost: f64,
    /// Backorder cost per unit per day (end customers only).
    pub backorder_cost: f64,
    /// If true, the shock is a planned promotion known in advance and both
    /// policies may adjust for it (forecast uplift vs. DDMRP demand adjustment factor).
    pub known_promotion: bool,
    pub traditional: TraditionalParams,
    pub ddmrp: DdmrpParams,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DemandShock {
    pub start_day: u32,
    pub duration: u32,
    pub multiplier: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SupplyDisruption {
    pub start_day: u32,
    pub duration: u32,
    /// Remaining factory capacity as a fraction (0.3 = 30% of normal).
    pub capacity_factor: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LeadTimes {
    pub retailer: u32,
    pub distributor: u32,
    pub factory: u32,
    pub supplier: u32,
}

/// Classic forecast-driven replenishment: each echelon forecasts the orders it
/// receives (exponential smoothing) and orders up to a forecast-based target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TraditionalParams {
    /// Exponential smoothing factor (higher = reacts faster to recent orders).
    pub alpha: f64,
    /// Safety stock expressed in days of forecast.
    pub safety_days: f64,
    /// Review period in days.
    pub review_days: u32,
    /// Minimum lot size; orders are rounded up to multiples (0 = none).
    pub batch_size: f64,
}

/// Demand Driven MRP buffer settings (Ptak & Smith buffer equations).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DdmrpParams {
    /// Rolling window (days) for average daily usage.
    pub adu_window: u32,
    /// Lead time factor (red base and green sizing).
    pub lead_time_factor: f64,
    /// Variability factor (red safety).
    pub variability_factor: f64,
    /// Imposed or desired order cycle in days (green zone floor).
    pub order_cycle_days: u32,
    /// Minimum order quantity (green zone floor).
    pub moq: f64,
}

impl Default for SimParams {
    fn default() -> Self {
        Self {
            days: 180,
            seed: 42,
            base_demand: 100.0,
            seasonality: 0.10,
            season_period: 91,
            noise_cv: 0.20,
            shock: Some(DemandShock::default()),
            disruption: None,
            lead_times: LeadTimes::default(),
            factory_capacity: 170.0,
            holding_cost: 0.5,
            backorder_cost: 5.0,
            known_promotion: false,
            traditional: TraditionalParams::default(),
            ddmrp: DdmrpParams::default(),
        }
    }
}

impl Default for DemandShock {
    fn default() -> Self {
        Self {
            start_day: 60,
            duration: 14,
            multiplier: 1.6,
        }
    }
}

impl Default for SupplyDisruption {
    fn default() -> Self {
        Self {
            start_day: 70,
            duration: 28,
            capacity_factor: 0.25,
        }
    }
}

impl Default for LeadTimes {
    fn default() -> Self {
        Self {
            retailer: 2,
            distributor: 4,
            factory: 6,
            supplier: 10,
        }
    }
}

impl LeadTimes {
    pub fn as_array(&self) -> [u32; 4] {
        [self.retailer, self.distributor, self.factory, self.supplier]
    }
}

impl Default for TraditionalParams {
    fn default() -> Self {
        Self {
            alpha: 0.25,
            safety_days: 2.0,
            review_days: 1,
            batch_size: 0.0,
        }
    }
}

impl Default for DdmrpParams {
    fn default() -> Self {
        Self {
            adu_window: 21,
            lead_time_factor: 0.5,
            variability_factor: 0.5,
            order_cycle_days: 1,
            moq: 0.0,
        }
    }
}

fn check_range(errors: &mut Vec<String>, name: &str, v: f64, min: f64, max: f64) {
    if !v.is_finite() || v < min || v > max {
        errors.push(format!("{name} must be between {min} and {max}"));
    }
}

impl SimParams {
    /// Validates all parameters, returning every problem found.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut e = Vec::new();
        if self.days < MIN_DAYS || self.days > MAX_DAYS {
            e.push(format!("days must be between {MIN_DAYS} and {MAX_DAYS}"));
        }
        check_range(&mut e, "base_demand", self.base_demand, 1.0, 100_000.0);
        check_range(&mut e, "seasonality", self.seasonality, 0.0, 0.9);
        if self.season_period < 7 || self.season_period > 365 {
            e.push("season_period must be between 7 and 365".into());
        }
        check_range(&mut e, "noise_cv", self.noise_cv, 0.0, 1.0);
        if let Some(s) = &self.shock {
            check_range(&mut e, "shock.multiplier", s.multiplier, 0.0, 5.0);
            if s.duration == 0 || s.duration > MAX_DAYS {
                e.push("shock.duration must be between 1 and 730".into());
            }
            if s.start_day >= self.days {
                e.push("shock.start_day must be before the end of the simulation".into());
            }
        }
        if let Some(d) = &self.disruption {
            check_range(&mut e, "disruption.capacity_factor", d.capacity_factor, 0.0, 1.0);
            if d.duration == 0 || d.duration > MAX_DAYS {
                e.push("disruption.duration must be between 1 and 730".into());
            }
            if d.start_day >= self.days {
                e.push("disruption.start_day must be before the end of the simulation".into());
            }
        }
        for (name, lt) in ["retailer", "distributor", "factory", "supplier"]
            .iter()
            .zip(self.lead_times.as_array())
        {
            if !(1..=60).contains(&lt) {
                e.push(format!("lead_times.{name} must be between 1 and 60"));
            }
        }
        check_range(
            &mut e,
            "factory_capacity",
            self.factory_capacity,
            self.base_demand * 0.5,
            self.base_demand * 100.0,
        );
        check_range(&mut e, "holding_cost", self.holding_cost, 0.0, 1_000.0);
        check_range(&mut e, "backorder_cost", self.backorder_cost, 0.0, 10_000.0);

        let t = &self.traditional;
        check_range(&mut e, "traditional.alpha", t.alpha, 0.01, 1.0);
        check_range(&mut e, "traditional.safety_days", t.safety_days, 0.0, 60.0);
        if !(1..=30).contains(&t.review_days) {
            e.push("traditional.review_days must be between 1 and 30".into());
        }
        check_range(&mut e, "traditional.batch_size", t.batch_size, 0.0, 1_000_000.0);

        let d = &self.ddmrp;
        if !(3..=180).contains(&d.adu_window) {
            e.push("ddmrp.adu_window must be between 3 and 180".into());
        }
        check_range(&mut e, "ddmrp.lead_time_factor", d.lead_time_factor, 0.1, 1.0);
        check_range(&mut e, "ddmrp.variability_factor", d.variability_factor, 0.0, 1.0);
        if !(1..=60).contains(&d.order_cycle_days) {
            e.push("ddmrp.order_cycle_days must be between 1 and 60".into());
        }
        check_range(&mut e, "ddmrp.moq", d.moq, 0.0, 1_000_000.0);

        if e.is_empty() {
            Ok(())
        } else {
            Err(e)
        }
    }
}
