//! Continuous-time dial-a-ride routing with a fixed fleet and paired requests.
//!
//! Node 0 is the start depot. Nodes 1 through `requests` are pickups,
//! the next `requests` nodes are their deliveries in the same order, and
//! node `2 * requests + 1` is the terminal depot.

mod exact;
mod fragments;
mod route;
mod search;

use std::time::Duration;

use route::{schedule, Route};

/// Dense travel times and the constraints for a single homogeneous fleet.
#[derive(Clone, Debug)]
pub struct DarpProblem {
    pub requests: usize,
    pub vehicles: usize,
    pub capacity: usize,
    pub travel: Vec<Vec<f64>>,
    pub windows: Vec<(f64, f64)>,
    pub service: Vec<f64>,
    pub demands: Vec<usize>,
    pub max_ride: Vec<f64>,
    pub max_duration: f64,
}

/// Search limits and optional inputs. The seed and iteration count determine
/// the search when `time_limit` is absent.
#[derive(Clone, Debug)]
pub struct DarpOptions {
    pub seed: u64,
    pub time_limit: Option<Duration>,
    pub iterations: usize,
    pub pool_size: usize,
    pub warm_start: Option<Vec<Vec<usize>>>,
    pub dual_prices: Option<Vec<f64>>,
}

impl Default for DarpOptions {
    fn default() -> Self {
        Self {
            seed: 0,
            time_limit: None,
            iterations: 100,
            pool_size: 8,
            warm_start: None,
            dual_prices: None,
        }
    }
}

/// A used vehicle route, with service starts including both depots.
#[derive(Clone, Debug, PartialEq)]
pub struct DarpRoute {
    pub nodes: Vec<usize>,
    pub starts: Vec<f64>,
    pub cost: f64,
}

/// A complete feasible solution. Cost is total travel time across used vehicles.
#[derive(Clone, Debug, PartialEq)]
pub struct DarpSolution {
    pub routes: Vec<DarpRoute>,
    pub cost: f64,
}

/// Counters for work performed by the search. The neighborhood counters count
/// attempts and `route_checks` counts calls to the exact route scheduler.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DarpStats {
    pub iterations: usize,
    pub route_checks: usize,
    pub insertion_trials: usize,
    pub relocations: usize,
    pub swaps: usize,
    pub chains: usize,
    pub destroy_repairs: usize,
    pub exact_nodes: usize,
    /// Cold fragment constructions started.
    pub fragment_attempts: usize,
    /// Groups merged across all fragment constructions.
    pub fragment_merges: usize,
    /// Links found across matching passes, including discarded covers.
    pub fragment_links: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DarpResult {
    pub best: Option<DarpSolution>,
    pub pool: Vec<DarpSolution>,
    pub stats: DarpStats,
}

impl DarpProblem {
    fn end(&self) -> usize {
        2 * self.requests + 1
    }

    fn pickup(&self, request: usize) -> usize {
        request + 1
    }

    fn delivery(&self, request: usize) -> usize {
        self.requests + request + 1
    }

    fn validate(&self) -> Result<(), String> {
        let size = self
            .requests
            .checked_mul(2)
            .and_then(|value| value.checked_add(2))
            .ok_or("too many DARP requests")?;
        if self.travel.len() != size || self.travel.iter().any(|row| row.len() != size) {
            return Err(format!("travel must be a {size} by {size} matrix"));
        }
        if self.windows.len() != size || self.service.len() != size {
            return Err(format!("windows and service must have {size} entries"));
        }
        if self.demands.len() != self.requests || self.max_ride.len() != self.requests {
            return Err("demands and max_ride must have one entry per request".into());
        }
        if self
            .travel
            .iter()
            .flatten()
            .chain(&self.service)
            .any(|&value| !value.is_finite() || value < 0.0)
        {
            return Err("travel and service must be finite and nonnegative".into());
        }
        if self
            .windows
            .iter()
            .any(|&(lower, upper)| !lower.is_finite() || upper.is_nan() || lower > upper)
        {
            return Err(
                "each window must have a finite lower bound no later than its upper bound".into(),
            );
        }
        if self
            .max_ride
            .iter()
            .chain(std::iter::once(&self.max_duration))
            .any(|&value| value.is_nan() || value < 0.0)
        {
            return Err("max_ride and max_duration must be nonnegative".into());
        }
        Ok(())
    }
}

/// Recompute exact schedules and cost for a complete set of routes. The node
/// lists omit the depots. Empty lists represent unused vehicles.
pub fn evaluate(problem: &DarpProblem, routes: &[Vec<usize>]) -> Result<DarpSolution, String> {
    problem.validate()?;
    evaluate_validated(problem, routes)
}

fn evaluate_validated(
    problem: &DarpProblem,
    routes: &[Vec<usize>],
) -> Result<DarpSolution, String> {
    if routes.iter().filter(|route| !route.is_empty()).count() > problem.vehicles {
        return Err("routes use more vehicles than available".into());
    }
    let mut seen = vec![false; problem.end()];
    let mut result = DarpSolution {
        routes: Vec::new(),
        cost: 0.0,
    };
    for (index, nodes) in routes.iter().enumerate() {
        if nodes.is_empty() {
            continue;
        }
        for &node in nodes {
            if node == 0 || node >= problem.end() {
                return Err(format!("route {index} contains invalid node {node}"));
            }
            if std::mem::replace(&mut seen[node], true) {
                return Err(format!("node {node} occurs more than once"));
            }
        }
        let route = Route::new(problem, nodes.clone());
        let starts = schedule(problem, &route).ok_or_else(|| {
            format!("route {index} has no feasible schedule or violates pairing or capacity")
        })?;
        result.cost += route.cost;
        result.routes.push(DarpRoute {
            nodes: nodes.clone(),
            starts,
            cost: route.cost,
        });
    }
    if let Some(node) = (1..problem.end()).find(|&node| !seen[node]) {
        return Err(format!("node {node} is missing"));
    }
    if !result.cost.is_finite() {
        return Err("solution travel cost is too large to represent".into());
    }
    Ok(result)
}

/// Search for feasible routes by construction, paired local search, and
/// adaptive destroy/repair. An invalid problem or warm start returns an error.
/// A completed search with no feasible incumbent returns `best: None`.
pub fn solve(problem: &DarpProblem, options: &DarpOptions) -> Result<DarpResult, String> {
    solve_internal(problem, options, false)
}

/// Try building a cold incumbent from compatible groups of requests before
/// falling back to paired insertion. Warm starts follow the standard search.
pub fn solve_with_fragments(
    problem: &DarpProblem,
    options: &DarpOptions,
) -> Result<DarpResult, String> {
    solve_internal(problem, options, true)
}

fn solve_internal(
    problem: &DarpProblem,
    options: &DarpOptions,
    use_fragments: bool,
) -> Result<DarpResult, String> {
    problem.validate()?;
    if let Some(limit) = options.time_limit {
        if std::time::Instant::now().checked_add(limit).is_none() {
            return Err("time limit exceeds monotonic clock range".into());
        }
    }
    if let Some(duals) = &options.dual_prices {
        if duals.len() != problem.requests || duals.iter().any(|value| !value.is_finite()) {
            return Err("dual_prices must have one finite entry per request".into());
        }
    }
    let warm = options
        .warm_start
        .as_deref()
        .map(|routes| evaluate_validated(problem, routes))
        .transpose()
        .map_err(|error| format!("invalid warm start: {error}"))?;
    Ok(search::run(problem, options, warm, use_fragments))
}
