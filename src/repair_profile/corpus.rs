use std::io::{self, BufRead, Write};
use std::str::{FromStr, SplitAsciiWhitespace};

use crate::{
    checker::{check_routes, Fleet, COST_ABS_TOLERANCE, COST_REL_TOLERANCE},
    improvement::{make_feasible_until, RepairOutcome, RepairReport},
    instance::Instance,
    moves::Move,
    solution::Solution,
};

use super::{move_kind, Applied, MovePhase, Site, WorkerProfile, STRATA, TRACE};

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub dimension: usize,
    pub capacity: i64,
    pub routes: Vec<Vec<usize>>,
    pub modified: Vec<bool>,
    pub node_modified: Vec<bool>,
    pub objective: u64,
    pub costs: Vec<u64>,
    pub loads: Vec<i64>,
}

impl Snapshot {
    pub fn from_solution(solution: &Solution, instance: &Instance) -> Self {
        Self {
            dimension: instance.size(),
            capacity: instance.capacity,
            routes: solution.routes.clone(),
            modified: solution.modified.clone(),
            node_modified: solution.node_modified.clone(),
            objective: solution.f.to_bits(),
            costs: (0..solution.routes.len())
                .map(|route| solution.route_cost(route).to_bits())
                .collect(),
            loads: (0..solution.routes.len())
                .map(|route| solution.load(route))
                .collect(),
        }
    }

    pub fn restore(&self, instance: &Instance) -> io::Result<Solution> {
        let routes = self.routes.len();
        require(
            self.dimension == instance.size()
                && self.capacity == instance.capacity
                && self.modified.len() == routes
                && self.costs.len() == routes
                && self.loads.len() == routes
                && self.node_modified.len().checked_sub(routes) == Some(self.dimension),
            "invalid snapshot dimensions",
        )?;
        let mut seen = vec![false; self.dimension];
        for &customer in self.routes.iter().flatten() {
            require(
                customer > 0
                    && customer < self.dimension
                    && !std::mem::replace(&mut seen[customer], true),
                "invalid snapshot customer",
            )?;
        }
        let solution = self.restore_prevalidated(instance);
        require(
            (0..routes).all(|route| self.loads[route] == solution.load(route)),
            "snapshot loads differ",
        )?;
        validate_state(&solution, instance, None)?;
        Ok(solution)
    }

    /// The replay benchmark calls this after validating the record once outside timing.
    pub fn restore_prevalidated(&self, instance: &Instance) -> Solution {
        let mut solution = Solution::from_routes(self.dimension, self.routes.clone(), instance);
        solution.modified.clone_from(&self.modified);
        solution.node_modified.clone_from(&self.node_modified);
        solution.restore_costs(
            f64::from_bits(self.objective),
            self.costs.iter().copied().map(f64::from_bits).collect(),
        );
        solution
    }
}

#[derive(Clone, Debug)]
pub struct Capture {
    pub worker_id: usize,
    pub seed: u64,
    pub site: Site,
    pub limit_adj: usize,
    pub fleet: Fleet,
    pub epsilon: f64,
    pub state: Snapshot,
    pub outcome: RepairOutcome,
    pub moves: u64,
    pub post: u64,
    pub trace: Vec<Applied>,
    pub stratum: usize,
    pub start_excess: u64,
}

pub struct Corpus {
    pub instance_sha256: String,
    pub rounded: bool,
    pub knn_limit: usize,
    pub states: Vec<Capture>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn require(condition: bool, message: &'static str) -> io::Result<()> {
    if condition {
        Ok(())
    } else {
        Err(invalid(message))
    }
}

fn close(expected: f64, actual: f64) -> bool {
    actual.is_finite()
        && (actual - expected).abs()
            <= COST_ABS_TOLERANCE.max(COST_REL_TOLERANCE * expected.abs().max(actual.abs()))
}

/// Independently verify all derived links and sums, then check complete feasible routes.
pub fn validate_state(
    solution: &Solution,
    instance: &Instance,
    feasible: Option<Fleet>,
) -> io::Result<()> {
    let dimension = instance.size();
    let mut seen = vec![false; dimension];
    let mut objective = 0.0;
    for (vehicle, route) in solution.routes.iter().enumerate() {
        let depot = dimension + vehicle;
        require(
            solution.depot(vehicle) == depot
                && solution.route_of(depot) == vehicle
                && solution.accumulated_demand(depot) == 0,
            "invalid depot slot",
        )?;
        let mut prefix = 0;
        let mut previous = depot;
        let mut cost = 0.0;
        for &node in route {
            require(
                node > 0 && node < dimension && !std::mem::replace(&mut seen[node], true),
                "invalid customer coverage",
            )?;
            prefix += instance.demand[node];
            require(
                solution.prev(node) == previous
                    && solution.next(previous) == node
                    && solution.route_of(node) == vehicle
                    && solution.accumulated_demand(node) == prefix,
                "invalid customer links or prefix",
            )?;
            cost += instance.dist(solution.id(previous), node);
            previous = node;
        }
        cost += instance.dist(solution.id(previous), 0);
        objective += cost;
        require(
            solution.prev(depot) == previous
                && solution.next(previous) == depot
                && solution.load(vehicle) == prefix
                && close(cost, solution.route_cost(vehicle)),
            "invalid route links, load or cost",
        )?;
    }
    for (node, &seen) in seen.iter().enumerate() {
        if !seen {
            require(
                solution.route_of(node) == usize::MAX
                    && solution.next(node) == usize::MAX
                    && solution.prev(node) == usize::MAX
                    && solution.accumulated_demand(node) == 0,
                "invalid detached node",
            )?;
        }
    }
    require(
        close(objective, solution.f),
        "invalid accumulated objective",
    )?;
    if let Some(fleet) = feasible {
        let result = check_routes(instance, &solution.routes, fleet, None)
            .map_err(|error| invalid(format!("independent checker: {error}")))?;
        require(
            close(result.cost.as_f64(), solution.f),
            "independent checker objective differs",
        )?;
    }
    Ok(())
}

/// Digest every field repair can read or mutate, including incremental float bits.
pub fn fingerprint(solution: &Solution) -> u64 {
    let mut value = 0xcbf29ce484222325_u64;
    let mut add = |item: u64| {
        value = (value ^ item).wrapping_mul(0x100000001b3);
    };
    add(solution.f.to_bits());
    add(solution.routes.len() as u64);
    for (route, nodes) in solution.routes.iter().enumerate() {
        add(nodes.len() as u64);
        for &node in nodes {
            add(node as u64);
        }
        add(solution.load(route) as u64);
        add(solution.route_cost(route).to_bits());
        add(solution.modified[route].into());
    }
    add(solution.node_modified.len() as u64);
    for (node, &modified) in solution.node_modified.iter().enumerate() {
        add(modified.into());
        add(solution.prev(node) as u64);
        add(solution.next(node) as u64);
        add(solution.route_of(node) as u64);
        add(solution.accumulated_demand(node) as u64);
    }
    value
}

pub fn replay(
    record: &Capture,
    instance: &Instance,
) -> io::Result<(RepairReport, Solution, Vec<Applied>)> {
    let mut solution = record.state.restore(instance)?;
    TRACE.with_borrow_mut(|slot| {
        assert!(slot.is_none(), "nested repair replay");
        *slot = Some(Vec::new());
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TRACE.with_borrow_mut(|slot| *slot = None);
        }
    }
    let _reset = Reset;
    let report = make_feasible_until(
        &mut solution,
        instance,
        record.limit_adj,
        record.fleet,
        record.epsilon,
        &mut || false,
    );
    let trace = TRACE.with_borrow_mut(|slot| slot.take().unwrap());
    validate_state(
        &solution,
        instance,
        (report.outcome == RepairOutcome::Feasible).then_some(record.fleet),
    )?;
    if solution.routes.iter().map(Vec::len).sum::<usize>()
        != record.state.routes.iter().map(Vec::len).sum::<usize>()
    {
        return Err(invalid("repair changed the number of customers"));
    }
    Ok((report, solution, trace))
}

fn fleet_fields(fleet: Fleet) -> (u8, usize) {
    match fleet {
        Fleet::AtMost(k) => (0, k),
        Fleet::Exactly(k) => (1, k),
    }
}

fn outcome_field(outcome: RepairOutcome) -> u8 {
    match outcome {
        RepairOutcome::Feasible => 0,
        RepairOutcome::Stalled => 1,
        RepairOutcome::Interrupted => 2,
    }
}

fn write_list(
    out: &mut impl Write,
    list: impl IntoIterator<Item = impl std::fmt::Display>,
) -> io::Result<()> {
    for value in list {
        write!(out, " {value}")?;
    }
    Ok(())
}

fn write_capture(out: &mut impl Write, record: &Capture) -> io::Result<()> {
    let state = &record.state;
    let (fleet_flag, fleet_limit) = fleet_fields(record.fleet);
    let progress = match record.site {
        Site::Cold(attempt) | Site::Search(attempt) => attempt,
        _ => 0,
    };
    write!(
        out,
        "{} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
        record.worker_id,
        record.seed,
        record.site.group(),
        progress,
        record.limit_adj,
        fleet_flag,
        fleet_limit,
        record.epsilon.to_bits(),
        state.dimension,
        state.capacity,
        state.routes.len(),
        state.objective,
        outcome_field(record.outcome),
        record.moves,
        record.post,
        record.stratum
    )?;
    write!(out, " {}", record.start_excess)?;
    for route in &state.routes {
        write!(out, " {}", route.len())?;
        write_list(out, route)?;
    }
    write_list(out, state.modified.iter().map(|&flag| u8::from(flag)))?;
    write_list(out, state.node_modified.iter().map(|&flag| u8::from(flag)))?;
    write_list(out, &state.costs)?;
    write_list(out, &state.loads)?;
    write!(out, " {}", record.trace.len())?;
    for step in &record.trace {
        let phase = match step.phase {
            MovePhase::Inter => 0,
            MovePhase::Intra => 1,
            MovePhase::Occupancy => 2,
        };
        write!(
            out,
            " {} {phase} {} {} {}",
            move_kind(step.movement),
            step.evaluation,
            step.cost,
            step.gain
        )?;
        match step.movement {
            Move::Shift { a, b }
            | Move::Swap { a, b }
            | Move::Cross { a, b }
            | Move::CrossInverted { a, b }
            | Move::TwoOpt { a, b } => write!(out, " {a} {b}")?,
            Move::SwapStar {
                a,
                b,
                prev_a,
                prev_b,
            } => write!(out, " {a} {b} {prev_a} {prev_b}")?,
        }
    }
    writeln!(out)
}

pub fn write_corpus<'a>(
    mut out: impl Write,
    profiles: impl IntoIterator<Item = &'a WorkerProfile>,
    instance_sha256: &str,
    rounded: bool,
    knn_limit: usize,
) -> io::Result<()> {
    require(
        instance_sha256.len() == 64 && instance_sha256.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid SHA-256",
    )?;
    writeln!(
        out,
        "AILS-REPAIR 1 {instance_sha256} {} {knn_limit}",
        u8::from(rounded)
    )?;
    let mut count = 0;
    for profile in profiles {
        for record in profile.capture.iter().flatten() {
            count += 1;
            require(count <= 4096, "repair corpus exceeds 4096 states")?;
            write_capture(&mut out, record)?;
        }
    }
    Ok(())
}

struct Fields<'a>(SplitAsciiWhitespace<'a>);
impl Fields<'_> {
    fn next<T: FromStr>(&mut self) -> io::Result<T> {
        self.0
            .next()
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| invalid("missing or invalid corpus field"))
    }

    fn flag(&mut self) -> io::Result<bool> {
        match self.next::<u8>()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("invalid corpus boolean")),
        }
    }

    fn many<T>(
        &mut self,
        count: usize,
        read: impl Fn(&mut Self) -> io::Result<T>,
    ) -> io::Result<Vec<T>> {
        // Collection starts empty, so a bad declared size cannot trigger a huge allocation.
        (0..count).map(|_| read(self)).collect()
    }

    fn end(&mut self) -> io::Result<()> {
        require(self.0.next().is_none(), "unexpected extra corpus fields")
    }
}

fn read_move(fields: &mut Fields<'_>) -> io::Result<Applied> {
    let kind = fields.next::<u8>()?;
    let phase = match fields.next::<u8>()? {
        0 => MovePhase::Inter,
        1 => MovePhase::Intra,
        2 => MovePhase::Occupancy,
        _ => return Err(invalid("invalid move phase")),
    };
    let evaluation = fields.next()?;
    let cost = fields.next()?;
    let gain = fields.next()?;
    let a = fields.next()?;
    let b = fields.next()?;
    let movement = match kind {
        0 => Move::Shift { a, b },
        1 => Move::Swap { a, b },
        2 => Move::Cross { a, b },
        3 => Move::CrossInverted { a, b },
        4 => Move::SwapStar {
            a,
            b,
            prev_a: fields.next()?,
            prev_b: fields.next()?,
        },
        5 => Move::TwoOpt { a, b },
        _ => return Err(invalid("invalid move kind")),
    };
    require(
        f64::from_bits(cost).is_finite() && f64::from_bits(evaluation).is_finite(),
        "nonfinite captured move",
    )?;
    Ok(Applied {
        movement,
        cost,
        evaluation,
        gain,
        phase,
    })
}

fn read_capture(line: &str) -> io::Result<Capture> {
    let mut fields = Fields(line.split_ascii_whitespace());
    let worker_id = fields.next()?;
    let seed = fields.next()?;
    let site_group = fields.next::<u8>()?;
    let progress = fields.next()?;
    let site = match site_group {
        0 => Site::Cold(progress),
        1 if progress == 0 => Site::Warm,
        2 if progress == 0 => Site::PerturbedWarm,
        3 => Site::Search(progress),
        _ => return Err(invalid("invalid repair call site")),
    };
    let limit_adj = fields.next()?;
    let exact = fields.flag()?;
    let k = fields.next()?;
    let fleet = if exact {
        Fleet::Exactly(k)
    } else {
        Fleet::AtMost(k)
    };
    let epsilon = f64::from_bits(fields.next()?);
    let dimension = fields.next::<usize>()?;
    let capacity = fields.next()?;
    let route_count = fields.next::<usize>()?;
    let objective = fields.next()?;
    let outcome = match fields.next::<u8>()? {
        0 => RepairOutcome::Feasible,
        1 => RepairOutcome::Stalled,
        _ => return Err(invalid("invalid capture outcome")),
    };
    let moves = fields.next()?;
    let post = fields.next()?;
    let stratum = fields.next()?;
    let start_excess = fields.next()?;
    require(
        worker_id < 8 && stratum < STRATA.len() && epsilon.is_finite(),
        "invalid capture worker, sampling stratum, or epsilon",
    )?;
    let routes = fields.many(route_count, |fields| {
        let n = fields.next()?;
        fields.many(n, Fields::next)
    })?;
    let modified = fields.many(route_count, Fields::flag)?;
    let slots = dimension
        .checked_add(route_count)
        .ok_or_else(|| invalid("snapshot dimensions overflow"))?;
    let node_modified = fields.many(slots, Fields::flag)?;
    let costs = fields.many(route_count, Fields::next)?;
    let loads = fields.many(route_count, Fields::next)?;
    let trace_len = fields.next()?;
    let trace = fields.many(trace_len, read_move)?;
    require(
        trace_len as u64 == moves,
        "trace length differs from accepted move count",
    )?;
    fields.end()?;
    let state = Snapshot {
        dimension,
        capacity,
        routes,
        modified,
        node_modified,
        objective,
        costs,
        loads,
    };
    Ok(Capture {
        worker_id,
        seed,
        site,
        limit_adj,
        fleet,
        epsilon,
        state,
        outcome,
        moves,
        post,
        trace,
        stratum,
        start_excess,
    })
}

pub fn read_corpus(input: impl BufRead) -> io::Result<Corpus> {
    let mut lines = input.lines();
    let header = lines
        .next()
        .ok_or_else(|| invalid("empty repair corpus"))??;
    let mut header = Fields(header.split_ascii_whitespace());
    require(
        header.next::<String>()? == "AILS-REPAIR" && header.next::<u8>()? == 1,
        "unsupported repair corpus",
    )?;
    let instance_sha256 = header.next::<String>()?;
    require(
        instance_sha256.len() == 64 && instance_sha256.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid instance hash",
    )?;
    let rounded = header.flag()?;
    let knn_limit = header.next()?;
    header.end()?;
    let mut states = Vec::new();
    for (index, line) in lines.enumerate() {
        require(index < 4096, "repair corpus exceeds 4096 states")?;
        states.push(
            read_capture(&line?)
                .map_err(|error| invalid(format!("corpus line {}: {error}", index + 2)))?,
        );
    }
    require(!states.is_empty(), "repair corpus has no replayable states")?;
    Ok(Corpus {
        instance_sha256,
        rounded,
        knn_limit,
        states,
    })
}
