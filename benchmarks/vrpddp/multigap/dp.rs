use crate::vrpddp::{Instance, Route};
use std::time::Instant;

const NO_LABEL: i128 = i128::MAX;
const MAX_TABLE_CELLS: usize = 1_000_000;
pub const MOVABLE_LIMIT: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GapRoute {
    pub fixed: Route,
    pub open: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Region {
    pub pair: [usize; 2],
    pub movable: Route,
    pub routes: [GapRoute; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Allocate,
    Expand,
    Partition,
    Commit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Time,
    Work,
    Memory,
    Injected,
    Invalid,
}

impl Stop {
    pub fn name(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Work => "work",
            Self::Memory => "memory",
            Self::Injected => "injected",
            Self::Invalid => "invalid",
        }
    }
}

#[derive(Default, Debug)]
pub struct Counters {
    pub attempts: u64,
    pub generated: u64,
    pub rejected: u64,
    pub dominated: u64,
    pub partitions: u64,
    pub subsets: u64,
    pub peak_table_bytes: usize,
}

#[derive(Default)]
pub struct Limits {
    pub deadline: Option<Instant>,
    pub work: Option<u64>,
    pub inject: Option<Stage>,
    pub counters: Counters,
}

impl Limits {
    pub fn checkpoint(&self, stage: Stage) -> Result<(), Stop> {
        if self.inject == Some(stage) {
            return Err(Stop::Injected);
        }
        self.check_time()
    }

    pub fn check_time(&self) -> Result<(), Stop> {
        if self.deadline.is_some_and(|end| Instant::now() >= end) {
            return Err(Stop::Time);
        }
        Ok(())
    }

    fn attempt(&mut self) -> Result<(), Stop> {
        if self.work == Some(self.counters.attempts) {
            return Err(Stop::Work);
        }
        self.counters.attempts += 1;
        if self.counters.attempts % 64 == 1 || self.inject.is_some() {
            self.checkpoint(Stage::Expand)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub cost: i128,
    pub route: Route,
}

pub fn change(inst: &Instance, node: usize) -> i128 {
    let demand = i128::from(inst.demand(node));
    if node <= inst.n() {
        -demand
    } else {
        demand
    }
}

pub fn valid_arc(inst: &Instance, from: usize, to: usize) -> bool {
    !(from > inst.n() && from - inst.n() == to)
}

/// Solve each subset separately so its deliveries, and therefore its initial
/// load, are known. The last code is either a movable index or the latest
/// fixed node (depot before the first fixed node).
pub fn route_table(
    inst: &Instance,
    spec: &GapRoute,
    movable: &[usize],
    limits: &mut Limits,
) -> Result<Vec<Option<Entry>>, Stop> {
    limits.checkpoint(Stage::Allocate)?;
    let m = movable.len();
    if m > MOVABLE_LIMIT || spec.open.len() != spec.fixed.len() + 1 {
        return Err(Stop::Invalid);
    }
    let mask_count = 1 << m;
    let last_count = m + 1;
    let cells = spec
        .open
        .len()
        .checked_mul(mask_count)
        .and_then(|n| n.checked_mul(last_count))
        .filter(|&n| n <= MAX_TABLE_CELLS)
        .ok_or(Stop::Memory)?;
    let mut costs = vec![NO_LABEL; cells];
    let mut predecessors = vec![0u8; cells];
    limits.counters.peak_table_bytes = limits
        .counters
        .peak_table_bytes
        .max(cells * (size_of::<i128>() + size_of::<u8>()));

    let mut fixed_prefix = vec![0i128];
    let mut fixed_deliveries = 0;
    for &node in &spec.fixed {
        let load_delta = change(inst, node);
        fixed_deliveries += (-load_delta).max(0);
        fixed_prefix.push(fixed_prefix.last().unwrap() + load_delta);
    }
    let mut movable_delta = vec![0; mask_count];
    let mut movable_deliveries = vec![0; mask_count];
    for mask in 1..mask_count {
        let bit = mask.trailing_zeros() as usize;
        let previous = mask ^ (1 << bit);
        let load_delta = change(inst, movable[bit]);
        movable_delta[mask] = movable_delta[previous] + load_delta;
        movable_deliveries[mask] = movable_deliveries[previous] + (-load_delta).max(0);
    }

    let capacity = i128::from(inst.capacity());
    let state = |j, used, last| (j * mask_count + used) * last_count + last;
    let location = |j: usize, last: usize| {
        if last < m {
            movable[last]
        } else if j > 0 {
            spec.fixed[j - 1]
        } else {
            0
        }
    };
    let mut result = vec![None; mask_count];
    for assigned in 0..mask_count {
        limits.check_time()?;
        limits.counters.subsets += 1;
        let initial = fixed_deliveries + movable_deliveries[assigned];
        if initial > capacity
            || initial + fixed_prefix.last().unwrap() + movable_delta[assigned] > capacity
        {
            continue;
        }
        if spec.fixed.is_empty() && assigned == 0 {
            result[0] = Some(Entry {
                cost: 0,
                route: vec![],
            });
            continue;
        }
        costs.fill(NO_LABEL);
        costs[state(0, 0, m)] = 0;
        for (j, &fixed_load) in fixed_prefix.iter().enumerate() {
            // Appending a movable service makes the numeric mask larger.
            for used in 0..=assigned {
                if used & !assigned != 0 {
                    continue;
                }
                let load = initial + fixed_load + movable_delta[used];
                for last in 0..last_count {
                    let current = costs[state(j, used, last)];
                    if current == NO_LABEL {
                        continue;
                    }
                    let mut append = |node, next_j, next_used, next_last| -> Result<(), Stop> {
                        limits.attempt()?;
                        let from = location(j, last);
                        if !(0..=capacity).contains(&(load + change(inst, node)))
                            || !valid_arc(inst, from, node)
                        {
                            limits.counters.rejected += 1;
                            return Ok(());
                        }
                        let next_cost = current
                            .checked_add(i128::from(inst.dist(from, node)))
                            .ok_or(Stop::Invalid)?;
                        let next_state = state(next_j, next_used, next_last);
                        limits.counters.generated += 1;
                        if next_cost < costs[next_state] {
                            costs[next_state] = next_cost;
                            predecessors[next_state] = last as u8;
                        } else {
                            limits.counters.dominated += 1;
                        }
                        Ok(())
                    };
                    if let Some(&node) = spec.fixed.get(j) {
                        append(node, j + 1, used, m)?;
                    }
                    if spec.open[j] {
                        let mut remaining = assigned ^ used;
                        while remaining != 0 {
                            let bit = remaining.trailing_zeros() as usize;
                            let service_mask = 1 << bit;
                            remaining ^= service_mask;
                            append(movable[bit], j, used | service_mask, bit)?;
                        }
                    }
                }
            }
        }
        let end_j = spec.fixed.len();
        let best = (0..last_count)
            .filter_map(|last| {
                let current = costs[state(end_j, assigned, last)];
                (current != NO_LABEL).then(|| {
                    (
                        current + i128::from(inst.dist(location(end_j, last), 0)),
                        last,
                    )
                })
            })
            .min();
        if let Some((cost, mut last)) = best {
            let mut j = end_j;
            let mut used = assigned;
            let mut route = Route::with_capacity(j + used.count_ones() as usize);
            while j > 0 || used > 0 {
                route.push(location(j, last));
                let previous = usize::from(predecessors[state(j, used, last)]);
                if last == m {
                    j -= 1;
                } else {
                    used ^= 1 << last;
                }
                last = previous;
            }
            route.reverse();
            result[assigned] = Some(Entry { cost, route });
        }
    }
    Ok(result)
}

/// The two-route specialization: after route zero receives mask, route one
/// must receive its complement so that each service appears exactly once.
pub fn partition(
    tables: &[Vec<Option<Entry>>; 2],
    limits: &mut Limits,
) -> Result<Option<(i128, [usize; 2])>, Stop> {
    limits.checkpoint(Stage::Partition)?;
    let full = tables[0].len() - 1;
    let mut best = None;
    for (mask, first) in tables[0].iter().enumerate() {
        limits.counters.partitions += 1;
        let complement = full ^ mask;
        if let (Some(first), Some(second)) = (first, &tables[1][complement]) {
            let cost = first.cost.checked_add(second.cost).ok_or(Stop::Invalid)?;
            let proposal = (cost, [mask, complement]);
            if best.is_none_or(|old| proposal < old) {
                best = Some(proposal);
            }
        }
    }
    Ok(best)
}

pub fn solve(
    inst: &Instance,
    region: &Region,
    limits: &mut Limits,
) -> Result<(i128, [usize; 2], [Route; 2]), Stop> {
    let tables = [
        route_table(inst, &region.routes[0], &region.movable, limits)?,
        route_table(inst, &region.routes[1], &region.movable, limits)?,
    ];
    let Some((cost, masks)) = partition(&tables, limits)? else {
        return Err(Stop::Invalid);
    };
    let routes = std::array::from_fn(|i| tables[i][masks[i]].as_ref().unwrap().route.clone());
    Ok((cost, masks, routes))
}
