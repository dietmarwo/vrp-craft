// The copied native module is compiled whole; most of it is unused here.
#![allow(dead_code, unused_imports)]

mod dp;
mod regions;
mod vrpddp;

use dp::{Limits, Region, Stage, Stop};
use regions::{Arm, Selector};
use std::fmt::Write as _;
use std::io::{self, Read};
use std::time::{Duration, Instant};
use vrpddp::{Instance, Route, Solution};

#[derive(Default)]
struct Record {
    regions: Vec<RegionResult>,
    stop: Option<Stop>,
    eligible: bool,
    planned: bool,
    ordinary_moves: u64,
    ordinary_improvements: u64,
}

struct RegionResult {
    rank: usize,
    region: Region,
    work: u64,
    cost: Option<i128>,
    masks: Option<[usize; 2]>,
}

fn operator(
    inst: &Instance,
    start: &Solution,
    arm: Arm,
    seed: u64,
    limits: &mut Limits,
) -> (Solution, Record) {
    let mut report = Record::default();
    let mut best = start.clone();
    let completion = if arm == Arm::Descent {
        report.eligible = true;
        apply_descent(inst, start, seed, limits, &mut best, &mut report)
    } else {
        apply_repair(inst, start, arm, seed, limits, &mut best, &mut report)
    };
    report.stop = completion.err();
    (best, report)
}

fn apply_descent(
    inst: &Instance,
    start: &Solution,
    seed: u64,
    limits: &Limits,
    best: &mut Solution,
    report: &mut Record,
) -> Result<(), Stop> {
    let (candidate, trace) =
        vrpddp::benchmark_descent(inst, start, seed, limits.deadline, limits.work)
            .map_err(|_| Stop::Invalid)?;
    report.ordinary_moves = trace.attempted_moves.iter().sum();
    report.ordinary_improvements = trace.accepted_moves.iter().sum();
    let candidate = candidate.ok_or(if limits.work == Some(trace.candidate_positions) {
        Stop::Work
    } else {
        Stop::Time
    })?;
    limits.check_time()?;
    let checked = inst
        .evaluate(&candidate.routes)
        .map_err(|_| Stop::Invalid)?;
    if checked.cost != candidate.cost {
        return Err(Stop::Invalid);
    }
    if checked.cost < best.cost {
        *best = checked;
    }
    Ok(())
}

fn apply_repair(
    inst: &Instance,
    start: &Solution,
    arm: Arm,
    seed: u64,
    limits: &mut Limits,
    best: &mut Solution,
    report: &mut Record,
) -> Result<(), Stop> {
    let mut selector = Selector::new(inst, &start.routes, arm, seed, limits)?;
    report.eligible = selector.count() > 0;
    let cost_by_route: Vec<_> = start
        .routes
        .iter()
        .map(|route| inst.route_cost(route).ok_or(Stop::Invalid))
        .collect::<Result<_, _>>()?;
    let mut max_region_time = Duration::from_micros(500);
    for rank in 0..selector.count() {
        if limits
            .deadline
            .is_some_and(|end| end.saturating_duration_since(Instant::now()) < max_region_time)
        {
            report.planned = true;
            break;
        }
        let region_start = Instant::now();
        let Some(region) = selector.select(rank) else {
            continue;
        };
        let attempts_before = limits.counters.attempts;
        let outcome = dp::solve(inst, &region, limits);
        let (cost, masks, replacement) = match outcome {
            Ok(value) => value,
            Err(stop) => {
                report.regions.push(RegionResult {
                    rank,
                    region,
                    work: limits.counters.attempts - attempts_before,
                    cost: None,
                    masks: None,
                });
                return Err(stop);
            }
        };
        let whole_cost = i128::from(start.cost)
            - i128::from(cost_by_route[region.pair[0]])
            - i128::from(cost_by_route[region.pair[1]])
            + cost;
        // Each complete region contains its exact incumbent subsequences.
        if whole_cost > i128::from(start.cost) {
            return Err(Stop::Invalid);
        }
        limits.checkpoint(Stage::Commit)?;
        if whole_cost < i128::from(best.cost) {
            let mut candidate = start.routes.clone();
            let [first, second] = replacement;
            candidate[region.pair[0]] = first;
            candidate[region.pair[1]] = second;
            candidate.retain(|route| !route.is_empty());
            let checked = inst.evaluate(&candidate).map_err(|_| Stop::Invalid)?;
            if i128::from(checked.cost) != whole_cost || checked.routes.len() > start.routes.len() {
                return Err(Stop::Invalid);
            }
            limits.check_time()?;
            *best = checked;
        }
        report.regions.push(RegionResult {
            rank,
            region,
            work: limits.counters.attempts - attempts_before,
            cost: Some(cost),
            masks: Some(masks),
        });
        max_region_time = max_region_time.max(region_start.elapsed());
    }
    Ok(())
}

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn next(&mut self) -> Result<i64, String> {
        let (value, rest) = self.0.split_first_chunk::<8>().ok_or("short input")?;
        self.0 = rest;
        Ok(i64::from_le_bytes(*value))
    }

    fn number(&mut self) -> Result<usize, String> {
        usize::try_from(self.next()?).map_err(|error| error.to_string())
    }

    fn integers(&mut self, count: usize) -> Result<Vec<i64>, String> {
        (0..count).map(|_| self.next()).collect()
    }

    fn parse(&mut self) -> Result<(Instance, Solution), String> {
        let n = self.number()?;
        if n > 5000 || self.0.len() / 8 < (n + 1) * (n + 1) {
            return Err("invalid matrix dimensions".into());
        }
        let cap = self.next()?;
        let declared = self.next()?;
        let delivery = self.integers(n)?;
        let pickup = self.integers(n)?;
        let matrix = (0..=n)
            .map(|_| self.integers(n + 1))
            .collect::<Result<_, _>>()?;
        let instance = Instance::new(cap, delivery, pickup, matrix)?;
        let count = self.number()?;
        if count > 2 * n {
            return Err("invalid route count".into());
        }
        let mut routes = Vec::with_capacity(count);
        for _ in 0..count {
            let length = self.number()?;
            if length > 2 * n {
                return Err("invalid route length".into());
            }
            routes.push(
                (0..length)
                    .map(|_| self.number())
                    .collect::<Result<Route, _>>()?,
            );
        }
        if !self.0.is_empty() {
            return Err("trailing binary data".into());
        }
        let start = instance.evaluate(&routes)?;
        if start.cost != declared {
            return Err("declared cost disagrees with native evaluation".into());
        }
        Ok((instance, start))
    }
}

fn json_result(best: &Solution, record: Record, limits: Limits, elapsed: Duration) -> String {
    let count = record.regions.iter().filter(|r| r.cost.is_some()).count();
    let mut json = format!(
        r#"{{"cost":{},"routes":{:?},"eligible":{},"stop":"{}","regions_completed":{},"op_wall_ns":{},"ordinary_moves":{},"ordinary_improvements":{},"attempts":{},"labels_generated":{},"labels_rejected":{},"labels_dominated":{},"partitions":{},"subsets":{},"peak_table_bytes":{},"regions":["#,
        best.cost,
        best.routes,
        record.eligible,
        record.stop.map_or(
            if record.planned {
                "admission"
            } else {
                "completed"
            },
            Stop::name
        ),
        count,
        elapsed.as_nanos(),
        record.ordinary_moves,
        record.ordinary_improvements,
        limits.counters.attempts,
        limits.counters.generated,
        limits.counters.rejected,
        limits.counters.dominated,
        limits.counters.partitions,
        limits.counters.subsets,
        limits.counters.peak_table_bytes,
    );
    for (i, entry) in record.regions.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        let gaps = entry.region.routes.each_ref().map(|spec| {
            spec.open
                .iter()
                .enumerate()
                .filter_map(|(i, &open)| open.then_some(i))
                .collect::<Vec<_>>()
        });
        let fixed = entry.region.routes.each_ref().map(|spec| &spec.fixed);
        let cost = entry
            .cost
            .map_or("null".to_owned(), |cost| cost.to_string());
        let masks = entry
            .masks
            .map_or("null".to_owned(), |masks| format!("{masks:?}"));
        write!(json,
            r#"{{"rank":{},"pair":{:?},"movable":{:?},"fixed":{:?},"gaps":{:?},"work":{},"cost":{},"masks":{}}}"#,
            entry.rank, entry.region.pair, entry.region.movable, fixed, gaps, entry.work, cost, masks,
        ).unwrap();
    }
    json.push_str("]}");
    json
}

fn run() -> Result<(), String> {
    let started = Instant::now();
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [arm, ns, work, seed] = args.as_slice() else {
        return Err("usage: benchmark ARM WALL_NS WORK SEED".into());
    };
    let arm = Arm::parse(arm).ok_or("invalid arm")?;
    let ns = ns.parse::<u64>().map_err(|error| error.to_string())?;
    let work = work.parse::<u64>().map_err(|error| error.to_string())?;
    let seed = seed.parse::<u64>().map_err(|error| error.to_string())?;
    let mut limits = Limits {
        deadline: (ns > 0).then(|| started + Duration::from_nanos(ns)),
        work: (work > 0).then_some(work),
        ..Limits::default()
    };
    let mut bytes = Vec::new();
    io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    let (instance, incumbent) = Input(&bytes).parse()?;
    let (best, report) = operator(&instance, &incumbent, arm, seed, &mut limits);
    println!("{}", json_result(&best, report, limits, started.elapsed()));
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(p2_oracle)]
mod oracle;
