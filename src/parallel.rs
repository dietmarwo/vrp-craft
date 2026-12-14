//! Eight scoped fixed-fleet dispatch searches with caller-owned publication.

use std::{
    any::Any,
    cell::{Cell, RefCell},
    cmp::Ordering,
    fmt, io,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, Ordering as AtomicOrdering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    checker::Cost,
    dispatch::{
        checked_incumbent, infeasibility_proof, prepare_cold, prepare_warm, project_previous_until,
        projection_unchanged,
        starts::{perturb_warm, prepare_import, undirected_edges, StartPolicy},
        strictly_better, DispatchConfig, DispatchError, DispatchExperiments, DispatchStatus,
        Incumbent, PackingStats, ProjectedStart, StartWork, WarmStartStatus,
    },
    engine::{
        improve_dispatch_profiled, improve_dispatch_profiled_experimental, validate_config, Budget,
        DispatchInstrumentation, Publication, SearchBoundary, SearchProfile, SearchStats,
        SolveError,
    },
    improvement::RepairOutcome,
    instance::Instance,
    selectors::{SelectionError, Selector},
    solution::Solution,
};

pub const WORKER_COUNT: usize = 8;
pub const SEED_SCHEDULE_VERSION: u32 = 1;
const POLL_INTERVAL: Duration = Duration::from_micros(500);
const STALL_ITERATIONS: u64 = 100;
const SPLITMIX_INCREMENT: u64 = 0x9E37_79B9_7F4A_7C15;
const STREAM_MASK: u64 = (1 << 48) - 1;
const FNV_OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01B3;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ParallelStrategy {
    #[default]
    Independent,
    Diverse,
    Portfolio,
    PortfolioAlternate,
    Cooperative,
}

impl ParallelStrategy {
    fn is_portfolio(self) -> bool {
        matches!(self, Self::Portfolio | Self::PortfolioAlternate)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ParallelOptions {
    pub strategy: ParallelStrategy,
    /// Original dispatch entry, if a caller needs input loading charged against the budget.
    pub started_at: Option<Instant>,
    /// Measure detailed search phases in addition to the standard counters and timestamps.
    pub profile: bool,
    /// Prior strategy for the time-only cooperation experiment.
    pub cooperation_base: ParallelStrategy,
    /// Rotate the seven nonzero selector slots for development trials.
    pub portfolio_rotation: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartKind {
    Cold,
    Warm,
    PerturbedWarm,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParallelTermination {
    Completed,
    Deadline,
    ProvenInfeasible,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ParallelTimings {
    pub setup: Duration,
    pub search: Duration,
    pub end_to_end: Duration,
    pub shutdown_overrun: Duration,
    /// Caller time spent in incumbent callbacks.
    pub publication: Duration,
    /// Time spent waiting for peers after worker 0 stops searching.
    pub waiting: Duration,
    pub first_checked_feasible: Option<Duration>,
    pub first_dispatched: Option<Duration>,
    pub last_dispatched: Option<Duration>,
    pub max_notification_delay: Duration,
}

#[derive(Clone, Debug)]
pub struct ParallelIncumbent {
    pub incumbent: Arc<Incumbent>,
    pub worker_id: usize,
    /// Zero-based within the worker's strictly improving checked incumbents.
    pub emission_index: u64,
    pub checked_at: Duration,
    pub start: StartKind,
    /// Time immediately before invoking the sink. The sink can measure stream visibility.
    pub dispatched_at: Option<Duration>,
}

#[derive(Clone, Debug)]
pub struct WorkerSummary {
    pub worker_id: usize,
    pub seed: u64,
    pub selector: Option<Selector>,
    pub warm_start: WarmStartStatus,
    pub warm_start_attempted: bool,
    pub best_cost: Option<Cost>,
    pub best_iteration: Option<u64>,
    pub best_emission_index: Option<u64>,
    pub best_route_hash: Option<u64>,
    pub first_checked_cost: Option<Cost>,
    pub first_checked_at: Option<Duration>,
    pub first_checked_edges: Option<u64>,
    pub initial_local_cost: Option<f64>,
    pub initial_local_edges: Option<u64>,
    /// The starting solution used by this worker's AILS search.
    pub start: Option<StartKind>,
    /// The starting solution that produced its best independently checked incumbent.
    pub winning_start: Option<StartKind>,
    pub stats: SearchStats,
    pub profile: SearchProfile,
    #[cfg(feature = "repair-profile")]
    pub repair_profile: Option<crate::repair_profile::WorkerProfile>,
    pub restarts: usize,
    pub construction_attempts: usize,
    pub construction_time: Duration,
    pub repair_time: Duration,
    pub check_time: Duration,
    pub coalesced: u64,
    pub stall_eligible: bool,
    pub import_time: Duration,
    pub snapshot_lock_time: Duration,
}

impl WorkerSummary {
    fn new(worker_id: usize, config: &DispatchConfig, previous_provided: bool) -> Self {
        Self {
            worker_id,
            seed: config.engine.seed,
            selector: config.engine.selector,
            warm_start: initial_warm_status(previous_provided),
            warm_start_attempted: false,
            best_cost: None,
            best_iteration: None,
            best_emission_index: None,
            best_route_hash: None,
            first_checked_cost: None,
            first_checked_at: None,
            first_checked_edges: None,
            initial_local_cost: None,
            initial_local_edges: None,
            start: None,
            winning_start: None,
            stats: SearchStats::default(),
            profile: SearchProfile::default(),
            #[cfg(feature = "repair-profile")]
            repair_profile: None,
            restarts: 0,
            construction_attempts: 0,
            construction_time: Duration::ZERO,
            repair_time: Duration::ZERO,
            check_time: Duration::ZERO,
            coalesced: 0,
            stall_eligible: false,
            import_time: Duration::ZERO,
            snapshot_lock_time: Duration::ZERO,
        }
    }
}

pub struct ParallelResult {
    pub status: DispatchStatus,
    pub best: Option<ParallelIncumbent>,
    /// Aggregate disposition of the previous plan, independent of the winning start.
    pub warm_start: WarmStartStatus,
    pub projected_start: Option<ProjectedStart>,
    pub timings: ParallelTimings,
    pub termination: ParallelTermination,
    pub workers: [WorkerSummary; WORKER_COUNT],
}

impl ParallelResult {
    pub fn total_iterations(&self) -> u64 {
        self.workers
            .iter()
            .map(|worker| worker.stats.iterations)
            .sum()
    }
}

#[derive(Debug)]
pub enum ParallelError {
    Setup(SolveError),
    InvalidOptions(&'static str),
    Dispatch {
        worker_id: usize,
        source: DispatchError,
    },
    Selector {
        worker_id: usize,
        source: SelectionError,
    },
    Sink(io::Error),
    Panic {
        worker_id: usize,
        message: String,
    },
    Spawn {
        worker_id: usize,
        source: io::Error,
    },
    MailboxPoisoned {
        worker_id: usize,
    },
}

impl fmt::Display for ParallelError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Setup(source) => write!(out, "{source}"),
            Self::InvalidOptions(message) => out.write_str(message),
            Self::Dispatch { worker_id, source } => write!(out, "worker {worker_id}: {source}"),
            Self::Selector { worker_id, source } => {
                write!(
                    out,
                    "worker {worker_id} selector contract failed: {}",
                    source.name()
                )
            }
            Self::Sink(source) => write!(out, "parallel incumbent sink: {source}"),
            Self::Panic { worker_id, message } => {
                write!(out, "worker {worker_id} panicked: {message}")
            }
            Self::Spawn { worker_id, source } => {
                write!(out, "could not launch worker {worker_id}: {source}")
            }
            Self::MailboxPoisoned { worker_id } => {
                write!(out, "worker {worker_id} incumbent mailbox is poisoned")
            }
        }
    }
}

impl std::error::Error for ParallelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Setup(source) => Some(source),
            Self::Dispatch { source, .. } => Some(source),
            Self::Sink(source) | Self::Spawn { source, .. } => Some(source),
            Self::InvalidOptions(_)
            | Self::Panic { .. }
            | Self::Selector { .. }
            | Self::MailboxPoisoned { .. } => None,
        }
    }
}

/// Derive eight deterministic master seeds with disjoint 48-bit seed offsets 0–4.
pub fn worker_seeds(master: u64) -> [u64; WORKER_COUNT] {
    let mut seeds = [master; WORKER_COUNT];
    for worker_id in 1..WORKER_COUNT {
        let mut state = master.wrapping_add((worker_id as u64).wrapping_mul(SPLITMIX_INCREMENT));
        loop {
            let mut value = state;
            value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            let seed = value ^ (value >> 31);
            if seeds[..worker_id].iter().all(|&other| {
                let delta = (seed.wrapping_sub(other)) & STREAM_MASK;
                (5..=STREAM_MASK - 4).contains(&delta)
            }) {
                seeds[worker_id] = seed;
                break;
            }
            state = state.wrapping_add(SPLITMIX_INCREMENT.wrapping_mul(WORKER_COUNT as u64));
        }
    }
    seeds
}

/// Fingerprint checked routes with their route order, orientation and external IDs.
pub fn route_hash(instance: &Instance, routes: &[Vec<usize>]) -> u64 {
    let mut hash = FNV_OFFSET;
    for route in routes.iter().filter(|route| !route.is_empty()) {
        hash = fnv_add(hash, (route.len() as u64).to_le_bytes());
        for &node in route {
            hash = fnv_add(hash, instance.external_id(node).unwrap().to_le_bytes());
        }
    }
    hash
}

fn edge_hash(solution: &Solution) -> u64 {
    undirected_edges(&solution.routes)
        .into_iter()
        .fold(FNV_OFFSET, |hash, (a, b)| {
            fnv_add(
                fnv_add(hash, (a as u64).to_le_bytes()),
                (b as u64).to_le_bytes(),
            )
        })
}

fn fnv_add(mut hash: u64, bytes: [u8; 8]) -> u64 {
    for byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
    }
    hash
}

fn initial_warm_status(previous_provided: bool) -> WarmStartStatus {
    if previous_provided {
        WarmStartStatus::Rejected
    } else {
        WarmStartStatus::NotProvided
    }
}

fn cost_order(a: Cost, b: Cost) -> Ordering {
    match (a, b) {
        (Cost::Integer(a), Cost::Integer(b)) => a.cmp(&b),
        (Cost::Floating(a), Cost::Floating(b)) => a.partial_cmp(&b).expect("checked finite costs"),
        _ => unreachable!("one cost model per instance"),
    }
}

fn winner_order(a: &ParallelIncumbent, b: &ParallelIncumbent) -> Ordering {
    cost_order(a.incumbent.cost, b.incumbent.cost).then_with(|| {
        (a.worker_id, a.incumbent.iteration, a.emission_index).cmp(&(
            b.worker_id,
            b.incumbent.iteration,
            b.emission_index,
        ))
    })
}

fn effective_strategy(
    options: &ParallelOptions,
    config: &DispatchConfig,
) -> Result<ParallelStrategy, ParallelError> {
    let strategy = if options.strategy == ParallelStrategy::Cooperative {
        if !matches!(config.engine.budget, Budget::Time(_))
            || options.cooperation_base == ParallelStrategy::Cooperative
        {
            return Err(ParallelError::InvalidOptions(
                "cooperation requires a time budget and a non-cooperative base",
            ));
        }
        options.cooperation_base
    } else {
        options.strategy
    };
    if options.portfolio_rotation > 6
        || (options.portfolio_rotation != 0 && !strategy.is_portfolio())
    {
        return Err(ParallelError::InvalidOptions(
            "portfolio rotation must be 0 through 6 and requires a portfolio",
        ));
    }
    if strategy.is_portfolio()
        && (config.engine.selector.is_some() || config.engine.selector_parameters.is_some())
    {
        return Err(ParallelError::InvalidOptions(
            "a predefined portfolio does not accept selector overrides",
        ));
    }
    Ok(strategy)
}

fn worker_configs(
    config: &DispatchConfig,
    strategy: ParallelStrategy,
    rotation: usize,
) -> [DispatchConfig; WORKER_COUNT] {
    use Selector::*;
    let mut portfolio = [
        Some(En),
        None,
        Some(Pfd),
        Some(Ddd),
        Some(Seed),
        Some(En),
        Some(Pfd),
        Some(Ddd),
    ];
    if strategy == ParallelStrategy::PortfolioAlternate {
        portfolio[6] = Some(Tuned);
        portfolio[7] = Some(Designed);
    }
    portfolio[1..].rotate_right(rotation);
    let seeds = worker_seeds(config.engine.seed);
    std::array::from_fn(|worker_id| {
        let mut assigned = config.clone();
        assigned.engine.seed = seeds[worker_id];
        if strategy.is_portfolio() {
            assigned.engine.selector = portfolio[worker_id];
        }
        assigned
    })
}

#[derive(Default)]
struct Pending {
    first: Option<ParallelIncumbent>,
    latest: Option<ParallelIncumbent>,
    coalesced: u64,
}

struct Mailbox {
    worker_id: usize,
    dirty: AtomicBool,
    pending: Mutex<Pending>,
}

impl Mailbox {
    fn new(worker_id: usize) -> Self {
        Self {
            worker_id,
            dirty: AtomicBool::new(false),
            pending: Mutex::new(Pending::default()),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, Pending>, ParallelError> {
        self.pending
            .lock()
            .map_err(|_| ParallelError::MailboxPoisoned {
                worker_id: self.worker_id,
            })
    }

    fn put(&self, snapshot: ParallelIncumbent) -> Result<(), ParallelError> {
        let superseded = {
            let mut pending = self.lock()?;
            if snapshot.emission_index == 0 {
                pending.first = Some(snapshot);
                None
            } else {
                let superseded = pending.latest.replace(snapshot);
                pending.coalesced += u64::from(superseded.is_some());
                superseded
            }
        };
        self.dirty.store(true, AtomicOrdering::Release);
        drop(superseded);
        Ok(())
    }

    fn drain_into(&self, ready: &mut Vec<ParallelIncumbent>) -> Result<(), ParallelError> {
        if !self.dirty.swap(false, AtomicOrdering::AcqRel) {
            return Ok(());
        }
        let (first, latest) = {
            let mut pending = self.lock()?;
            (pending.first.take(), pending.latest.take())
        };
        ready.extend(first);
        ready.extend(latest);
        Ok(())
    }

    fn coalesced(&self) -> Result<u64, ParallelError> {
        Ok(self.lock()?.coalesced)
    }
}

struct Runtime {
    start: Instant,
    deadline: Option<Instant>,
    cancelled: AtomicBool,
    failure: Mutex<Option<ParallelError>>,
    mailboxes: [Mailbox; WORKER_COUNT],
    observe_stalls: bool,
    experiments: DispatchExperiments,
    best_for_exchange: Mutex<Option<ParallelIncumbent>>,
    #[cfg(feature = "repair-experiments")]
    attempt_zero: Mutex<Option<(Option<Solution>, SearchStats)>>,
}

impl Runtime {
    fn new(start: Instant, deadline: Option<Instant>, observe_stalls: bool) -> Self {
        Self {
            start,
            deadline,
            cancelled: AtomicBool::new(false),
            failure: Mutex::new(None),
            mailboxes: std::array::from_fn(Mailbox::new),
            observe_stalls,
            experiments: DispatchExperiments::default(),
            best_for_exchange: Mutex::new(None),
            #[cfg(feature = "repair-experiments")]
            attempt_zero: Mutex::new(None),
        }
    }

    fn stopped(&self) -> bool {
        self.cancelled.load(AtomicOrdering::Acquire)
            || self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
    }

    fn fail(&self, error: ParallelError) {
        let mut first = self.failure.lock().unwrap();
        if first.is_none() {
            *first = Some(error);
        }
        self.cancelled.store(true, AtomicOrdering::Release);
    }

    fn panic(&self, worker_id: usize, payload: Box<dyn Any + Send>) {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("non-string panic")
            .to_owned();
        self.fail(ParallelError::Panic { worker_id, message });
    }

    fn publish(&self, snapshot: &ParallelIncumbent) -> Result<(), ParallelError> {
        if self.observe_stalls {
            let superseded = {
                let mut best = self.best_for_exchange.lock().unwrap();
                if best
                    .as_ref()
                    .is_none_or(|best| winner_order(snapshot, best).is_lt())
                {
                    best.replace(snapshot.clone())
                } else {
                    None
                }
            };
            drop(superseded);
        }
        self.mailboxes[snapshot.worker_id].put(snapshot.clone())
    }
}

struct Publisher<'a, Sink> {
    sink: Sink,
    runtime: &'a Runtime,
    next_poll: Instant,
    best_sent: Option<Cost>,
    last_by_worker: [Option<(u64, Duration)>; WORKER_COUNT],
    timings: ParallelTimings,
}

impl<Sink: FnMut(&ParallelIncumbent) -> io::Result<()>> Publisher<'_, Sink> {
    // Tell the worker when a callback or an error makes another stop check necessary.
    fn drain(&mut self, force: bool) -> bool {
        let now = Instant::now();
        if (!force && now < self.next_poll) || self.runtime.stopped() {
            return false;
        }
        self.next_poll = now + POLL_INTERVAL;
        let mut ready = Vec::new();
        for mailbox in &self.runtime.mailboxes {
            if let Err(error) = mailbox.drain_into(&mut ready) {
                self.runtime.fail(error);
                return true;
            }
        }
        ready.sort_unstable_by_key(|snapshot| {
            (
                snapshot.checked_at,
                snapshot.worker_id,
                snapshot.emission_index,
            )
        });
        let mut invoked = false;
        for mut snapshot in ready {
            if self.runtime.stopped() {
                break;
            }
            if self
                .best_sent
                .is_some_and(|cost| !strictly_better(snapshot.incumbent.cost, cost))
            {
                continue;
            }
            let at = Instant::now();
            if self.runtime.deadline.is_some_and(|deadline| at >= deadline) {
                break;
            }
            let elapsed = at.duration_since(self.runtime.start);
            snapshot.dispatched_at = Some(elapsed);
            invoked = true;
            let result = catch_unwind(AssertUnwindSafe(|| (self.sink)(&snapshot)));
            self.timings.publication += at.elapsed();
            match result {
                Ok(Ok(())) => {
                    self.best_sent = Some(snapshot.incumbent.cost);
                    self.last_by_worker[snapshot.worker_id] =
                        Some((snapshot.emission_index, elapsed));
                    self.timings.first_dispatched.get_or_insert(elapsed);
                    self.timings.last_dispatched = Some(elapsed);
                    self.timings.max_notification_delay = self
                        .timings
                        .max_notification_delay
                        .max(elapsed.saturating_sub(snapshot.checked_at));
                }
                Ok(Err(error)) => self.runtime.fail(ParallelError::Sink(error)),
                Err(payload) => self.runtime.panic(0, payload),
            }
        }
        invoked
    }
}

/// Solve a fixed-fleet dispatch on the caller and seven scoped peers.
///
/// The sink is called only on the caller. A sink error, worker panic, checker mismatch,
/// or fatal selector error cancels the search and invalidates the entire dispatch.
pub fn solve_dispatch_parallel(
    instance: &Instance,
    config: &DispatchConfig,
    previous_routes: Option<&[Vec<i64>]>,
    options: &ParallelOptions,
    on_incumbent: impl FnMut(&ParallelIncumbent) -> io::Result<()>,
) -> Result<ParallelResult, ParallelError> {
    solve_dispatch_parallel_experimental(
        instance,
        config,
        previous_routes,
        options,
        DispatchExperiments::default(),
        on_incumbent,
    )
    .map(|(result, _)| result)
}

/// Solve with optional construction and publication experiments and return packing stats by worker.
pub fn solve_dispatch_parallel_experimental(
    instance: &Instance,
    config: &DispatchConfig,
    previous_routes: Option<&[Vec<i64>]>,
    options: &ParallelOptions,
    experiments: DispatchExperiments,
    on_incumbent: impl FnMut(&ParallelIncumbent) -> io::Result<()>,
) -> Result<(ParallelResult, [PackingStats; WORKER_COUNT]), ParallelError> {
    let entry = Instant::now();
    let start = options.started_at.unwrap_or(entry);
    if start > entry {
        return Err(ParallelError::InvalidOptions(
            "dispatch start is in the future",
        ));
    }
    let deadline = match config.engine.budget {
        Budget::Iterations(_) => None,
        Budget::Time(limit) => Some(start.checked_add(limit).ok_or(
            ParallelError::InvalidOptions("time budget exceeds the monotonic clock range"),
        )?),
    };
    let strategy = effective_strategy(options, config)?;
    if experiments.packing_fallback && options.strategy != ParallelStrategy::Independent {
        return Err(ParallelError::InvalidOptions(
            "packing fallback requires the independent strategy",
        ));
    }
    let configs = worker_configs(config, strategy, options.portfolio_rotation);
    for config in &configs {
        validate_config(instance, &config.engine).map_err(ParallelError::Setup)?;
    }
    let cooperative = options.strategy == ParallelStrategy::Cooperative;
    let observe_stalls = deadline.is_some() && (options.profile || cooperative);
    let runtime = Runtime {
        experiments,
        ..Runtime::new(start, deadline, observe_stalls)
    };
    let projected_start = previous_routes.and_then(|routes| {
        project_previous_until(instance, routes, &mut || runtime.stopped())
            .ok()
            .flatten()
    });
    let proof = infeasibility_proof(instance, config.fleet);
    let shared = WorkerInputs {
        instance,
        runtime: &runtime,
        previous_provided: previous_routes.is_some(),
        projected: projected_start.as_ref(),
        projection_unchanged: projected_start
            .as_ref()
            .is_some_and(|projected| projection_unchanged(previous_routes, projected)),
        diverse: strategy != ParallelStrategy::Independent,
        detailed: options.profile,
        cooperative,
        #[cfg(test)]
        hooks: WorkerTestHooks::default(),
    };
    let mut publisher = Publisher {
        sink: on_incumbent,
        runtime: &runtime,
        next_poll: Instant::now(),
        best_sent: None,
        last_by_worker: [None; WORKER_COUNT],
        timings: ParallelTimings {
            setup: start.elapsed(),
            ..ParallelTimings::default()
        },
    };
    let mut outcomes = if proof.is_none() && !runtime.stopped() {
        run_workers(shared, &configs, &mut publisher)
    } else {
        std::array::from_fn(|_| None)
    };
    let Publisher {
        timings,
        last_by_worker,
        ..
    } = publisher;
    let failure = runtime.failure.lock().unwrap().take();
    if let Some(error) = failure {
        return Err(error);
    }

    let mut best = None;
    let mut packing = [PackingStats::default(); WORKER_COUNT];
    let workers = std::array::from_fn(|worker_id| {
        let Some(WorkerOutcome {
            summary,
            best: snapshot,
            packing: worker_packing,
        }) = outcomes[worker_id].take()
        else {
            return WorkerSummary::new(worker_id, &configs[worker_id], previous_routes.is_some());
        };
        packing[worker_id] = worker_packing;
        if let Some(snapshot) = snapshot {
            if best
                .as_ref()
                .is_none_or(|best| winner_order(&snapshot, best).is_lt())
            {
                best = Some(snapshot);
            }
        }
        summary
    });
    if let Some(winner) = &mut best {
        winner.dispatched_at = last_by_worker[winner.worker_id]
            .filter(|(index, _)| *index == winner.emission_index)
            .map(|(_, time)| time);
    }
    let warm_start = workers
        .iter()
        .map(|worker| worker.warm_start)
        .find(|status| *status == WarmStartStatus::Accepted)
        .or_else(|| {
            workers
                .iter()
                .map(|worker| worker.warm_start)
                .find(|status| *status == WarmStartStatus::Repaired)
        })
        .unwrap_or_else(|| initial_warm_status(previous_routes.is_some()));
    drop(runtime);
    let end = Instant::now();
    let timings = ParallelTimings {
        end_to_end: end.duration_since(start),
        search: end.duration_since(start).saturating_sub(timings.setup),
        shutdown_overrun: deadline.map_or(Duration::ZERO, |deadline| {
            end.saturating_duration_since(deadline)
        }),
        first_checked_feasible: workers
            .iter()
            .filter_map(|worker| worker.first_checked_at)
            .min(),
        ..timings
    };
    let termination = if proof.is_some() {
        ParallelTermination::ProvenInfeasible
    } else if deadline.is_some_and(|deadline| end >= deadline) {
        ParallelTermination::Deadline
    } else {
        ParallelTermination::Completed
    };
    let status = match proof {
        Some(proof) => DispatchStatus::ProvenInfeasible(proof),
        None if best.is_some() => DispatchStatus::Feasible,
        None => DispatchStatus::NoFeasibleFound,
    };
    Ok((
        ParallelResult {
            status,
            best,
            warm_start,
            projected_start,
            timings,
            termination,
            workers,
        },
        packing,
    ))
}

#[derive(Clone, Copy)]
struct WorkerInputs<'a> {
    instance: &'a Instance,
    runtime: &'a Runtime,
    previous_provided: bool,
    projected: Option<&'a ProjectedStart>,
    projection_unchanged: bool,
    diverse: bool,
    detailed: bool,
    cooperative: bool,
    #[cfg(test)]
    hooks: WorkerTestHooks<'a>,
}

#[cfg(test)]
#[derive(Clone, Copy, Default)]
struct WorkerTestHooks<'a> {
    fail_spawn: Option<usize>,
    peer_start: Option<&'a (dyn Fn(usize) + Sync)>,
    before_wait: Option<&'a (dyn Fn() + Sync)>,
}

struct WorkerOutcome {
    summary: WorkerSummary,
    best: Option<ParallelIncumbent>,
    packing: PackingStats,
}

fn run_workers(
    shared: WorkerInputs<'_>,
    configs: &[DispatchConfig; WORKER_COUNT],
    publisher: &mut Publisher<'_, impl FnMut(&ParallelIncumbent) -> io::Result<()>>,
) -> [Option<WorkerOutcome>; WORKER_COUNT] {
    let mut outcomes = std::array::from_fn(|_| None);
    thread::scope(|scope| {
        let mut peers = Vec::with_capacity(WORKER_COUNT - 1);
        for (worker_id, config) in configs.iter().enumerate().skip(1) {
            let spawn = || {
                thread::Builder::new()
                    .name(format!("dispatch-{worker_id}"))
                    .spawn_scoped(scope, move || {
                        #[cfg(test)]
                        if let Some(peer_start) = shared.hooks.peer_start {
                            peer_start(worker_id);
                        }
                        shared.run_guarded(config, worker_id, &|_| false)
                    })
            };
            #[cfg(test)]
            let spawned = if shared.hooks.fail_spawn == Some(worker_id) {
                Err(io::Error::other("simulated spawn failure"))
            } else {
                spawn()
            };
            #[cfg(not(test))]
            let spawned = spawn();
            match spawned {
                Ok(peer) => peers.push((worker_id, peer)),
                Err(source) => {
                    shared
                        .runtime
                        .fail(ParallelError::Spawn { worker_id, source });
                    break;
                }
            }
        }
        let publisher_ref = RefCell::new(&mut *publisher);
        outcomes[0] = shared.run_guarded(&configs[0], 0, &|force| {
            publisher_ref.borrow_mut().drain(force)
        });
        #[cfg(test)]
        if let Some(before_wait) = shared.hooks.before_wait {
            before_wait();
        }
        let waiting = Instant::now();
        while peers.iter().any(|(_, peer)| !peer.is_finished()) {
            publisher_ref.borrow_mut().drain(false);
            thread::sleep(
                POLL_INTERVAL.min(
                    shared
                        .runtime
                        .deadline
                        .and_then(|deadline| deadline.checked_duration_since(Instant::now()))
                        .unwrap_or(POLL_INTERVAL),
                ),
            );
        }
        for (worker_id, peer) in peers {
            match peer.join() {
                Ok(outcome) => outcomes[worker_id] = outcome,
                Err(payload) => shared.runtime.panic(worker_id, payload),
            }
        }
        let publisher = publisher_ref.into_inner();
        publisher.timings.waiting = waiting.elapsed();
        publisher.drain(true);
    });
    outcomes
}

struct WorkerIncumbents<'a> {
    inputs: WorkerInputs<'a>,
    config: &'a DispatchConfig,
    worker_id: usize,
    best: Option<ParallelIncumbent>,
    first: Option<(Cost, Duration, u64)>,
    check_time: Duration,
    notify: &'a dyn Fn(bool) -> bool,
}

impl WorkerIncumbents<'_> {
    fn check(&mut self, iteration: u64, start: StartKind, solution: &Solution) -> bool {
        let runtime = self.inputs.runtime;
        if runtime.stopped() {
            return false;
        }
        let begin = self.inputs.detailed.then(Instant::now);
        let checked =
            checked_incumbent(self.inputs.instance, self.config.fleet, iteration, solution);
        let finished = Instant::now();
        self.check_time += begin.map_or(Duration::ZERO, |begin| finished.duration_since(begin));
        let incumbent = match checked {
            Ok(incumbent) => incumbent,
            Err(error) => {
                runtime.fail(ParallelError::Dispatch {
                    worker_id: self.worker_id,
                    source: error.into(),
                });
                return false;
            }
        };
        if runtime
            .deadline
            .is_some_and(|deadline| finished >= deadline)
            || runtime.cancelled.load(AtomicOrdering::Acquire)
        {
            return false;
        }
        if self
            .best
            .as_ref()
            .is_none_or(|best| strictly_better(incumbent.cost, best.incumbent.cost))
        {
            let checked_at = finished.duration_since(runtime.start);
            self.first
                .get_or_insert_with(|| (incumbent.cost, checked_at, edge_hash(solution)));
            let emission_index = self.best.as_ref().map_or(0, |old| old.emission_index + 1);
            let snapshot = ParallelIncumbent {
                incumbent: Arc::new(incumbent),
                worker_id: self.worker_id,
                emission_index,
                checked_at,
                start,
                dispatched_at: None,
            };
            if let Err(error) = runtime.publish(&snapshot) {
                runtime.fail(error);
                return false;
            }
            self.best = Some(snapshot);
            (self.notify)(true);
        }
        true
    }

    fn cost(&self) -> Option<Cost> {
        self.best.as_ref().map(|snapshot| snapshot.incumbent.cost)
    }
}

impl WorkerInputs<'_> {
    fn run_guarded(
        self,
        config: &DispatchConfig,
        worker_id: usize,
        notify: &dyn Fn(bool) -> bool,
    ) -> Option<WorkerOutcome> {
        match catch_unwind(AssertUnwindSafe(|| self.run(config, worker_id, notify))) {
            Ok(outcome) => Some(outcome),
            Err(payload) => {
                self.runtime.panic(worker_id, payload);
                None
            }
        }
    }

    fn run(
        self,
        config: &DispatchConfig,
        worker_id: usize,
        notify: &dyn Fn(bool) -> bool,
    ) -> WorkerOutcome {
        let started = Instant::now();
        let mut summary = WorkerSummary::new(worker_id, config, self.previous_provided);
        #[cfg(feature = "repair-profile")]
        let repair_worker = crate::repair_profile::Worker::start(worker_id, config.engine.seed);
        let mut work = StartWork {
            detailed: self.detailed,
            ..StartWork::default()
        };
        let mut incumbents = WorkerIncumbents {
            inputs: self,
            config,
            worker_id,
            best: None,
            first: None,
            check_time: Duration::ZERO,
            notify,
        };
        let mut stop = || {
            if self.runtime.stopped() {
                return true;
            }
            notify(false) && self.runtime.stopped()
        };

        if let Some((solution, start)) =
            self.initialize(&mut summary, &mut work, &mut incumbents, &mut stop)
        {
            summary.start = Some(start);
            if !stop() {
                let search =
                    self.improve(solution, start, &mut summary, &mut incumbents, &mut stop);
                match search {
                    Ok(mut stats) => {
                        if let Some(source) = stats.selector_failure.take() {
                            self.runtime
                                .fail(ParallelError::Selector { worker_id, source });
                        }
                        work.stats.merge(stats);
                    }
                    Err(error) => self.runtime.fail(ParallelError::Dispatch {
                        worker_id,
                        source: error.into(),
                    }),
                }
            }
        }
        if let Some((cost, at, edges)) = incumbents.first {
            summary.first_checked_cost = Some(cost);
            summary.first_checked_at = Some(at);
            summary.first_checked_edges = Some(edges);
            work.stats.first_feasible_time = Some(at);
        }
        if let Some(best) = &incumbents.best {
            summary.best_cost = Some(best.incumbent.cost);
            summary.best_iteration = Some(best.incumbent.iteration);
            summary.best_emission_index = Some(best.emission_index);
            summary.best_route_hash =
                Some(route_hash(self.instance, &best.incumbent.solution.routes));
            summary.winning_start = Some(best.start);
            work.stats.best_iteration = best.incumbent.iteration;
            work.stats.best_time = Some(best.checked_at);
        }
        work.stats.search_time = started.elapsed();
        summary.stats = work.stats;
        #[cfg(feature = "repair-profile")]
        {
            summary.repair_profile = repair_worker.finish();
        }
        summary.restarts = work.restarts;
        summary.construction_attempts = work.construction_attempts;
        summary.construction_time = work.construction_time;
        summary.repair_time = work.repair_time;
        summary.check_time = incumbents.check_time;
        match self.runtime.mailboxes[worker_id].coalesced() {
            Ok(coalesced) => summary.coalesced = coalesced,
            Err(error) => self.runtime.fail(error),
        }
        WorkerOutcome {
            summary,
            best: incumbents.best,
            packing: work.packing,
        }
    }

    /// Only on the research path. A worker can publish its own feasible plan
    /// immediately, without a rendezvous with the other seven workers.
    #[cfg(feature = "repair-experiments")]
    fn shared_cold(
        self,
        config: &DispatchConfig,
        work: &mut StartWork,
        stop: &mut dyn FnMut() -> bool,
    ) -> Option<Solution> {
        let start = loop {
            if stop() {
                return None;
            }
            match self.runtime.attempt_zero.try_lock() {
                Ok(mut slot) => {
                    if let Some((plan, stats)) = slot.as_ref() {
                        work.construction_attempts = 1;
                        work.stats = stats.clone();
                        break plan.clone();
                    }
                    let mut once = config.clone();
                    once.max_restarts = 0;
                    let first = prepare_cold(self.instance, &once, None, work, stop);
                    // A cancelled attempt cannot prove a stall.
                    if stop()
                        || work.stats.repair_calls != 1
                        || (first.is_none() && !work.cold_exhausted)
                    {
                        return None;
                    }
                    *slot = Some((first.clone(), work.stats.clone()));
                    break first;
                }
                Err(std::sync::TryLockError::Poisoned(_)) => return None,
                Err(std::sync::TryLockError::WouldBlock) => {
                    thread::sleep(Duration::from_micros(40));
                }
            }
        };
        start.or_else(|| crate::dispatch::cold_from(self.instance, config, None, work, stop, 1))
    }

    fn initialize(
        self,
        summary: &mut WorkerSummary,
        work: &mut StartWork,
        incumbents: &mut WorkerIncumbents<'_>,
        stop: &mut dyn FnMut() -> bool,
    ) -> Option<(Solution, StartKind)> {
        let config = incumbents.config;
        let policy = self
            .diverse
            .then(|| StartPolicy::for_worker(summary.worker_id));
        let mut retained_warm = None;
        if let Some(projected) = self
            .projected
            .filter(|_| !policy.is_some_and(StartPolicy::fresh_only))
        {
            summary.warm_start_attempted = !stop();
            if summary.warm_start_attempted {
                if let Some((warm, status)) = prepare_warm(
                    self.instance,
                    config,
                    projected,
                    self.projection_unchanged,
                    work,
                    stop,
                ) {
                    if !incumbents.check(0, StartKind::Warm, &warm) {
                        return None;
                    }
                    summary.warm_start = status;
                    let Some(removal) = policy.and_then(StartPolicy::warm_removal_percent) else {
                        return Some((warm, StartKind::Warm));
                    };
                    let perturbed = work.construct(|| {
                        perturb_warm(
                            self.instance,
                            config.fleet,
                            &warm,
                            config.engine.seed,
                            removal,
                            stop,
                        )
                    });
                    if let Some(mut candidate) = perturbed {
                        #[cfg(feature = "repair-profile")]
                        crate::repair_profile::site(crate::repair_profile::Site::PerturbedWarm);
                        if work.repair(self.instance, config, &mut candidate, stop)
                            == RepairOutcome::Feasible
                            && incumbents.check(0, StartKind::PerturbedWarm, &candidate)
                        {
                            return Some((candidate, StartKind::PerturbedWarm));
                        }
                    }
                    retained_warm = Some(warm);
                }
            }
        }
        let fresh = {
            #[cfg(feature = "repair-experiments")]
            if crate::repair_flags::enabled(19) && !self.diverse && !self.previous_provided {
                self.shared_cold(config, work, stop)
            } else {
                prepare_cold(self.instance, config, policy, work, stop)
            }
            #[cfg(not(feature = "repair-experiments"))]
            prepare_cold(self.instance, config, policy, work, stop)
        };
        let fresh = fresh.or_else(|| {
            if self.runtime.experiments.packing_fallback && incumbents.best.is_none() {
                work.prepare_packing(self.instance, config, self.runtime.start, stop)
            } else {
                None
            }
        });
        if let Some(candidate) = fresh {
            if incumbents.check(0, StartKind::Cold, &candidate) {
                return Some((candidate, StartKind::Cold));
            }
        }
        retained_warm.map(|warm| (warm, StartKind::Warm))
    }

    fn improve(
        self,
        initial: Solution,
        start: StartKind,
        summary: &mut WorkerSummary,
        incumbents: &mut WorkerIncumbents<'_>,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<SearchStats, SolveError> {
        let runtime = self.runtime;
        let worker_id = incumbents.worker_id;
        let mut engine = incumbents.config.engine.clone();
        let fleet = incumbents.config.fleet;
        let retained = incumbents
            .best
            .as_ref()
            .map(|best| Arc::clone(&best.incumbent));
        let checked_best = Cell::new(incumbents.cost());
        let mut emit = |iteration, solution: &Solution| {
            incumbents.check(iteration, start, solution);
            checked_best.set(incumbents.cost());
        };
        let mut after_initial = |solution: &Solution| {
            summary.initial_local_cost = Some(solution.f);
            summary.initial_local_edges = Some(edge_hash(solution));
        };
        let allow_imports = self.cooperative && worker_id >= 4;
        let mut boundary = |boundary: SearchBoundary<'_>| {
            if boundary.stagnant < STALL_ITERATIONS
                || (summary.stall_eligible && !boundary.can_import)
                || runtime.stopped()
            {
                return None;
            }
            let lock_at = self.detailed.then(Instant::now);
            let donor = runtime.best_for_exchange.lock().unwrap().clone();
            summary.snapshot_lock_time += lock_at.map_or(Duration::ZERO, |at| at.elapsed());
            let donor = donor.filter(|donor| donor.worker_id != worker_id)?;
            if checked_best
                .get()
                .is_some_and(|own| strictly_better(donor.incumbent.cost, own))
            {
                summary.stall_eligible = true;
            }
            if !boundary.can_import {
                return None;
            }
            let begin = Instant::now();
            let imported =
                prepare_import(self.instance, fleet, boundary.reference, &donor.incumbent);
            summary.import_time += begin.elapsed();
            match imported {
                Ok(solution) if !runtime.stopped() => solution,
                Ok(_) => None,
                Err(error) => {
                    runtime.fail(ParallelError::Dispatch {
                        worker_id,
                        source: error.into(),
                    });
                    None
                }
            }
        };
        let hooks = DispatchInstrumentation {
            profile: &mut summary.profile,
            detailed: self.detailed,
            boundary: runtime.observe_stalls.then_some(&mut boundary as &mut _),
            allow_imports,
            after_initial_local: Some(&mut after_initial),
            initial_best: retained.as_ref().map(|snapshot| &snapshot.solution),
        };
        if let Some(deadline) = runtime.deadline {
            engine.budget = Budget::Time(deadline.saturating_duration_since(Instant::now()));
        }
        match runtime.experiments.publication {
            Publication::Off => improve_dispatch_profiled(
                self.instance,
                &engine,
                initial,
                fleet,
                stop,
                &mut emit,
                hooks,
            ),
            publication => improve_dispatch_profiled_experimental(
                self.instance,
                &engine,
                initial,
                fleet,
                stop,
                &mut emit,
                hooks,
                publication,
            ),
        }
    }
}

#[cfg(test)]
mod tests;
