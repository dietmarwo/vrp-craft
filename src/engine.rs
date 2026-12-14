mod control;
mod perturbation;
mod random;
mod selector;
mod trace;

use std::fmt;
use std::time::{Duration, Instant};

use crate::{
    checker::Fleet,
    improvement::{
        local_search_observed_until, local_search_reference_until, local_search_until,
        make_feasible_reference_until, make_feasible_until, LocalCheckpoint, RepairOutcome,
    },
    instance::Instance,
    selectors::{SelectionError, Selector, SelectorParameters},
    solution::Solution,
};

use control::{Control, Omega};
use perturbation::Operator;
use random::JavaRandom;
use selector::SelectorRun;
use trace::Trace;
pub use trace::TraceEvent;

#[derive(Clone, Copy, Debug)]
pub enum Budget {
    Iterations(u64),
    /// Positive deadlines are checked during construction, repair, local search
    /// and between perturbation phases. A zero budget still builds the initial solution.
    Time(Duration),
}

/// Optional checked publication checkpoints in the initial dispatch local search.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Publication {
    #[default]
    Off,
    /// Offer an improvement after the complete intra-route sweep.
    Sweep,
    /// Offer improvements after the sweep and selected committed inter-route moves.
    Moves,
    /// Diagnose the initial sweep by offering improvements after every fourth searched route.
    Routes,
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub seed: u64,
    pub budget: Budget,
    pub gamma: u64,
    pub varphi: usize,
    pub d_min: f64,
    pub d_max: f64,
    pub eta_min: f64,
    pub eta_max: f64,
    pub epsilon: f64,
    pub target: Option<f64>,
    pub selector: Option<Selector>,
    pub selector_parameters: Option<SelectorParameters>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            seed: 0,
            budget: Budget::Iterations(1000),
            gamma: 30,
            varphi: 40,
            d_min: 15.0,
            d_max: 30.0,
            eta_min: 0.01,
            eta_max: 1.0,
            epsilon: 0.01,
            target: None,
            selector: None,
            selector_parameters: None,
        }
    }
}

pub struct SolveResult {
    pub best: Solution,
    pub iterations: u64,
    pub best_iteration: u64,
    pub failed_repairs: u64,
    pub stats: SearchStats,
}

#[derive(Clone, Debug, Default)]
pub struct SearchStats {
    pub iterations: u64,
    pub best_iteration: u64,
    pub failed_repairs: u64,
    pub accepted_moves: u64,
    pub repair_calls: u64,
    pub selector_calls: u64,
    pub selector_fallbacks: u64,
    pub selector_failure: Option<SelectionError>,
    pub selector_time: Duration,
    /// Elapsed since engine entry. Fixed-fleet initialization is measured by dispatch.
    pub first_feasible_time: Option<Duration>,
    /// Elapsed since engine entry.
    pub best_time: Option<Duration>,
    /// Elapsed after the first feasible solution, including any initial local search.
    pub search_time: Duration,
}

impl SearchStats {
    pub(crate) fn merge(&mut self, work: Self) {
        self.iterations += work.iterations;
        self.failed_repairs += work.failed_repairs;
        self.accepted_moves += work.accepted_moves;
        self.repair_calls += work.repair_calls;
        self.selector_calls += work.selector_calls;
        self.selector_fallbacks += work.selector_fallbacks;
        if self.selector_failure.is_none() {
            self.selector_failure = work.selector_failure;
        }
        self.selector_time += work.selector_time;
        self.search_time += work.search_time;
    }
}

/// Fixed-fleet search progress. Phase times are collected with detailed profiling enabled.
#[derive(Clone, Debug, Default)]
pub struct SearchProfile {
    pub initial_local_time: Duration,
    pub local_time: Duration,
    pub repair_time: Duration,
    pub selector_time: Duration,
    pub completed_iterations: u64,
    pub max_stagnant_iterations: u64,
    pub imports: u64,
    pub improving_imports: u64,
}

pub(crate) struct SearchBoundary<'a> {
    pub(crate) stagnant: u64,
    pub(crate) reference: &'a Solution,
    pub(crate) can_import: bool,
}

pub(crate) type BoundaryHook<'a> = dyn FnMut(SearchBoundary<'_>) -> Option<Solution> + 'a;

pub(crate) struct DispatchInstrumentation<'a> {
    pub(crate) profile: &'a mut SearchProfile,
    pub(crate) detailed: bool,
    pub(crate) boundary: Option<&'a mut BoundaryHook<'a>>,
    pub(crate) allow_imports: bool,
    pub(crate) after_initial_local: Option<&'a mut dyn FnMut(&Solution)>,
    pub(crate) initial_best: Option<&'a Solution>,
}

const STAGNANT_ITERATIONS: u64 = 100;
const MAX_IMPORTS: u64 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SolveError {
    InvalidConfig,
    InitialRepairFailed,
    UnsupportedCosts,
    DeadlineBeforeFeasible,
}

impl fmt::Display for SolveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig => out.write_str("invalid AILS-II configuration"),
            Self::UnsupportedCosts => out.write_str(
                "AILS-II search requires symmetric costs within its reference objective range",
            ),
            Self::DeadlineBeforeFeasible => {
                out.write_str("time budget expired before a feasible solution was found")
            }
            Self::InitialRepairFailed => out.write_str("no feasible initial solution found"),
        }
    }
}

impl std::error::Error for SolveError {}

pub fn solve(instance: &Instance, config: &EngineConfig) -> Result<SolveResult, SolveError> {
    solve_impl(instance, config, None)
}

/// Replayable phase events use internal customer IDs and preserve route orientation and order.
/// Their best phase tracks Java's comparison snapshot. The returned incumbent also considers
/// the feasible solution found at initialization.
pub fn solve_traced(
    instance: &Instance,
    config: &EngineConfig,
    mut trace: impl FnMut(TraceEvent),
) -> Result<SolveResult, SolveError> {
    solve_impl(instance, config, Some(&mut trace))
}

pub(crate) fn validate_config(
    instance: &Instance,
    config: &EngineConfig,
) -> Result<(), SolveError> {
    if config.gamma == 0
        || config.varphi == 0
        || ![
            config.d_min,
            config.d_max,
            config.eta_min,
            config.eta_max,
            config.epsilon,
        ]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
        || config.d_min > config.d_max
        || config.eta_min > config.eta_max
        || config.target.is_some_and(|target| !target.is_finite())
        || config
            .selector
            .is_some_and(|selector| !selector.is_available())
        || config
            .selector_parameters
            .is_some_and(|params| config.selector.map(Selector::name) != Some(params.base()))
        || instance.size() > i32::MAX as usize
    {
        return Err(SolveError::InvalidConfig);
    }
    let maximum_objective = 2.0 * instance.size().saturating_sub(1) as f64 * instance.largest_dist;
    if !instance.is_symmetric() || maximum_objective > i32::MAX as f64 {
        return Err(SolveError::UnsupportedCosts);
    }
    Ok(())
}

fn solve_impl(
    instance: &Instance,
    config: &EngineConfig,
    write: Option<&mut dyn FnMut(TraceEvent)>,
) -> Result<SolveResult, SolveError> {
    let start = Instant::now();
    validate_config(instance, config)?;
    if instance
        .demand
        .iter()
        .any(|&demand| demand > instance.capacity)
    {
        return Err(SolveError::InitialRepairFailed);
    }
    let deadline = matches!(config.budget, Budget::Time(limit) if !limit.is_zero());
    let mut stop =
        || deadline && matches!(config.budget, Budget::Time(limit) if start.elapsed() >= limit);
    let mut trace = Trace {
        iteration: 0,
        write,
    };
    let mut construct_rng = JavaRandom::new(config.seed.wrapping_add(1));
    let fleet = Fleet::AtMost(instance.max_number_routes());
    let limit = adjacency_limit(instance, config);
    let mut reference = construct(instance, &mut construct_rng, &mut trace, &mut stop)
        .ok_or(SolveError::DeadlineBeforeFeasible)?;
    trace.state("construct", &reference);
    move_phase(0, "repair");
    let repaired = make_feasible_reference_until(
        &mut reference,
        instance,
        limit,
        fleet,
        config.epsilon,
        &mut stop,
    );
    match repaired.outcome {
        RepairOutcome::Feasible => {}
        RepairOutcome::Stalled => return Err(SolveError::InitialRepairFailed),
        RepairOutcome::Interrupted => return Err(SolveError::DeadlineBeforeFeasible),
    }
    if stop() {
        return Err(SolveError::DeadlineBeforeFeasible);
    }
    let feasible_time = start.elapsed();
    let mut stats = SearchStats {
        accepted_moves: repaired.moves,
        repair_calls: 1,
        first_feasible_time: Some(feasible_time),
        best_time: Some(feasible_time),
        ..SearchStats::default()
    };
    trace.state("repair", &reference);
    let mut best = reference.clone();
    move_phase(0, "local");
    let improved = local_search_reference_until(
        &mut reference,
        instance,
        limit,
        fleet,
        config.epsilon,
        &mut stop,
    );
    stats.accepted_moves += improved.moves;
    if improved.completed && !stop() {
        trace.state("local", &reference);
        stats.best_time = Some(start.elapsed());
        best = reference.clone();
    } else {
        reference = best.clone();
    }
    trace.state("reference", &reference);
    trace.state("best", &reference);
    let mut ignore = |_: u64, _: &Solution| {};
    let mut search = Search {
        instance,
        config,
        fleet,
        start,
        trace,
        stop: &mut stop,
        emit: &mut ignore,
        reference_phases: true,
        report_repaired: deadline,
        stats,
        instrumentation: None,
        last_import: 0,
        import_pending: false,
    };
    let best = search.run(reference, best);
    search.stats.search_time = start.elapsed().saturating_sub(feasible_time);
    let stats = search.stats;
    Ok(SolveResult {
        best,
        iterations: stats.iterations,
        best_iteration: stats.best_iteration,
        failed_repairs: stats.failed_repairs,
        stats,
    })
}

pub(crate) fn improve_dispatch(
    instance: &Instance,
    config: &EngineConfig,
    initial: Solution,
    fleet: Fleet,
    stop: &mut dyn FnMut() -> bool,
    emit: &mut dyn FnMut(u64, &Solution),
) -> Result<SearchStats, SolveError> {
    improve_dispatch_experimental(
        instance,
        config,
        initial,
        fleet,
        stop,
        emit,
        Publication::Off,
    )
}

pub(crate) fn improve_dispatch_experimental(
    instance: &Instance,
    config: &EngineConfig,
    initial: Solution,
    fleet: Fleet,
    stop: &mut dyn FnMut() -> bool,
    emit: &mut dyn FnMut(u64, &Solution),
    publication: Publication,
) -> Result<SearchStats, SolveError> {
    improve_dispatch_impl(
        instance,
        config,
        initial,
        fleet,
        stop,
        emit,
        None,
        publication,
    )
}

pub(crate) fn improve_dispatch_profiled(
    instance: &Instance,
    config: &EngineConfig,
    initial: Solution,
    fleet: Fleet,
    stop: &mut dyn FnMut() -> bool,
    emit: &mut dyn FnMut(u64, &Solution),
    instrumentation: DispatchInstrumentation<'_>,
) -> Result<SearchStats, SolveError> {
    improve_dispatch_profiled_experimental(
        instance,
        config,
        initial,
        fleet,
        stop,
        emit,
        instrumentation,
        Publication::Off,
    )
}

pub(crate) fn improve_dispatch_profiled_experimental(
    instance: &Instance,
    config: &EngineConfig,
    initial: Solution,
    fleet: Fleet,
    stop: &mut dyn FnMut() -> bool,
    emit: &mut dyn FnMut(u64, &Solution),
    instrumentation: DispatchInstrumentation<'_>,
    publication: Publication,
) -> Result<SearchStats, SolveError> {
    improve_dispatch_impl(
        instance,
        config,
        initial,
        fleet,
        stop,
        emit,
        Some(instrumentation),
        publication,
    )
}

fn improve_dispatch_impl(
    instance: &Instance,
    config: &EngineConfig,
    mut initial: Solution,
    fleet: Fleet,
    stop: &mut dyn FnMut() -> bool,
    emit: &mut dyn FnMut(u64, &Solution),
    instrumentation: Option<DispatchInstrumentation<'_>>,
    publication: Publication,
) -> Result<SearchStats, SolveError> {
    let start = Instant::now();
    validate_config(instance, config)?;
    let mut best = instrumentation
        .as_ref()
        .and_then(|hooks| hooks.initial_best)
        .filter(|retained| retained.f < initial.f)
        .unwrap_or(&initial)
        .clone();
    let mut search = Search {
        instance,
        config,
        fleet,
        start,
        trace: Trace {
            iteration: 0,
            write: None,
        },
        stop,
        emit,
        reference_phases: false,
        report_repaired: true,
        stats: SearchStats {
            best_time: Some(Duration::ZERO),
            ..SearchStats::default()
        },
        instrumentation,
        last_import: 0,
        import_pending: false,
    };
    if !(search.stop)() {
        let phase_start = search.detailed().then(Instant::now);
        let phase_trace = PhaseTrace::start();
        if let Some(trace) = phase_trace {
            trace.record("initial_local_start", &initial, 0, 0);
        }
        // Keep interim offers separate from search's best state and target checks.
        let local_start_cost = best.f;
        let mut snapshot_cost = local_start_cost;
        let mut observe =
            |checkpoint, candidate: &Solution, moves, stop: &mut dyn FnMut() -> bool| {
                let (phase, count, enabled) = match checkpoint {
                    LocalCheckpoint::IntraRoute(routes) => (
                        "initial_intra_routes",
                        routes as u64,
                        publication == Publication::Routes,
                    ),
                    LocalCheckpoint::IntraSweep => (
                        "initial_intra_sweep_end",
                        0,
                        matches!(publication, Publication::Sweep | Publication::Moves),
                    ),
                    LocalCheckpoint::InterMove(committed) => (
                        "initial_inter_committed",
                        committed,
                        publication == Publication::Moves,
                    ),
                };
                if let Some(trace) = phase_trace {
                    trace.record(phase, candidate, moves, count);
                }
                if enabled
                    && candidate.f < snapshot_cost
                    && candidate.f - local_start_cost < -config.epsilon
                    && !stop()
                    && offer_initial_snapshot(instance, fleet, candidate, stop, search.emit)
                {
                    snapshot_cost = candidate.f;
                }
            };
        let local = local_search_observed_until(
            &mut initial,
            instance,
            adjacency_limit(instance, config),
            fleet,
            config.epsilon,
            search.stop,
            (publication != Publication::Off || phase_trace.is_some()).then_some(&mut observe),
        );
        if let Some(trace) = phase_trace {
            let phase = if local.completed {
                "initial_local_end"
            } else {
                "initial_local_interrupted"
            };
            trace.record(phase, &initial, local.moves, 0);
        }
        if let Some(start) = phase_start {
            search
                .instrumentation
                .as_mut()
                .unwrap()
                .profile
                .initial_local_time = start.elapsed();
        }
        search.stats.accepted_moves += local.moves;
        if local.completed && !(search.stop)() {
            search.consider_incumbent(&initial, &mut best);
            if let Some(after_local) = search
                .instrumentation
                .as_mut()
                .and_then(|hooks| hooks.after_initial_local.as_mut())
            {
                after_local(&initial);
            }
            search.run_with_phase_trace(initial, best, phase_trace);
        }
    }
    search.stats.search_time = start.elapsed();
    Ok(search.stats)
}

fn offer_initial_snapshot(
    instance: &Instance,
    fleet: Fleet,
    candidate: &Solution,
    stop: &mut dyn FnMut() -> bool,
    emit: &mut dyn FnMut(u64, &Solution),
) -> bool {
    if candidate.routes.iter().any(Vec::is_empty) {
        if matches!(fleet, Fleet::Exactly(_)) {
            return false;
        }
        let mut snapshot = candidate.clone();
        snapshot.remove_empty(instance);
        if !stop() {
            emit(0, &snapshot);
            return true;
        }
    } else if !stop() {
        emit(0, candidate);
        return true;
    }
    false
}

#[derive(Clone, Copy)]
struct PhaseTrace(Instant);

impl PhaseTrace {
    fn start() -> Option<Self> {
        (std::env::var_os("VRP_PHASE_TRACE").as_deref() == Some(std::ffi::OsStr::new("1")))
            .then(|| Self(Instant::now()))
    }

    fn record(self, phase: &str, candidate: &Solution, moves: u64, checkpoint: u64) {
        eprintln!(
            "vrp-phase thread={:?} phase={phase} elapsed_us={} cost={} moves={moves} checkpoint={checkpoint}",
            std::thread::current().id(),
            self.0.elapsed().as_micros(),
            candidate.f,
        );
    }
}

struct Search<'a, 'trace, 'hooks> {
    instance: &'a Instance,
    config: &'a EngineConfig,
    fleet: Fleet,
    start: Instant,
    trace: Trace<'trace>,
    stop: &'a mut dyn FnMut() -> bool,
    emit: &'a mut dyn FnMut(u64, &Solution),
    reference_phases: bool,
    report_repaired: bool,
    stats: SearchStats,
    instrumentation: Option<DispatchInstrumentation<'hooks>>,
    last_import: u64,
    import_pending: bool,
}

impl Search<'_, '_, '_> {
    fn run(&mut self, reference: Solution, best: Solution) -> Solution {
        self.run_with_phase_trace(reference, best, None)
    }

    fn run_with_phase_trace(
        &mut self,
        mut reference: Solution,
        mut best: Solution,
        phase_trace: Option<PhaseTrace>,
    ) -> Solution {
        let instance = self.instance;
        let config = self.config;
        let limit = adjacency_limit(instance, config);
        let mut search_rng = JavaRandom::new(config.seed);
        let mut perturb_rng = [
            JavaRandom::new(config.seed.wrapping_add(2)),
            JavaRandom::new(config.seed.wrapping_add(3)),
        ];
        let mut selector = config.selector.map(|method| {
            SelectorRun::new(
                method,
                config.selector_parameters,
                config.seed.wrapping_add(4),
                self.trace.write.is_some(),
                self.instrumentation.is_none() || self.detailed(),
            )
        });
        let operators = [Operator::Sequential, Operator::Concentric];
        let mut omega = operators.map(|_| Omega::new(config.d_max, instance.size()));
        let mut control = Control::new(config);
        let repair_until = if self.reference_phases {
            make_feasible_reference_until
        } else {
            make_feasible_until
        };
        let local_until = if self.reference_phases {
            local_search_reference_until
        } else {
            local_search_until
        };
        // Java copies the initial reference into bestSolution and leaves bestF at MAX.
        let mut java_best = self.trace.write.is_some().then(|| reference.clone());
        let mut java_best_f = f64::MAX;
        while self.has_next_iteration(&best) && !(self.stop)() {
            self.stats.iterations += 1;
            self.trace.iteration = self.stats.iterations;
            let mut candidate = reference.clone();
            let operator = draw(
                &mut search_rng,
                operators.len(),
                "search.operator",
                &mut self.trace,
            );
            let perturbed = operators[operator].apply(
                &mut candidate,
                instance,
                &mut perturb_rng[operator],
                omega[operator].actual(),
                limit,
                &mut self.trace,
                selector.as_mut(),
                self.stop,
            );
            if !perturbed || (self.stop)() {
                break;
            }
            self.trace.state("perturb", &candidate);
            move_phase(self.trace.iteration, "repair");
            self.stats.repair_calls += 1;
            let phase_start = self.detailed().then(Instant::now);
            #[cfg(feature = "repair-profile")]
            crate::repair_profile::site(crate::repair_profile::Site::Search(self.trace.iteration));
            let repair = repair_until(
                &mut candidate,
                instance,
                limit,
                self.fleet,
                config.epsilon,
                self.stop,
            );
            if let Some(start) = phase_start {
                self.instrumentation.as_mut().unwrap().profile.repair_time += start.elapsed();
            }
            self.stats.accepted_moves += repair.moves;
            match repair.outcome {
                RepairOutcome::Interrupted => break,
                RepairOutcome::Stalled => {
                    self.stats.failed_repairs += 1;
                    self.trace.state("reference", &reference);
                    if let Some(best) = &java_best {
                        self.trace.state("best", best);
                    }
                    self.complete_iteration(&mut reference, &best, phase_trace);
                    continue;
                }
                RepairOutcome::Feasible => {}
            }
            if (self.stop)() {
                break;
            }
            self.trace.state("repair", &candidate);
            if self.report_repaired {
                self.consider_incumbent(&candidate, &mut best);
            }
            move_phase(self.trace.iteration, "local");
            let phase_start = self.detailed().then(Instant::now);
            let local = local_until(
                &mut candidate,
                instance,
                limit,
                self.fleet,
                config.epsilon,
                self.stop,
            );
            if let Some(start) = phase_start {
                self.instrumentation.as_mut().unwrap().profile.local_time += start.elapsed();
            }
            self.stats.accepted_moves += local.moves;
            if !local.completed || (self.stop)() {
                break;
            }
            self.trace.state("local", &candidate);
            if let Some(best) = &mut java_best {
                if candidate.f - java_best_f < -config.epsilon {
                    java_best_f = candidate.f;
                    *best = candidate.clone();
                }
            }
            self.consider_incumbent(&candidate, &mut best);
            let distance = solution_distance(&candidate, &reference, instance.size());
            control.update_distance(self.stats.iterations);
            omega[operator].update(distance, control.ideal, config.gamma);
            let accepted = control.accept(candidate.f);
            self.trace.emit(TraceEvent::Adapt {
                iteration: self.trace.iteration,
                distance,
                ideal: control.ideal,
                omega: omega[operator].actual(),
                eta: control.eta,
                threshold: control.threshold,
                accepted,
            });
            if accepted {
                reference = candidate;
            }
            self.trace.state("reference", &reference);
            if let Some(best) = &java_best {
                self.trace.state("best", best);
            }
            self.complete_iteration(&mut reference, &best, phase_trace);
        }
        if let Some(selector) = selector {
            self.stats.selector_calls = selector.calls;
            self.stats.selector_fallbacks = selector.fallbacks;
            self.stats.selector_failure = selector.failure;
            self.stats.selector_time = selector.elapsed;
            if let Some(hooks) = &mut self.instrumentation {
                hooks.profile.selector_time = selector.elapsed;
            }
        }
        best
    }

    fn detailed(&self) -> bool {
        self.instrumentation
            .as_ref()
            .is_some_and(|hooks| hooks.detailed)
    }

    fn has_next_iteration(&self, best: &Solution) -> bool {
        self.instance.size() > 1
            && self.config.target.is_none_or(|target| best.f > target)
            && match self.config.budget {
                Budget::Iterations(limit) => self.stats.iterations < limit,
                Budget::Time(limit) => self.start.elapsed() < limit,
            }
    }

    fn complete_iteration(
        &mut self,
        reference: &mut Solution,
        best: &Solution,
        phase_trace: Option<PhaseTrace>,
    ) {
        if let Some(trace) = phase_trace {
            trace.record(
                "iteration_complete",
                best,
                self.stats.accepted_moves,
                self.stats.iterations,
            );
        }
        let Some(hooks) = &mut self.instrumentation else {
            return;
        };
        let iteration = self.stats.iterations;
        let stagnant = iteration - self.stats.best_iteration;
        hooks.profile.completed_iterations += 1;
        hooks.profile.max_stagnant_iterations = hooks.profile.max_stagnant_iterations.max(stagnant);
        if stagnant < STAGNANT_ITERATIONS || hooks.boundary.is_none() {
            return;
        }
        let eligible = hooks.allow_imports
            && hooks.profile.imports < MAX_IMPORTS
            && iteration - self.last_import >= STAGNANT_ITERATIONS;
        let can_import = eligible && self.has_next_iteration(best) && !(self.stop)();
        let hooks = self.instrumentation.as_mut().unwrap();
        let boundary = hooks.boundary.as_mut().unwrap();
        let candidate = boundary(SearchBoundary {
            stagnant,
            reference,
            can_import,
        });
        if let Some(imported) = candidate.filter(|_| can_import && !(self.stop)()) {
            *reference = imported;
            self.last_import = iteration;
            self.import_pending = true;
            hooks.profile.imports += 1;
        }
    }

    fn consider_incumbent(&mut self, candidate: &Solution, best: &mut Solution) {
        if candidate.f - best.f < -self.config.epsilon {
            let elapsed = self.start.elapsed();
            *best = candidate.clone();
            self.stats.best_iteration = self.stats.iterations;
            self.stats.best_time = Some(elapsed);
            if self.import_pending {
                self.instrumentation
                    .as_mut()
                    .unwrap()
                    .profile
                    .improving_imports += 1;
                self.import_pending = false;
            }
            (self.emit)(self.stats.iterations, best);
        }
    }
}

fn adjacency_limit(instance: &Instance, config: &EngineConfig) -> usize {
    config.varphi.min(instance.size() - 1)
}

fn move_phase(iteration: u64, phase: &'static str) {
    #[cfg(feature = "move-replay")]
    crate::moves::replay::phase(iteration, phase);
    #[cfg(not(feature = "move-replay"))]
    let _ = (iteration, phase);
}

fn draw(rng: &mut JavaRandom, bound: usize, site: &'static str, trace: &mut Trace<'_>) -> usize {
    let value = rng.next_int(bound);
    trace.emit(TraceEvent::Rng {
        iteration: trace.iteration,
        site,
        bound,
        value,
    });
    value
}

fn insertion_delta(solution: &Solution, instance: &Instance, node: usize, after: usize) -> f64 {
    let from = solution.id(after);
    let to = solution.id(solution.next(after));
    instance.dist(from, node) + instance.dist(node, to) - instance.dist(from, to)
}

fn construct(
    instance: &Instance,
    rng: &mut JavaRandom,
    trace: &mut Trace<'_>,
    stop: &mut dyn FnMut() -> bool,
) -> Option<Solution> {
    let size = instance.size();
    let routes = if size == 1 {
        0
    } else {
        instance.min_number_routes().max(1)
    };
    let mut solution = Solution::new(size, routes);
    let mut pending = (1..size).collect::<Vec<_>>();
    // Indexed by physical handle so each depot has its own outgoing arc.
    let mut outgoing = vec![0.0; size + routes];
    for route in 0..routes {
        if stop() {
            return None;
        }
        let index = draw(rng, pending.len(), "construct.seed", trace);
        let node = pending.swap_remove(index);
        let depot = solution.depot(route);
        let edge = instance.dist(0, node);
        outgoing[depot] = edge;
        outgoing[node] = edge;
        solution.insert_after(node, depot, instance);
    }
    while !pending.is_empty() {
        if stop() {
            return None;
        }
        let index = draw(rng, pending.len(), "construct.insert", trace);
        let node = pending.swap_remove(index);
        let mut best = (f64::MAX, 0);
        let depot_cost = instance.dist(0, node);
        for (route, customers) in solution.routes.iter().enumerate() {
            let mut after = solution.depot(route);
            let mut from_cost = depot_cost;
            for &next in customers.iter().chain(std::iter::once(&0)) {
                // Symmetry allows the distance to the next customer to serve as
                // the distance from that customer in the following candidate.
                let to_cost = if next == 0 {
                    depot_cost
                } else {
                    instance.dist(node, next)
                };
                let delta = from_cost + to_cost - outgoing[after];
                if delta < best.0 {
                    best = (delta, after);
                }
                after = next;
                from_cost = to_cost;
            }
        }
        let after = best.1;
        let next = solution.next(after);
        outgoing[after] = instance.dist(solution.id(after), node);
        outgoing[node] = instance.dist(node, solution.id(next));
        solution.insert_after(node, after, instance);
    }
    solution.remove_empty(instance);
    Some(solution)
}

fn solution_distance(a: &Solution, b: &Solution, dimension: usize) -> usize {
    let mut distance = 0;
    for node in 1..dimension {
        let next_a = a.id(a.next(node));
        let next_b = b.id(b.next(node));
        let previous_b = b.id(b.prev(node));
        if next_a != next_b && next_a != previous_b {
            distance += 1;
        }
        if a.id(a.prev(node)) == 0 && next_b != 0 && previous_b != 0 {
            distance += 1;
        }
    }
    distance
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_fixture() -> Instance {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/vendor/ails-java/data/E-n22-k4.vrp"
        );
        Instance::read(path, true, 100).unwrap()
    }

    #[test]
    fn public_incumbent_preserves_better_initial_solution() {
        let instance = reference_fixture();
        let mut config = EngineConfig {
            varphi: 20,
            budget: Budget::Iterations(0),
            ..EngineConfig::default()
        };
        let initial = solve(&instance, &config).unwrap();
        assert_eq!(initial.iterations, 0);
        assert_eq!(initial.best.f, 375.0);
        config.budget = Budget::Iterations(1);
        let mut traced_best = Vec::new();
        let result = solve_traced(&instance, &config, |event| {
            if let TraceEvent::State {
                phase: "best",
                objective,
                ..
            } = event
            {
                traced_best.push(objective);
            }
        })
        .unwrap();
        assert_eq!(traced_best, [375.0, 382.0]);
        assert_eq!(result.iterations, 1);
        assert_eq!(result.best_iteration, 0);
        assert_eq!(result.best.routes, initial.best.routes);

        config.target = Some(375.0);
        let targeted = solve(&instance, &config).unwrap();
        assert_eq!(targeted.iterations, 0);
        assert_eq!(targeted.best.f, 375.0);
    }

    #[test]
    fn zero_deadline_returns_initial_solution() {
        let instance = reference_fixture();
        let config = EngineConfig {
            budget: Budget::Time(Duration::ZERO),
            varphi: 20,
            ..EngineConfig::default()
        };
        let result = solve(&instance, &config).unwrap();
        assert_eq!(result.iterations, 0);
        assert_eq!(result.best.f, 375.0);
    }

    #[test]
    fn singleton_zero_demand_and_zero_distance_remain_searchable() {
        let instance = Instance::from_matrix(1, vec![0, 0], vec![vec![0; 2]; 2], 1).unwrap();
        let config = EngineConfig {
            gamma: 1,
            budget: Budget::Iterations(10),
            ..EngineConfig::default()
        };
        let result = solve_traced(&instance, &config, |event| {
            if let TraceEvent::Adapt { omega, .. } = event {
                assert_eq!(omega, 0.0);
            }
        })
        .unwrap();
        assert_eq!(result.iterations, 10);
        assert_eq!(result.best.f, 0.0);
        assert_eq!(result.best.routes, [vec![1]]);
    }

    #[test]
    fn sparse_selector_failure_is_completed_before_unlinking() {
        let instance = Instance::from_euclidean(
            10,
            vec![0, 1, 1, 1, 1, 1, 1],
            (0..7).map(|id| (1200.0 * f64::from(id), 0.0)).collect(),
            true,
            6,
        )
        .unwrap();
        let config = EngineConfig {
            selector: Some(Selector::Ddd),
            budget: Budget::Iterations(1),
            ..EngineConfig::default()
        };
        let mut fallback = None;
        let result = solve_traced(&instance, &config, |event| {
            if let TraceEvent::Selector {
                completed: true,
                raw,
                chosen,
                ..
            } = event
            {
                fallback = Some((raw, chosen));
            }
        })
        .unwrap();
        assert_eq!(fallback, Some((vec![], vec![1, 2, 3, 4, 5])));
        assert_eq!(result.stats.selector_calls, 1);
        assert_eq!(result.stats.selector_fallbacks, 1);
        assert_eq!(result.stats.repair_calls, 2);
        assert!(result.stats.first_feasible_time.is_some());
        crate::checker::check_routes(&instance, &result.best.routes, Fleet::AtMost(1), None)
            .unwrap();
    }

    #[test]
    fn profiling_preserves_fixed_work_and_reports_initial_local_search() {
        let instance = reference_fixture();
        let config = EngineConfig {
            seed: 41,
            budget: Budget::Iterations(20),
            selector: Some(Selector::En),
            ..EngineConfig::default()
        };
        let initial = solve(
            &instance,
            &EngineConfig {
                budget: Budget::Iterations(0),
                ..config.clone()
            },
        )
        .unwrap()
        .best;
        let fleet = Fleet::Exactly(initial.routes.len());
        let mut expected = Vec::new();
        let unprofiled = improve_dispatch(
            &instance,
            &config,
            initial.clone(),
            fleet,
            &mut || false,
            &mut |iteration, solution| {
                expected.push((iteration, solution.f, solution.routes.clone()))
            },
        )
        .unwrap();
        for detailed in [false, true] {
            let mut profile = SearchProfile::default();
            let mut actual = Vec::new();
            let mut local_reports = 0;
            let actual_stats = improve_dispatch_profiled(
                &instance,
                &config,
                initial.clone(),
                fleet,
                &mut || false,
                &mut |iteration, solution| {
                    actual.push((iteration, solution.f, solution.routes.clone()))
                },
                DispatchInstrumentation {
                    profile: &mut profile,
                    detailed,
                    boundary: None,
                    allow_imports: false,
                    after_initial_local: Some(&mut |local| {
                        local_reports += 1;
                        crate::checker::check_routes(&instance, &local.routes, fleet, None)
                            .unwrap();
                    }),
                    initial_best: None,
                },
            )
            .unwrap();
            assert_eq!(actual, expected);
            assert_eq!(actual_stats.iterations, unprofiled.iterations);
            assert_eq!(actual_stats.failed_repairs, unprofiled.failed_repairs);
            assert_eq!(actual_stats.accepted_moves, unprofiled.accepted_moves);
            assert_eq!(actual_stats.selector_calls, unprofiled.selector_calls);
            assert_eq!(
                actual_stats.selector_fallbacks,
                unprofiled.selector_fallbacks
            );
            assert_eq!(local_reports, 1);
            assert_eq!(profile.completed_iterations, actual_stats.iterations);
            if !detailed {
                assert_eq!(profile.initial_local_time, Duration::ZERO);
                assert_eq!(profile.local_time, Duration::ZERO);
                assert_eq!(profile.repair_time, Duration::ZERO);
                assert_eq!(profile.selector_time, Duration::ZERO);
            }
        }
    }

    #[test]
    fn replayed_imports_respect_stall_boundaries_and_preserve_own_best() {
        use crate::{
            checker::{check_routes, Cost},
            dispatch::{starts::prepare_import, Incumbent},
        };

        let instance = Instance::from_matrix(
            4,
            vec![0, 1, 1, 1, 1],
            (0usize..5)
                .map(|row| (0..5).map(|col| row.abs_diff(col) as u64).collect())
                .collect(),
            4,
        )
        .unwrap();
        let fleet = Fleet::Exactly(1);
        let mut reference =
            Solution::from_routes(instance.size(), vec![vec![2, 4, 1, 3]], &instance);
        let mut best = reference.clone();
        let replay = [(100, vec![2, 1, 3, 4], 10), (200, vec![1, 2, 3, 4], 8)].map(
            |(iteration, route, cost)| Incumbent {
                solution: Solution::from_routes(instance.size(), vec![route], &instance),
                cost: Cost::Integer(cost),
                iteration,
            },
        );
        let mut offered = Vec::new();
        let mut boundary = |state: SearchBoundary<'_>| {
            if !state.can_import {
                return None;
            }
            let donor = replay
                .iter()
                .find(|item| item.iteration == state.stagnant)
                .unwrap();
            offered.push(state.stagnant);
            prepare_import(&instance, fleet, state.reference, donor).unwrap()
        };
        let config = EngineConfig {
            budget: Budget::Iterations(320),
            ..EngineConfig::default()
        };
        let mut profile = SearchProfile::default();
        let mut search = Search {
            instance: &instance,
            config: &config,
            fleet,
            start: Instant::now(),
            trace: Trace {
                iteration: 0,
                write: None,
            },
            stop: &mut || false,
            emit: &mut |_, _| {},
            reference_phases: false,
            report_repaired: true,
            stats: SearchStats::default(),
            instrumentation: Some(DispatchInstrumentation {
                profile: &mut profile,
                detailed: false,
                boundary: Some(&mut boundary),
                allow_imports: true,
                after_initial_local: None,
                initial_best: None,
            }),
            last_import: 0,
            import_pending: false,
        };
        for iteration in 1..310 {
            search.stats.iterations = iteration;
            search.complete_iteration(&mut reference, &best, None);
        }
        assert_eq!(best.routes, [vec![2, 4, 1, 3]]);
        assert_eq!(
            check_routes(&instance, &reference.routes, fleet, None)
                .unwrap()
                .cost,
            Cost::Integer(8)
        );
        search.stats.iterations = 310;
        search.consider_incumbent(&reference, &mut best);
        search.complete_iteration(&mut reference, &best, None);
        assert_eq!(offered, [100, 200]);
        assert_eq!(profile.completed_iterations, 310);
        assert_eq!(profile.max_stagnant_iterations, 309);
        assert_eq!(profile.imports, 2);
        assert_eq!(profile.improving_imports, 1);
    }
}

pub mod paired;
