//! Iterated local search adapted from PyVRP 0.14.1 (a1a9a700e104e).
//! See PYVRP-LICENSE.md for the notices accompanying the adaptation.

use std::time::Duration;

use super::{Route, Solution};

mod controller;
mod descent;
mod elite;
pub(super) use descent::Descent;
mod local;
mod rng;
mod state;

pub(super) use controller::{run, run_elite, run_profile, run_warm};
pub(super) use elite::Exchange;

/// Activity encoding for the iterated local search worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IlsMode {
    /// Visits a customer's delivery and pickup consecutively, in that order.
    Joint,
    /// Schedules deliveries and pickups as independent activities.
    Separate,
}

/// Work and progress of an iterated local search worker.
///
/// Move arrays are ordered as relocate one, relocate two, swap 1↔1,
/// swap 2↔1, swap 2↔2, and swap tails.
#[derive(Debug, Default)]
pub struct IlsTrace {
    pub attempted_moves: [u64; 6],
    pub accepted_moves: [u64; 6],
    pub candidate_positions: u64,
    pub fragment_queries: u64,
    pub cached_fragments: u64,
    pub full_scans: u64,
    pub restricted_scans: u64,
    pub feasible_candidates: u64,
    pub first_feasible: Option<(u64, Duration)>,
    pub best_events: Vec<(u64, Duration, i64)>,
    pub penalty_updates: Vec<(u64, f64, u64)>,
    pub restarts: u64,
    /// Whether the checked warm cover initialized the worker's trajectory.
    pub warm_started: bool,
    /// Number of improved mode-specific covers sent to the other worker.
    pub elite_offers: u64,
    /// Number of covers received from the other worker.
    pub elite_received: u64,
    /// Number of received covers that initialized a new trajectory.
    pub elite_adoptions: u64,
    /// Constructor and restart diagnostics for the warm strategies.
    pub warm: Option<super::warm::Counters>,
    /// Per-operator counters for the optional evolving population.
    pub population: Option<std::collections::BTreeMap<&'static str, u64>>,
    #[cfg(test)]
    pub events: Vec<(usize, usize, usize, i128)>,
}

pub(super) struct IlsOutcome {
    pub best: Solution,
    pub pool: Vec<Route>,
    pub iterations: u64,
    pub accepted: u64,
    pub improvements: u64,
    pub trace: IlsTrace,
}

#[cfg(test)]
mod tests;
