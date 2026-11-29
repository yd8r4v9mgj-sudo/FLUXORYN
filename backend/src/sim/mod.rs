//! Pure, deterministic simulation core. No I/O, no async: easy to test and to
//! run on any replica.
pub mod engine;
pub mod params;
pub mod rng;

pub use engine::{Simulation, Summary, TickFrame, NODE_NAMES};
pub use params::SimParams;
