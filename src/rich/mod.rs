//! Vehicle-specific routing with time windows, uncertain loads and point or arc services.
//!
//! Each [Plan] contains a route for every physical vehicle. Empty routes cost
//! nothing. [check] reconstructs the route clocks, loads and monetary cost.
//! Use [solve] for bounded search or opt into complete enumeration on small
//! instances. This module does not change the CVRP or VRPDDP algorithms.
//!
//! ```
//! use ails_rust::rich::*;
//! let matrix = vec![vec![0, 2], vec![3, 0]];
//! let problem = Problem {
//!     cost: matrix.clone(), time: matrix,
//!     tasks: vec![Task {
//!         modes: vec![Mode { entry: 1, exit: 1, cost: 0, duration: 1 }],
//!         demand: 4, open: 3, close: 5, eligible: vec![],
//!     }],
//!     vehicles: vec![Vehicle {
//!         depot: 0, capacity: 5, fixed: 6, rate: 2, start: 0, end: 7,
//!     }],
//!     uncertainty: Uncertainty::Budgeted { gamma: 1, deviations: vec![1] },
//! };
//! let options = Options { exact: true, ..Options::default() };
//! let answer = solve(&problem, &options, None).unwrap();
//! assert_eq!(answer.status, "optimal");
//! let audit = check(&problem, &answer.plan.unwrap()).unwrap();
//! assert_eq!((audit.cost, audit.routes[0].finish), (16, 7));
//! ```
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

mod exact;
mod graph;
mod model;
mod search;

pub use graph::{Edge, Network, Traversal};
pub use model::*;

use exact::{MAX_TASKS, MAX_VEHICLES};

/// A deterministic work ceiling and an optional cooperative wall-clock limit.
#[derive(Clone, Debug)]
pub struct Options {
    pub seed: u64,
    pub max_work: u64,
    pub time_limit: Option<Duration>,
    /// Enumerate all feasible route columns and solve a set partitioning
    /// master. The size guard does not guarantee completion within budget.
    pub exact: bool,
    /// Keep restarting the heuristic until the work or time limit instead of
    /// stopping after its fixed restart schedule. The first restarts are the
    /// same as without it, so the result is never worse at equal work. Within
    /// the exact size guard, work left after the restarts and recombination
    /// goes to route enumeration, which may finish early with an optimal plan
    /// (still reported as `feasible`). Ignored in exact mode. Set a finite
    /// work or time limit.
    pub until_limit: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            seed: 0,
            max_work: 100_000,
            time_limit: None,
            exact: false,
            until_limit: false,
        }
    }
}

/// A validated incumbent, if any, and search diagnostics. Only a completed
/// exact run may return `optimal` or `infeasible`.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub plan: Option<Plan>,
    pub cost: Option<i64>,
    pub work: u64,
    pub improvements: u64,
    pub status: &'static str,
    pub stop: &'static str,
}

struct Budget {
    start: Instant,
    limit: u64,
    time: Option<Duration>,
    spent: u64,
}

impl Budget {
    fn new(options: &Options) -> Self {
        Self {
            start: Instant::now(),
            limit: options.max_work,
            time: options.time_limit,
            spent: 0,
        }
    }
    fn elapsed_limit(&self) -> bool {
        self.time.is_some_and(|t| self.start.elapsed() >= t)
    }
    fn stopped(&self) -> bool {
        self.remaining_work() == 0 || self.elapsed_limit()
    }
    fn tick(&mut self) -> bool {
        if self.stopped() {
            return false;
        }
        self.spent += 1;
        true
    }
    fn remaining_work(&self) -> u64 {
        self.limit - self.spent
    }
    fn used(&self) -> u64 {
        self.spent
    }

    // Reserve a share of both limits without starting a second clock.
    fn stage(&mut self, divisor: u32, f: impl FnOnce(&mut Self)) {
        let (limit, time) = (self.limit, self.time);
        self.limit -= self.remaining_work() / u64::from(divisor);
        self.time = time.map(|t| t - t.saturating_sub(self.start.elapsed()) / divisor);
        f(self);
        self.limit = limit;
        self.time = time;
    }
}
type Columns = BTreeMap<u64, (u64, Route)>;

struct Best {
    plan: Option<Plan>,
    cost: Option<i64>,
    improvements: u64,
    pool: Vec<Columns>,
}

fn small(p: &Problem) -> bool {
    p.tasks.len() <= MAX_TASKS && p.vehicles.len() <= MAX_VEHICLES
}

impl Best {
    fn new(p: &Problem) -> Self {
        let count = if small(p) { p.vehicles.len() } else { 0 };
        Self {
            plan: None,
            cost: None,
            improvements: 0,
            pool: vec![BTreeMap::new(); count],
        }
    }

    // Caller supplies the cost of a route just accepted by the evaluator.
    fn remember(&mut self, v: usize, route: &[Visit], cost: i64) {
        if route.is_empty() || self.pool.is_empty() {
            return;
        }
        let mask = route
            .iter()
            .fold(0u64, |mask, visit| mask | (1u64 << visit.task));
        let cols = &mut self.pool[v];
        let cost = cost as u64;
        if cols.get(&mask).is_none_or(|(old, _)| cost < *old) {
            cols.insert(mask, (cost, route.to_vec()));
        }
    }

    fn consider(&mut self, p: &Problem, plan: &[Route]) -> bool {
        let Ok(audit) = check_validated(p, plan) else {
            return false;
        };
        self.accept(plan, audit)
    }

    fn accept(&mut self, plan: &[Route], audit: Audit) -> bool {
        for (v, route) in plan.iter().enumerate() {
            self.remember(v, route, audit.routes[v].cost);
        }
        if self.cost.is_some_and(|c| c <= audit.cost) {
            return false;
        }
        if self.cost.is_some() {
            self.improvements += 1;
        }
        self.plan = Some(plan.to_vec());
        self.cost = Some(audit.cost);
        true
    }
}

/// Run one search. Validate the supplied plan before checking the budget and
/// keep it unless a strictly cheaper checked plan is found. On small inputs
/// heuristic mode reserves a fraction of the budget for route recombination.
pub fn solve(p: &Problem, options: &Options, warm: Option<&[Route]>) -> Result<Outcome, String> {
    let mut budget = Budget::new(options);
    validate(p)?;
    if options.exact && !small(p) {
        return Err(format!(
            "exact search supports at most {MAX_TASKS} tasks and {MAX_VEHICLES} vehicles"
        ));
    }
    let mut best = Best::new(p);
    if let Some(plan) = warm {
        let audit = check_validated(p, plan).map_err(|e| format!("invalid warm start: {e}"))?;
        best.accept(plan, audit);
    }
    let complete = if p.tasks.is_empty() {
        best.consider(p, &vec![vec![]; p.vehicles.len()]);
        options.exact
    } else if budget.stopped() {
        false
    } else if options.exact {
        exact::exact(p, &mut budget, &mut best, true)?
    } else {
        let until_limit = options.until_limit;
        if small(p) {
            budget.stage(8, |b| {
                search::heuristic(p, options.seed, until_limit, b, &mut best)
            });
            if !budget.stopped() {
                exact::recombine(p, &mut budget, &mut best);
            }
            // Insertion can fail if no partial route can return to its depot.
            // Try open prefixes with any remaining work. Proof is opt-in.
            // With `until_limit` the remaining work always goes to enumeration,
            // which can only improve the incumbent.
            if (best.plan.is_none() || until_limit) && !budget.stopped() {
                exact::exact(p, &mut budget, &mut best, false)?;
            }
        } else {
            search::heuristic(p, options.seed, until_limit, &mut budget, &mut best);
        }
        false
    };

    let status = match (complete, best.plan.is_some()) {
        (true, true) => "optimal",
        (true, false) => "infeasible",
        (false, true) => "feasible",
        (false, false) => "no_incumbent",
    };
    let stop = if complete {
        "complete"
    } else if budget.elapsed_limit() {
        "time_limit"
    } else if budget.remaining_work() == 0 {
        "work_limit"
    } else {
        "search_exhausted"
    };
    if let Some(plan) = &best.plan {
        let audited = check_validated(p, plan)?;
        if best.cost != Some(audited.cost) {
            return Err("internal objective mismatch".into());
        }
    }
    Ok(Outcome {
        plan: best.plan,
        cost: best.cost,
        work: budget.used(),
        improvements: best.improvements,
        status,
        stop,
    })
}
