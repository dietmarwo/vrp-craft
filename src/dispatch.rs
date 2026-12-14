use std::collections::HashSet;
use std::fmt;
use std::time::{Duration, Instant};

use crate::{
    checker::{check_routes, CheckError, Cost, Fleet},
    engine::{
        improve_dispatch, improve_dispatch_experimental, validate_config, Budget, EngineConfig,
        Publication, SearchStats, SolveError,
    },
    improvement::{make_feasible_until, RepairOutcome},
    instance::Instance,
    solution::Solution,
};

pub(crate) mod packing;
#[path = "starts.rs"]
pub(crate) mod starts;
pub use packing::PackingStats;

#[derive(Clone, Debug)]
pub struct DispatchConfig {
    pub engine: EngineConfig,
    pub fleet: Fleet,
    /// Number of additional fresh constructions after the first one.
    pub max_restarts: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DispatchExperiments {
    /// Attempt bounded packing after all ordinary cold repairs have stalled.
    pub packing_fallback: bool,
    /// Check complete plans at additional boundaries of initial local search.
    pub publication: Publication,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectedStart {
    /// Stable external customer IDs in the previous routes' order. Empty slots are preserved.
    pub routes: Vec<Vec<i64>>,
    /// Current customers absent from the previous routes, in instance order.
    pub unassigned: Vec<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WarmStartStatus {
    NotProvided,
    Accepted,
    Repaired,
    Rejected,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InfeasibilityProof {
    NoVehicles {
        customers: usize,
    },
    NotEnoughCustomers {
        customers: usize,
        required_routes: usize,
    },
    CustomerDemand {
        customer: i64,
        demand: i64,
        capacity: i64,
    },
    TotalDemand {
        demand: i128,
        fleet_capacity: i128,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DispatchStatus {
    Feasible,
    NoFeasibleFound,
    ProvenInfeasible(InfeasibilityProof),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DispatchTimings {
    /// Configuration validation, basic infeasibility checks and start projection.
    pub setup: Duration,
    /// Elapsed time from entry through the first successful independent check.
    pub first_checked_feasible: Option<Duration>,
    /// Elapsed time after setup through initialization, repair and search.
    pub search: Duration,
    pub end_to_end: Duration,
}

#[derive(Clone, Debug)]
pub struct Incumbent {
    pub solution: Solution,
    pub cost: Cost,
    pub iteration: u64,
}

pub struct DispatchResult {
    pub status: DispatchStatus,
    pub best: Option<Incumbent>,
    pub warm_start: WarmStartStatus,
    pub projected_start: Option<ProjectedStart>,
    pub timings: DispatchTimings,
    pub stats: SearchStats,
    pub restarts: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectionError {
    DuplicateCustomer(i64),
    DepotInRoute(i64),
}

impl fmt::Display for ProjectionError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateCustomer(id) => write!(out, "previous plan repeats customer {id}"),
            Self::DepotInRoute(id) => write!(out, "previous plan contains depot {id} in a route"),
        }
    }
}

impl std::error::Error for ProjectionError {}

#[derive(Debug)]
pub enum DispatchError {
    Engine(SolveError),
    Checker(CheckError),
}

impl fmt::Display for DispatchError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Engine(error) => write!(out, "{error}"),
            Self::Checker(error) => {
                write!(out, "dispatch incumbent failed independent check: {error}")
            }
        }
    }
}

impl std::error::Error for DispatchError {}

impl From<SolveError> for DispatchError {
    fn from(error: SolveError) -> Self {
        Self::Engine(error)
    }
}

impl From<CheckError> for DispatchError {
    fn from(error: CheckError) -> Self {
        Self::Checker(error)
    }
}

/// Project a previous plan without assigning current customers to routes.
pub fn project_previous(
    instance: &Instance,
    previous_routes: &[Vec<i64>],
) -> Result<ProjectedStart, ProjectionError> {
    project_previous_until(instance, previous_routes, &mut || false)
        .map(|projected| projected.expect("projection cannot be interrupted"))
}

pub(crate) fn project_previous_until(
    instance: &Instance,
    previous_routes: &[Vec<i64>],
    stop: &mut dyn FnMut() -> bool,
) -> Result<Option<ProjectedStart>, ProjectionError> {
    let mut seen = HashSet::new();
    let mut routes = Vec::with_capacity(previous_routes.len());
    for previous in previous_routes {
        if stop() {
            return Ok(None);
        }
        let mut route = Vec::new();
        for &id in previous {
            if stop() {
                return Ok(None);
            }
            if !seen.insert(id) {
                return Err(ProjectionError::DuplicateCustomer(id));
            }
            match instance.internal_id(id) {
                Some(0) => return Err(ProjectionError::DepotInRoute(id)),
                Some(_) => route.push(id),
                None => {}
            }
        }
        routes.push(route);
    }
    let mut unassigned = Vec::new();
    for node in 1..instance.size() {
        if stop() {
            return Ok(None);
        }
        let id = instance.external_id(node).expect("customer ID exists");
        if !seen.contains(&id) {
            unassigned.push(id);
        }
    }
    Ok(Some(ProjectedStart { routes, unassigned }))
}

/// Solve within a single fleet and budget, emitting each independently checked incumbent.
pub fn solve_dispatch(
    instance: &Instance,
    config: &DispatchConfig,
    previous_routes: Option<&[Vec<i64>]>,
    on_incumbent: impl FnMut(&Incumbent),
) -> Result<DispatchResult, DispatchError> {
    solve_dispatch_experimental(
        instance,
        config,
        previous_routes,
        DispatchExperiments::default(),
        on_incumbent,
    )
    .map(|(result, _)| result)
}

/// Solve with optional construction and publication experiments.
pub fn solve_dispatch_experimental(
    instance: &Instance,
    config: &DispatchConfig,
    previous_routes: Option<&[Vec<i64>]>,
    experiments: DispatchExperiments,
    mut on_incumbent: impl FnMut(&Incumbent),
) -> Result<(DispatchResult, PackingStats), DispatchError> {
    let start = Instant::now();
    validate_config(instance, &config.engine)?;
    let mut stop = || expired(config.engine.budget, start);
    let projected_start = previous_routes.and_then(|routes| {
        project_previous_until(instance, routes, &mut stop)
            .ok()
            .flatten()
    });
    let proof = infeasibility_proof(instance, config.fleet);
    let mut timings = DispatchTimings {
        setup: start.elapsed(),
        ..DispatchTimings::default()
    };
    let mut warm_start = if previous_routes.is_some() {
        WarmStartStatus::Rejected
    } else {
        WarmStartStatus::NotProvided
    };
    let mut stats = SearchStats::default();
    let mut restarts = 0;
    let mut best = None;
    let mut packing = PackingStats::default();

    let status = if let Some(proof) = proof {
        DispatchStatus::ProvenInfeasible(proof)
    } else {
        let mut work = StartWork::default();
        let initial = projected_start
            .as_ref()
            .and_then(|projected| {
                prepare_warm(
                    instance,
                    config,
                    projected,
                    projection_unchanged(previous_routes, projected),
                    &mut work,
                    &mut stop,
                )
            })
            .map(|(solution, status)| {
                warm_start = status;
                solution
            })
            .or_else(|| prepare_cold(instance, config, None, &mut work, &mut stop))
            .or_else(|| {
                if experiments.packing_fallback {
                    work.prepare_packing(instance, config, start, &mut stop)
                } else {
                    None
                }
            });
        stats = work.stats;
        restarts = work.restarts;
        packing = work.packing;
        let checked_start = match initial {
            Some(state) => checked_live_incumbent(instance, config.fleet, 0, &state, &mut stop)?
                .map(|checked| (state, checked)),
            None => None,
        };
        if let Some((initial, checked)) = checked_start {
            best = Some(checked);
            timings.first_checked_feasible = Some(start.elapsed());
            let mut best_time = timings.first_checked_feasible;
            on_incumbent(best.as_ref().unwrap());

            if !stop() {
                let mut check_error = None;
                let mut emit = |iteration, state: &Solution| {
                    let checked = match checked_live_incumbent(
                        instance,
                        config.fleet,
                        iteration,
                        state,
                        &mut || expired(config.engine.budget, start),
                    ) {
                        Ok(Some(checked)) => checked,
                        Ok(None) => return,
                        Err(error) => {
                            check_error = Some(error);
                            return;
                        }
                    };
                    if best
                        .as_ref()
                        .is_none_or(|old| strictly_better(checked.cost, old.cost))
                    {
                        best_time = Some(start.elapsed());
                        on_incumbent(&checked);
                        best = Some(checked);
                    }
                };
                let search = match experiments.publication {
                    Publication::Off => improve_dispatch(
                        instance,
                        &config.engine,
                        initial,
                        config.fleet,
                        &mut stop,
                        &mut emit,
                    ),
                    publication => improve_dispatch_experimental(
                        instance,
                        &config.engine,
                        initial,
                        config.fleet,
                        &mut stop,
                        &mut emit,
                        publication,
                    ),
                }?;
                if let Some(error) = check_error {
                    return Err(error.into());
                }
                stats.merge(search);
            }
            stats.best_iteration = best.as_ref().unwrap().iteration;
            stats.first_feasible_time = timings.first_checked_feasible;
            stats.best_time = best_time;
            DispatchStatus::Feasible
        } else {
            if previous_routes.is_some() {
                warm_start = WarmStartStatus::Rejected;
            }
            DispatchStatus::NoFeasibleFound
        }
    };
    timings.end_to_end = start.elapsed();
    timings.search = timings.end_to_end - timings.setup;
    stats.search_time = timings.search;
    Ok((
        DispatchResult {
            status,
            best,
            warm_start,
            projected_start,
            timings,
            stats,
            restarts,
        },
        packing,
    ))
}

fn checked_live_incumbent(
    instance: &Instance,
    fleet: Fleet,
    iteration: u64,
    state: &Solution,
    stop: &mut dyn FnMut() -> bool,
) -> Result<Option<Incumbent>, CheckError> {
    if stop() {
        return Ok(None);
    }
    let checked = checked_incumbent(instance, fleet, iteration, state)?;
    Ok((!stop()).then_some(checked))
}

pub(crate) fn checked_incumbent(
    instance: &Instance,
    fleet: Fleet,
    iteration: u64,
    state: &Solution,
) -> Result<Incumbent, CheckError> {
    let claimed = (!instance.has_integer_costs()).then_some(Cost::Floating(state.f));
    let checked = check_routes(instance, &state.routes, fleet, claimed)?;
    if let Cost::Integer(objective) = checked.cost {
        if state.f != objective as f64 {
            return Err(CheckError::ObjectiveMismatch {
                computed: checked.cost,
                claimed: Cost::Floating(state.f),
            });
        }
    }
    Ok(Incumbent {
        solution: state.clone(),
        cost: checked.cost,
        iteration,
    })
}

pub(crate) fn strictly_better(current: Cost, best: Cost) -> bool {
    match (current, best) {
        (Cost::Integer(current), Cost::Integer(best)) => current < best,
        (Cost::Floating(current), Cost::Floating(best)) => current < best,
        _ => unreachable!("one objective type per instance"),
    }
}

fn fleet_limit(fleet: Fleet) -> usize {
    match fleet {
        Fleet::AtMost(limit) | Fleet::Exactly(limit) => limit,
    }
}

fn expired(budget: Budget, start: Instant) -> bool {
    matches!(budget, Budget::Time(limit) if start.elapsed() >= limit)
}

pub(crate) fn infeasibility_proof(instance: &Instance, fleet: Fleet) -> Option<InfeasibilityProof> {
    let customers = instance.size() - 1;
    let limit = fleet_limit(fleet);
    if limit == 0 && customers > 0 {
        return Some(InfeasibilityProof::NoVehicles { customers });
    }
    if matches!(fleet, Fleet::Exactly(_)) && customers < limit {
        return Some(InfeasibilityProof::NotEnoughCustomers {
            customers,
            required_routes: limit,
        });
    }
    for (node, &demand) in instance.demand.iter().enumerate().skip(1) {
        if demand > instance.capacity {
            return Some(InfeasibilityProof::CustomerDemand {
                customer: instance.external_id(node).unwrap(),
                demand,
                capacity: instance.capacity,
            });
        }
    }
    let demand = instance.demand.iter().map(|&value| i128::from(value)).sum();
    let fleet_capacity = i128::from(instance.capacity) * limit as i128;
    (demand > fleet_capacity).then_some(InfeasibilityProof::TotalDemand {
        demand,
        fleet_capacity,
    })
}

#[derive(Default)]
pub(crate) struct StartWork {
    pub(crate) stats: SearchStats,
    pub(crate) restarts: usize,
    pub(crate) construction_attempts: usize,
    pub(crate) construction_time: Duration,
    pub(crate) repair_time: Duration,
    pub(crate) detailed: bool,
    /// Every ordinary cold attempt ran through repair and stalled.
    pub(crate) cold_exhausted: bool,
    pub(crate) packing: PackingStats,
}

impl StartWork {
    pub(crate) fn construct<T>(&mut self, construct: impl FnOnce() -> T) -> T {
        let start = self.detailed.then(Instant::now);
        let result = construct();
        self.construction_time += start.map_or(Duration::ZERO, |start| start.elapsed());
        result
    }

    pub(crate) fn repair(
        &mut self,
        instance: &Instance,
        config: &DispatchConfig,
        candidate: &mut Solution,
        stop: &mut dyn FnMut() -> bool,
    ) -> RepairOutcome {
        let start = self.detailed.then(Instant::now);
        let status = repair(instance, config, candidate, &mut self.stats, stop);
        self.repair_time += start.map_or(Duration::ZERO, |start| start.elapsed());
        status
    }

    pub(crate) fn prepare_packing(
        &mut self,
        instance: &Instance,
        config: &DispatchConfig,
        dispatch_start: Instant,
        stop: &mut dyn FnMut() -> bool,
    ) -> Option<Solution> {
        if !self.cold_exhausted || stop() {
            return None;
        }
        let entry = Instant::now();
        let (solution, mut stats) =
            self.construct(|| packing::construct(instance, config.fleet, config.engine.seed, stop));
        stats.remaining = match config.engine.budget {
            Budget::Time(limit) => Some(limit.saturating_sub(entry.duration_since(dispatch_start))),
            Budget::Iterations(_) => None,
        };
        stats.elapsed = entry.elapsed();
        self.packing = stats;
        solution
    }
}

pub(crate) fn projection_unchanged(
    previous_routes: Option<&[Vec<i64>]>,
    projected: &ProjectedStart,
) -> bool {
    projected.unassigned.is_empty() && previous_routes == Some(projected.routes.as_slice())
}

pub(crate) fn prepare_warm(
    instance: &Instance,
    config: &DispatchConfig,
    projected: &ProjectedStart,
    unchanged: bool,
    work: &mut StartWork,
    stop: &mut dyn FnMut() -> bool,
) -> Option<(Solution, WarmStartStatus)> {
    let mut candidate =
        work.construct(|| warm_solution(instance, config.fleet, projected, stop))?;
    if warm_uses_admissible_fleet(instance, config.fleet, &candidate) {
        #[cfg(feature = "repair-profile")]
        crate::repair_profile::warm_bypass();
        candidate.remove_empty(instance);
    } else {
        #[cfg(feature = "repair-profile")]
        crate::repair_profile::site(crate::repair_profile::Site::Warm);
        if work.repair(instance, config, &mut candidate, stop) != RepairOutcome::Feasible {
            return None;
        }
    }
    let identical = unchanged
        && candidate
            .routes
            .iter()
            .filter(|route| !route.is_empty())
            .map(|route| {
                route
                    .iter()
                    .map(|&node| instance.external_id(node).unwrap())
            })
            .zip(projected.routes.iter().filter(|route| !route.is_empty()))
            .all(|(candidate, projected)| candidate.eq(projected.iter().copied()))
        && candidate
            .routes
            .iter()
            .filter(|route| !route.is_empty())
            .count()
            == projected
                .routes
                .iter()
                .filter(|route| !route.is_empty())
                .count();
    let status = if identical {
        WarmStartStatus::Accepted
    } else {
        WarmStartStatus::Repaired
    };
    Some((candidate, status))
}

pub(crate) fn prepare_cold(
    instance: &Instance,
    config: &DispatchConfig,
    first: Option<starts::StartPolicy>,
    work: &mut StartWork,
    stop: &mut dyn FnMut() -> bool,
) -> Option<Solution> {
    cold_from(instance, config, first, work, stop, 0)
}

// Cold attempt zero sorts customers deterministically and never advances ConstructionRng.
// A shared stall therefore resumes at attempt one with the original per-worker seed.
pub(crate) fn cold_from(
    instance: &Instance,
    config: &DispatchConfig,
    first: Option<starts::StartPolicy>,
    work: &mut StartWork,
    stop: &mut dyn FnMut() -> bool,
    start_attempt: usize,
) -> Option<Solution> {
    work.cold_exhausted = false;
    let mut rng = ConstructionRng(config.engine.seed);
    for attempt in start_attempt..=config.max_restarts {
        if stop() {
            return None;
        }
        work.restarts = attempt;
        work.construction_attempts = work.construction_attempts.saturating_add(1);
        let mut candidate = work.construct(|| match first.filter(|_| attempt == 0) {
            Some(policy) => policy.cold(instance, config.fleet, config.engine.seed, stop),
            None => fresh_solution(instance, config.fleet, attempt, &mut rng, stop),
        })?;
        #[cfg(feature = "repair-profile")]
        crate::repair_profile::site(crate::repair_profile::Site::Cold(attempt as u64));
        match work.repair(instance, config, &mut candidate, stop) {
            RepairOutcome::Feasible => return Some(candidate),
            RepairOutcome::Interrupted => return None,
            RepairOutcome::Stalled => {}
        }
    }
    work.cold_exhausted = true;
    None
}

fn repair(
    instance: &Instance,
    config: &DispatchConfig,
    candidate: &mut Solution,
    stats: &mut SearchStats,
    stop: &mut dyn FnMut() -> bool,
) -> RepairOutcome {
    let report = make_feasible_until(
        candidate,
        instance,
        config.engine.varphi,
        config.fleet,
        config.engine.epsilon,
        stop,
    );
    stats.repair_calls += 1;
    stats.accepted_moves += report.moves;
    if report.outcome != RepairOutcome::Feasible {
        stats.failed_repairs += 1;
    }
    report.outcome
}

fn warm_solution(
    instance: &Instance,
    fleet: Fleet,
    projected: &ProjectedStart,
    stop: &mut dyn FnMut() -> bool,
) -> Option<Solution> {
    let limit = fleet_limit(fleet).min(instance.size() - 1);
    let mut routes: Vec<_> = projected
        .routes
        .iter()
        .filter(|route| !route.is_empty())
        .map(|route| {
            route
                .iter()
                .map(|&id| instance.internal_id(id).unwrap())
                .collect::<Vec<_>>()
        })
        .collect();
    if routes.len() > limit || stop() {
        return None;
    }
    let slots = match fleet {
        Fleet::Exactly(limit) => limit,
        Fleet::AtMost(_) => routes
            .len()
            .max(instance.min_number_routes())
            .max(usize::from(limit > 0)),
    };
    routes.resize_with(slots, Vec::new);
    let mut candidate = Solution::from_routes(instance.size(), routes, instance);
    mark_dirty(&mut candidate);
    let mut pending: Vec<_> = projected
        .unassigned
        .iter()
        .map(|&id| instance.internal_id(id).unwrap())
        .collect();
    pending.sort_by_key(|&node| std::cmp::Reverse(instance.demand[node]));
    for node in pending {
        if !insert_best_fit(instance, &mut candidate, node, stop) {
            return None;
        }
    }
    Some(candidate)
}

fn warm_uses_admissible_fleet(instance: &Instance, fleet: Fleet, candidate: &Solution) -> bool {
    let active = candidate
        .routes
        .iter()
        .filter(|route| !route.is_empty())
        .count();
    let fleet_valid = match fleet {
        Fleet::AtMost(limit) => active <= limit,
        Fleet::Exactly(limit) => active == limit,
    };
    fleet_valid
        && (0..candidate.routes.len()).all(|route| candidate.load(route) <= instance.capacity)
}

fn fresh_solution(
    instance: &Instance,
    fleet: Fleet,
    attempt: usize,
    rng: &mut ConstructionRng,
    stop: &mut dyn FnMut() -> bool,
) -> Option<Solution> {
    let customers = instance.size() - 1;
    let min_routes = instance.min_number_routes().max(usize::from(customers > 0));
    let max_routes = fleet_limit(fleet).min(customers);
    let slots = match fleet {
        Fleet::Exactly(limit) => limit,
        Fleet::AtMost(_) if attempt == 0 => min_routes,
        Fleet::AtMost(_) => max_routes,
    };
    let mut solution = Solution::new(instance.size(), slots);
    let mut pending: Vec<_> = (1..instance.size()).collect();
    if attempt > 0 {
        for end in (1..pending.len()).rev() {
            let index = (rng.next() % (end as u64 + 1)) as usize;
            pending.swap(index, end);
        }
    }
    if attempt % 2 == 0 {
        pending.sort_by_key(|&node| std::cmp::Reverse(instance.demand[node]));
    }
    for node in pending {
        if !insert_best_fit(instance, &mut solution, node, stop) {
            return None;
        }
    }
    mark_dirty(&mut solution);
    Some(solution)
}

/// Prefer least spare capacity among fitting routes, then lowest insertion cost.
/// If a customer fits nowhere, leave the least excess for the bounded repair.
fn insert_best_fit(
    instance: &Instance,
    solution: &mut Solution,
    node: usize,
    stop: &mut dyn FnMut() -> bool,
) -> bool {
    let demand = instance.demand[node];
    let mut best = None;
    for route in 0..solution.routes.len() {
        let slack = instance.capacity - solution.load(route) - demand;
        let rank = (slack < 0, slack.unsigned_abs());
        if best.is_some_and(|(best_rank, _, _)| rank > best_rank) {
            continue;
        }
        let depot = solution.depot(route);
        let mut after = depot;
        loop {
            if stop() {
                return false;
            }
            let a = solution.id(after);
            let b = solution.id(solution.next(after));
            let delta = instance.dist(a, node) + instance.dist(node, b) - instance.dist(a, b);
            if best.is_none_or(|(best_rank, best_delta, _)| {
                rank < best_rank || (rank == best_rank && delta < best_delta)
            }) {
                best = Some((rank, delta, after));
            }
            after = solution.next(after);
            if after == depot {
                break;
            }
        }
    }
    if let Some((_, _, after)) = best {
        solution.insert_after(node, after, instance);
        true
    } else {
        false
    }
}

fn mark_dirty(solution: &mut Solution) {
    solution.modified.fill(true);
    solution.node_modified.fill(true);
}

struct ConstructionRng(u64);

impl ConstructionRng {
    fn next(&mut self) -> u64 {
        // SplitMix64 keeps construction restarts reproducible independently of perturbation.
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D049BB133111EB);
        value ^ (value >> 31)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interruption_inside_cold_repair_does_not_enable_packing() {
        let instance = Instance::from_matrix(10, vec![0, 6, 6, 6], vec![vec![0; 4]; 4], 3).unwrap();
        let config = DispatchConfig {
            engine: EngineConfig::default(),
            fleet: Fleet::AtMost(2),
            max_restarts: 0,
        };

        let mut construction_polls = 0;
        assert!(fresh_solution(
            &instance,
            config.fleet,
            0,
            &mut ConstructionRng(config.engine.seed),
            &mut || {
                construction_polls += 1;
                false
            },
        )
        .is_some());
        let mut polls = 0;
        let mut work = StartWork::default();
        let candidate = prepare_cold(&instance, &config, None, &mut work, &mut || {
            polls += 1;
            // Account for the pre-attempt stop check and the construction polls.
            polls == construction_polls + 2
        });
        assert!(candidate.is_none());
        assert_eq!(work.stats.failed_repairs, 1);
        assert!(!work.cold_exhausted);
        assert!(work
            .prepare_packing(&instance, &config, Instant::now(), &mut || false)
            .is_none());
        assert_eq!(work.packing.passes, 0);
    }

    #[test]
    fn checked_incumbent_requires_a_live_budget_after_validation() {
        let instance =
            Instance::from_matrix(10, vec![0, 4], vec![vec![0, 2], vec![2, 0]], 1).unwrap();
        let fleet = Fleet::Exactly(1);
        let candidate = Solution::from_routes(instance.size(), vec![vec![1]], &instance);
        let mut polls = 0;
        let checked = checked_live_incumbent(&instance, fleet, 0, &candidate, &mut || {
            polls += 1;
            polls == 2
        });
        assert!(checked.unwrap().is_none());
        assert_eq!(polls, 2);

        let mut corrupt = candidate;
        corrupt.routes[0].push(1);
        assert!(checked_live_incumbent(&instance, fleet, 0, &corrupt, &mut || false).is_err());
        assert!(
            checked_live_incumbent(&instance, fleet, 0, &corrupt, &mut || true)
                .unwrap()
                .is_none()
        );
    }
}
