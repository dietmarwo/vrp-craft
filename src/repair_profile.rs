//! Optional worker-local diagnostics and untimed capture for production repair.

use std::cell::RefCell;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Instant;

use crate::{
    checker::Fleet,
    improvement::{RepairOutcome, RepairReport},
    instance::Instance,
    moves::Move,
    solution::Solution,
};

mod corpus;
pub use corpus::{
    fingerprint, read_corpus, replay, validate_state, write_corpus, Capture, Corpus, Snapshot,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileMode {
    Counters,
    Timers,
    Capture,
}

impl ProfileMode {
    fn label(self) -> &'static str {
        match self {
            Self::Counters => "counters",
            Self::Timers => "timers",
            Self::Capture => "capture",
        }
    }
}

#[derive(Clone, Copy)]
struct Config {
    mode: ProfileMode,
    sample_every: u64,
    stratum_capacity: usize,
}

static CONFIG: OnceLock<Config> = OnceLock::new();

pub fn configure(mode: ProfileMode, sample_every: u64) -> Result<(), &'static str> {
    if sample_every == 0 {
        return Err("repair profile sampling interval must be positive");
    }
    let budget = if mode == ProfileMode::Capture {
        std::env::var("REPAIR_CAPTURE_BUDGET")
            .map_or(Ok(4096), |value| value.parse::<usize>())
            .map_err(|_| "invalid REPAIR_CAPTURE_BUDGET")?
    } else {
        4096
    };
    if !(64..=4096).contains(&budget) || budget % 64 != 0 {
        return Err("REPAIR_CAPTURE_BUDGET must be a multiple of 64 between 64 and 4096");
    }
    CONFIG
        .set(Config {
            mode,
            sample_every,
            stratum_capacity: budget / 64,
        })
        .map_err(|_| "repair profiling is already configured")
}

pub fn file_sha256(path: &Path) -> io::Result<String> {
    let output = Command::new("sha256sum").arg("--").arg(path).output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "sha256sum failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    // A filename that needs escaping causes GNU sha256sum to add a leading backslash.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let hash = stdout
        .trim_start_matches('\\')
        .split_whitespace()
        .next()
        .unwrap_or("");
    if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::Error::other("could not read instance SHA-256"));
    }
    Ok(hash.into())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Site {
    Cold(u64),
    Warm,
    PerturbedWarm,
    Search(u64),
}

impl Site {
    fn group(self) -> usize {
        match self {
            Self::Cold(_) => 0,
            Self::Warm => 1,
            Self::PerturbedWarm => 2,
            Self::Search(_) => 3,
        }
    }
}

#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Region {
    Occupancy,
    Browse,
    Ranking,
    Application,
    Intra,
    Invalidation,
    Rebrowse,
    Cleanup,
}

const REGIONS: [&str; 8] = [
    "occupancy",
    "browse",
    "ranking",
    "application",
    "intra",
    "invalidation",
    "rebrowse",
    "cleanup",
];
const OUTCOMES: [&str; 4] = ["initially_feasible", "repaired", "stalled", "interrupted"];
const SITES: [&str; 4] = ["cold", "warm", "perturbed_warm", "search"];
const STRATA: [&str; 8] = [
    "easy",
    "heavy",
    "initially_feasible",
    "stalled",
    "near_tie",
    "empty_slot",
    "long_tail",
    "other",
];
const MOVE_NAMES: [&str; 6] = [
    "shift",
    "swap",
    "cross",
    "cross_inverted",
    "swap_star",
    "two_opt",
];

pub fn move_kind(movement: Move) -> usize {
    match movement {
        Move::Shift { .. } => 0,
        Move::Swap { .. } => 1,
        Move::Cross { .. } => 2,
        Move::CrossInverted { .. } => 3,
        Move::SwapStar { .. } => 4,
        Move::TwoOpt { .. } => 5,
    }
}

macro_rules! counters {
    ($($field:ident),* $(,)?) => {
        #[derive(Clone, Debug, Default)]
        pub struct Counters {
            $(pub $field: u64,)*
            pub move_calls: [u64; 6],
            pub intra_move_calls: [u64; 6],
            pub live_pair_histogram: [u64; 8],
        }

        impl Counters {
            fn write(&self, out: &mut impl Write) -> io::Result<()> {
                write!(out, "{{")?;
                $(write!(out, "\"{}\":{},", stringify!($field), self.$field)?;)*
                write!(out, "\"move_calls\":")?;
                object(out, &MOVE_NAMES, &self.move_calls)?;
                write!(out, ",\"intra_move_calls\":")?;
                object(out, &MOVE_NAMES, &self.intra_move_calls)?;
                write!(out, ",\"live_pair_histogram\":")?;
                object(out, &["0", "1", "2-3", "4-7", "8-15", "16-31", "32-63", "64+"],
                       &self.live_pair_histogram)?;
                write!(out, "}}")
            }
        }
    };
}

counters!(
    dirty_routes,
    dirty_nodes,
    feasible_routes,
    overloaded_routes,
    depot_probes,
    knn_visits,
    detached_skips,
    same_route_skips,
    feasibility_skips,
    rejected_gains,
    occupancy_rejections,
    cost_evaluations,
    insertion_probes,
    pair_inserts,
    pair_replacements,
    sort_comparisons,
    invalidations,
    rescans,
    accepted_inter,
    accepted_intra,
    accepted_occupancy,
    shifted_customers,
    inter_transfers,
    link_rebuilds,
    nodes_relinked,
    observed_allocations,
    new_routes,
    restored_slots,
    insertion_cache_hits,
    insertion_cache_misses,
    insertion_cache_invalidations,
    starting_excess,
    remaining_excess,
);

#[derive(Clone, Copy, Debug, Default)]
struct Bucket {
    calls: u64,
    sampled: u64,
    elapsed_ns: u64,
}

#[derive(Clone, Debug)]
pub struct WorkerProfile {
    pub worker_id: usize,
    pub seed: u64,
    sites: [u64; 4],
    cold_attempts: Vec<u64>,
    warm_bypasses: u64,
    counters: Counters,
    regions_ns: [u64; REGIONS.len()],
    buckets: [Bucket; OUTCOMES.len()],
    buckets_by_site: [[Bucket; OUTCOMES.len()]; SITES.len()],
    strata: [u64; STRATA.len()],
    capture: [Vec<Capture>; STRATA.len()],
}

impl WorkerProfile {
    fn new(worker_id: usize, seed: u64) -> Self {
        Self {
            worker_id,
            seed,
            sites: [0; SITES.len()],
            cold_attempts: Vec::new(),
            warm_bypasses: 0,
            counters: Counters::default(),
            regions_ns: [0; REGIONS.len()],
            buckets: [Bucket::default(); OUTCOMES.len()],
            buckets_by_site: [[Bucket::default(); OUTCOMES.len()]; SITES.len()],
            strata: [0; STRATA.len()],
            capture: Default::default(),
        }
    }
}

struct Context {
    profile: WorkerProfile,
    config: Config,
    site: Site,
    calls: u64,
    active: Option<Call>,
}

struct Call {
    site: Site,
    sampled: bool,
    clock: Option<Instant>,
    capture: Option<Capture>,
    near_tie: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MovePhase {
    Inter,
    Intra,
    Occupancy,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Applied {
    movement: Move,
    cost: u64,
    evaluation: u64,
    gain: i64,
    phase: MovePhase,
}

thread_local! {
    static WORKER: RefCell<Option<Context>> = const { RefCell::new(None) };
    static TRACE: RefCell<Option<Vec<Applied>>> = const { RefCell::new(None) };
}

pub struct Worker(Option<Option<Context>>);

impl Worker {
    pub fn start(worker_id: usize, seed: u64) -> Self {
        let Some(&config) = CONFIG.get() else {
            return Self(None);
        };
        Self(Some(WORKER.with_borrow_mut(|slot| {
            slot.replace(Context {
                profile: WorkerProfile::new(worker_id, seed),
                config,
                site: Site::Cold(0),
                calls: 0,
                active: None,
            })
        })))
    }

    pub fn finish(mut self) -> Option<WorkerProfile> {
        let previous = self.0.take()?;
        WORKER.with_borrow_mut(|slot| {
            std::mem::replace(slot, previous).map(|context| context.profile)
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(previous) = self.0.take() {
            WORKER.with_borrow_mut(|slot| *slot = previous);
        }
    }
}

pub fn site(site: Site) {
    WORKER.with_borrow_mut(|slot| {
        if let Some(context) = slot {
            context.site = site;
        }
    });
}

pub fn warm_bypass() {
    WORKER.with_borrow_mut(|slot| {
        if let Some(context) = slot {
            context.profile.warm_bypasses += 1;
        }
    });
}

pub fn count(update: impl FnOnce(&mut Counters)) {
    WORKER.with_borrow_mut(|slot| {
        if let Some(context) = slot {
            if context.config.mode == ProfileMode::Counters
                && context.active.as_ref().is_some_and(|call| call.sampled)
            {
                update(&mut context.profile.counters);
            }
        }
    });
}

pub fn live_pairs(pairs: usize) {
    count(|counters| {
        let bucket = pairs
            .checked_ilog2()
            .map_or(0, |log| (log as usize + 1).min(7));
        counters.live_pair_histogram[bucket] += 1;
    });
}

pub fn near_tie(first: f64, second: f64) {
    if (second - first).abs() <= 1e-9 * first.abs().max(1.0) {
        WORKER.with_borrow_mut(|slot| {
            if let Some(call) = slot.as_mut().and_then(|context| context.active.as_mut()) {
                call.near_tie = true;
            }
        });
    }
}

pub fn applied(movement: Move, evaluation: f64, gain: i64, phase: MovePhase) {
    let entry = Applied {
        movement,
        cost: 0,
        evaluation: evaluation.to_bits(),
        gain,
        phase,
    };
    WORKER.with_borrow_mut(|slot| {
        if let Some(context) = slot {
            if let Some(call) = &mut context.active {
                if let Some(capture) = &mut call.capture {
                    capture.trace.push(entry.clone());
                }
                if context.config.mode == ProfileMode::Counters && call.sampled {
                    match phase {
                        MovePhase::Inter => context.profile.counters.accepted_inter += 1,
                        MovePhase::Intra => context.profile.counters.accepted_intra += 1,
                        MovePhase::Occupancy => context.profile.counters.accepted_occupancy += 1,
                    }
                }
            }
        }
    });
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.push(entry);
        }
    });
}

pub fn applied_cost(cost: f64) {
    let update = |trace: &mut Vec<Applied>| {
        if let Some(applied) = trace.last_mut() {
            applied.cost = cost.to_bits();
        }
    };
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            update(trace);
        }
    });
    WORKER.with_borrow_mut(|slot| {
        if let Some(record) = slot
            .as_mut()
            .and_then(|context| context.active.as_mut())
            .and_then(|call| call.capture.as_mut())
        {
            update(&mut record.trace);
        }
    });
}

pub struct RegionTimer(Option<(Region, Instant)>);

pub fn time(region: Region) -> RegionTimer {
    let enabled = WORKER.with_borrow(|slot| {
        slot.as_ref()
            .and_then(|context| context.active.as_ref())
            .is_some_and(|call| call.clock.is_some())
    });
    RegionTimer(enabled.then(|| (region, Instant::now())))
}

impl Drop for RegionTimer {
    fn drop(&mut self) {
        if let Some((region, start)) = self.0 {
            let elapsed = elapsed_ns(start);
            WORKER.with_borrow_mut(|slot| {
                if let Some(context) = slot {
                    context.profile.regions_ns[region as usize] += elapsed;
                }
            });
        }
    }
}

fn elapsed_ns(start: Instant) -> u64 {
    start.elapsed().as_nanos().try_into().unwrap_or(u64::MAX)
}

pub struct RepairCall(Option<Option<Call>>);

fn excess(solution: &Solution, capacity: i64) -> u64 {
    (0..solution.routes.len())
        .map(|r| (solution.load(r) - capacity).max(0) as u64)
        .sum()
}

pub fn begin(
    solution: &Solution,
    instance: &Instance,
    limit_adj: usize,
    fleet: Fleet,
    epsilon: f64,
) -> RepairCall {
    RepairCall(WORKER.with_borrow_mut(|slot| {
        let context = slot.as_mut()?;
        let site = context.site;
        context.profile.sites[site.group()] += 1;
        if let Site::Cold(attempt) = site {
            let attempt = attempt as usize;
            if context.profile.cold_attempts.len() <= attempt {
                context.profile.cold_attempts.resize(attempt + 1, 0);
            }
            context.profile.cold_attempts[attempt] += 1;
        }
        let sampled =
            (context.calls + context.profile.worker_id as u64) % context.config.sample_every == 0;
        context.calls += 1;
        let start_excess = if sampled && context.config.mode != ProfileMode::Timers {
            excess(solution, instance.capacity)
        } else {
            0
        };
        if sampled && context.config.mode == ProfileMode::Counters {
            let counters = &mut context.profile.counters;
            counters.starting_excess += start_excess;
            for (route, nodes) in solution.routes.iter().enumerate() {
                if solution.load(route) > instance.capacity {
                    counters.overloaded_routes += 1;
                } else {
                    counters.feasible_routes += 1;
                }
                if solution.modified[route] {
                    counters.dirty_routes += 1;
                    counters.dirty_nodes += nodes
                        .iter()
                        .copied()
                        .chain([solution.depot(route)])
                        .filter(|&node| solution.node_modified[node])
                        .count() as u64;
                }
            }
        }
        let capture = (sampled && context.config.mode == ProfileMode::Capture).then(|| Capture {
            worker_id: context.profile.worker_id,
            seed: context.profile.seed,
            site,
            limit_adj,
            fleet,
            epsilon,
            state: Snapshot::from_solution(solution, instance),
            outcome: RepairOutcome::Interrupted,
            moves: 0,
            post: 0,
            trace: Vec::new(),
            stratum: 0,
            start_excess,
        });
        let clock = (sampled && context.config.mode == ProfileMode::Timers).then(Instant::now);
        Some(context.active.replace(Call {
            site,
            sampled,
            clock,
            capture,
            near_tie: false,
        }))
    }))
}

pub fn finish(report: &RepairReport, solution: &Solution) {
    WORKER.with_borrow_mut(|slot| {
        let Some(context) = slot else { return };
        let Some(call) = context.active.take() else {
            return;
        };
        let outcome = match report.outcome {
            RepairOutcome::Feasible if report.moves == 0 => 0,
            RepairOutcome::Feasible => 1,
            RepairOutcome::Stalled => 2,
            RepairOutcome::Interrupted => 3,
        };
        let elapsed = call.clock.map_or(0, elapsed_ns);
        for bucket in [
            &mut context.profile.buckets[outcome],
            &mut context.profile.buckets_by_site[call.site.group()][outcome],
        ] {
            bucket.calls += 1;
            bucket.sampled += u64::from(call.sampled);
            bucket.elapsed_ns += elapsed;
        }
        if let Some(mut record) = call.capture {
            let stratum = capture_stratum(&record, outcome, call.near_tie);
            context.profile.strata[stratum] += 1;
            if report.outcome != RepairOutcome::Interrupted {
                record.stratum = stratum;
                record.outcome = report.outcome;
                record.moves = report.moves;
                record.post = fingerprint(solution);
                retain_capture(
                    &mut context.profile.capture[stratum],
                    record,
                    context.profile.strata[stratum],
                    context.config.stratum_capacity,
                );
            }
        }
    });
}

pub fn remaining_excess(solution: &Solution, capacity: i64) {
    count(|counters| counters.remaining_excess += excess(solution, capacity));
}

impl Drop for RepairCall {
    fn drop(&mut self) {
        if let Some(previous) = self.0.take() {
            WORKER.with_borrow_mut(|slot| {
                if let Some(context) = slot {
                    context.active = previous;
                }
            });
        }
    }
}

fn capture_stratum(record: &Capture, outcome: usize, near_tie: bool) -> usize {
    if outcome == 2 {
        3
    } else if record.state.routes.iter().any(Vec::is_empty) {
        5
    } else if outcome == 0 {
        2
    } else if record.trace.len() >= 32 {
        6
    } else if near_tie {
        4
    } else if record.start_excess >= record.state.capacity as u64 {
        1
    } else if record.trace.len() <= 3 {
        0
    } else {
        7
    }
}

fn retain_capture(samples: &mut Vec<Capture>, record: Capture, seen: u64, cap: usize) {
    if samples.len() < cap {
        samples.push(record);
    } else {
        let key = record
            .seed
            .wrapping_add(seen.wrapping_mul(0x9e3779b97f4a7c15));
        let slot = (mix(key) % seen) as usize;
        if slot < cap {
            samples[slot] = record;
        }
    }
}

pub(crate) fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

fn object(out: &mut impl Write, names: &[&str], values: &[u64]) -> io::Result<()> {
    write!(out, "{{")?;
    for (index, (name, value)) in names.iter().zip(values).enumerate() {
        write!(
            out,
            "{}\"{}\":{}",
            if index == 0 { "" } else { "," },
            name,
            value
        )?;
    }
    write!(out, "}}")
}

fn write_buckets(out: &mut impl Write, buckets: &[Bucket; OUTCOMES.len()]) -> io::Result<()> {
    write!(out, "{{")?;
    for (index, (name, bucket)) in OUTCOMES.iter().zip(buckets).enumerate() {
        write!(
            out,
            "{}\"{}\":{{\"calls\":{},\"sampled\":{},\"elapsed_ns\":{}}}",
            if index == 0 { "" } else { "," },
            name,
            bucket.calls,
            bucket.sampled,
            bucket.elapsed_ns
        )?;
    }
    write!(out, "}}")
}

pub fn write_diagnostics<'a>(
    mut out: impl Write,
    profiles: impl IntoIterator<Item = &'a WorkerProfile>,
) -> io::Result<()> {
    let config = CONFIG
        .get()
        .ok_or_else(|| io::Error::other("repair profiling is not configured"))?;
    write!(
        out,
        "{{\"schema\":1,\"mode\":\"{}\",\"sample_every\":{},\"workers\":[",
        config.mode.label(),
        config.sample_every
    )?;
    for (index, worker) in profiles.into_iter().enumerate() {
        write!(out, "{}{{\"worker_id\":{},\"seed\":{},\"warm_bypasses\":{},\"cold_attempts\":{:?},\"sites\":",
               if index == 0 { "" } else { "," }, worker.worker_id, worker.seed, worker.warm_bypasses,
               worker.cold_attempts)?;
        object(&mut out, &SITES, &worker.sites)?;
        write!(out, ",\"counters\":")?;
        worker.counters.write(&mut out)?;
        write!(out, ",\"regions_ns\":")?;
        object(&mut out, &REGIONS, &worker.regions_ns)?;
        write!(out, ",\"buckets\":")?;
        write_buckets(&mut out, &worker.buckets)?;
        write!(out, ",\"buckets_by_site\":{{")?;
        for (index, (site, buckets)) in SITES.iter().zip(&worker.buckets_by_site).enumerate() {
            write!(out, "{}\"{}\":", if index == 0 { "" } else { "," }, site)?;
            write_buckets(&mut out, buckets)?;
        }
        write!(out, "}},\"strata_seen\":")?;
        object(&mut out, &STRATA, &worker.strata)?;
        let saved = worker.capture.each_ref().map(|bucket| bucket.len() as u64);
        write!(out, ",\"strata_saved\":")?;
        object(&mut out, &STRATA, &saved)?;
        let total: u64 = worker.buckets.iter().map(|bucket| bucket.elapsed_ns).sum();
        let measured: u64 = worker.regions_ns.iter().sum();
        write!(
            out,
            ",\"unattributed_ns\":{}}}",
            total.saturating_sub(measured)
        )?;
    }
    writeln!(out, "]}}")
}
