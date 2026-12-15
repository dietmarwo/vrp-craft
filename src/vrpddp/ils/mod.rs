//! Iterated local search adapted from PyVRP 0.14.1 (a1a9a700e104e).
//! See PYVRP-LICENSE.md for the notices accompanying the adaptation.

use std::time::Duration;

use super::{Route, Solution};

mod controller;
mod local;
mod rng;
mod state;

pub(super) use controller::{run, run_profile};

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
