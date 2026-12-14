use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use super::moves::Engine;
use super::{Instance, Route, Solution};

/// Controls the native search. The iteration budget applies to each worker.
#[derive(Debug, Clone)]
pub struct Options {
    pub seed: u64,
    pub workers: usize,
    pub time_limit: Option<Duration>,
    pub iterations: u64,
    /// Maximum number of extra columns, in addition to the incumbent routes.
    pub pool_limit: usize,
    pub cooperate: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            seed: 0,
            workers: 1,
            time_limit: Some(Duration::from_secs(1)),
            iterations: u64::MAX,
            pool_limit: 0,
            cooperate: true,
        }
    }
}

/// A verified incumbent, feasible route columns, and aggregate worker counters.
#[derive(Debug)]
pub struct Outcome {
    pub best: Solution,
    pub pool: Vec<Route>,
    pub iterations: u64,
    pub accepted: u64,
    pub improvements: u64,
}

/// Search from a feasible fallback and an optional independently verified start.
pub fn solve(
    inst: &Instance,
    options: &Options,
    warm: Option<&Solution>,
) -> Result<Outcome, String> {
    let started = Instant::now();
    if options.workers == 0 {
        return Err("at least one worker is required".into());
    }
    if options.time_limit.is_none() && options.iterations == u64::MAX {
        return Err("an iteration limit or a time limit is required".into());
    }
    let end = options
        .time_limit
        .map(|limit| {
            started
                .checked_add(limit)
                .ok_or_else(|| "time limit is out of range".to_string())
        })
        .transpose()?;
    let fallback = inst.fallback();
    let mut best = inst.evaluate(&fallback.routes)?;
    if let Some(warm) = warm {
        let warm = verify(inst, warm)?;
        if warm.cost < best.cost {
            best = warm;
        }
    }
    if options.iterations == 0 || expired(end) || best.cost == 0 {
        return Ok(Outcome {
            pool: best.routes.clone(),
            best,
            iterations: 0,
            accepted: 0,
            improvements: 0,
        });
    }

    let shared = Mutex::new(best.clone());
    let shared = options.cooperate.then_some(&shared);
    let constructor_end = options
        .time_limit
        .map(|limit| started + (limit / 8).min(Duration::from_millis(750)));
    let credits: Vec<_> = if options.pool_limit > 0 {
        let capacity = i128::from(inst.capacity());
        (0..=2 * inst.n())
            .map(|node| {
                let radius = i128::from(inst.dist(0, node));
                let amount = i128::from(inst.demand(node));
                10 * radius + 135 * (radius * amount / capacity)
            })
            .collect()
    } else {
        Vec::new()
    };

    let one_worker = |id| {
        worker(
            inst,
            options,
            &best,
            shared,
            id,
            end,
            constructor_end,
            &credits,
        )
    };
    let mut results = if options.workers == 1 {
        vec![one_worker(0)?]
    } else {
        thread::scope(|scope| {
            let mut handles = Vec::new();
            for id in 1..options.workers {
                if expired(end) {
                    break;
                }
                let handle = thread::Builder::new()
                    .spawn_scoped(scope, move || one_worker(id))
                    .map_err(|error| format!("could not start worker: {error}"))?;
                handles.push(handle);
            }
            let mut results = vec![one_worker(0)?];
            for handle in handles {
                results.push(
                    handle
                        .join()
                        .map_err(|_| "a search worker panicked".to_string())??,
                );
            }
            Ok::<_, String>(results)
        })?
    };

    let first = results.remove(0);
    let mut best = first.best;
    let mut columns = first.columns;
    let mut iterations = first.iterations;
    let mut accepted = first.accepted;
    let mut improvements = first.improvements;
    for result in results {
        if result.best.cost < best.cost {
            best = result.best;
        }
        iterations = iterations.saturating_add(result.iterations);
        accepted = accepted.saturating_add(result.accepted);
        improvements = improvements.saturating_add(result.improvements);
        for (key, column) in result.columns.entries {
            columns.insert(key, column);
        }
    }

    // A column from an earlier worker can improve an incumbent route without
    // affecting the coverage of any service.
    let mut incumbent = BTreeSet::new();
    for route in &mut best.routes {
        let key = route_key(route);
        if let Some(column) = columns.entries.get(&key) {
            let old_cost = inst
                .route_cost(route)
                .ok_or("an incumbent route is infeasible")?;
            if column.cost < old_cost {
                route.clone_from(&column.route);
            }
        }
        incumbent.insert(key);
    }
    let best_checked = inst.evaluate(&best.routes)?;
    improvements = improvements.saturating_add(u64::from(best_checked.cost < best.cost));

    let mut pool = best_checked.routes.clone();
    for (_, _, key) in columns.order {
        if !incumbent.contains(&key) {
            let column = columns.entries.remove(&key).expect("column index is valid");
            pool.push(column.route);
        }
    }
    Ok(Outcome {
        best: best_checked,
        pool,
        iterations,
        accepted,
        improvements,
    })
}

fn verify(inst: &Instance, solution: &Solution) -> Result<Solution, String> {
    let checked = inst.evaluate(&solution.routes)?;
    if checked.cost != solution.cost {
        return Err("solution objective does not match its routes".into());
    }
    Ok(checked)
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|end| Instant::now() >= end)
}

fn worker_seed(seed: u64, id: usize) -> u64 {
    if id == 0 {
        return seed;
    }
    let mixed = seed.wrapping_add((id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

struct Worker {
    best: Solution,
    columns: ColumnPool,
    iterations: u64,
    accepted: u64,
    improvements: u64,
}

#[allow(clippy::too_many_arguments)]
fn worker(
    inst: &Instance,
    options: &Options,
    initial: &Solution,
    shared: Option<&Mutex<Solution>>,
    id: usize,
    end: Option<Instant>,
    constructor_end: Option<Instant>,
    credits: &[i128],
) -> Result<Worker, String> {
    let seed = worker_seed(options.seed, id);
    let mut best = initial.clone();
    let pool_limit = if id == 0 {
        options.pool_limit
    } else {
        options.pool_limit / options.workers
    };
    let mut columns = ColumnPool::new(pool_limit);
    let mut accepted = 0u64;
    let mut improvements = 0u64;
    let mut iterations = 0u64;
    if !expired(constructor_end) {
        let constructed = inst.construct(seed, constructor_end);
        if constructed.cost < best.cost {
            best = verify(inst, &constructed)?;
            improvements += 1;
        }
        columns.add_solution(inst, &constructed, credits, end);
    }
    share_best(shared, &mut best);
    columns.add_solution(inst, &best, credits, end);
    if id == 0 && pool_limit > 0 && !expired(end) {
        let enumeration_end = end.map(|end| {
            let now = Instant::now();
            let allowance = (end.saturating_duration_since(now) / 6).min(Duration::from_secs(2));
            now + allowance
        });
        enumerate_columns(inst, &mut columns, credits, enumeration_end);
    }

    let mut current = best.clone();
    let mut engine = Engine::new(inst, seed);
    let mut stale = 0usize;
    let mut missed = 0usize;
    let restart_after = 96 + (seed % 49) as usize;

    while iterations < options.iterations && !expired(end) && best.cost > 0 {
        if iterations % 16 == 0 && share_best(shared, &mut best) {
            current = best.clone();
            stale = 0;
            missed = 0;
        }
        if stale >= restart_after {
            current = best.clone();
            stale = restart_after / 3;
            missed = 4;
        }
        let level = if missed >= 4 {
            1 + (stale / 24).min(3)
        } else {
            0
        };
        let previous_cost = current.cost;
        let changed = engine.step(inst, &mut current, best.cost, level, end);
        iterations += 1;
        stale += 1;
        if changed {
            accepted += 1;
        }
        if changed && current.cost < best.cost {
            best = verify(inst, &current)?;
            improvements += 1;
            stale = 0;
            columns.add_solution(inst, &best, credits, end);
            if share_best(shared, &mut best) {
                current = best.clone();
            }
        } else if changed && accepted % 16 == 0 {
            columns.add_solution(inst, &current, credits, end);
        }
        if level > 0 || current.cost < previous_cost {
            missed = 0;
        } else {
            missed += 1;
        }
    }

    Ok(Worker {
        best,
        columns,
        iterations,
        accepted,
        improvements,
    })
}

// Publish and adopt under the same lock so a stale worker cannot overwrite a
// stronger incumbent. Worker candidates are verified before entering the lock.
fn share_best(shared: Option<&Mutex<Solution>>, best: &mut Solution) -> bool {
    let Some(shared) = shared else {
        return false;
    };
    let mut shared = shared.lock().expect("incumbent lock is valid");
    if shared.cost < best.cost {
        best.clone_from(&shared);
        return true;
    }
    if best.cost < shared.cost {
        shared.clone_from(best);
    }
    false
}

fn route_key(route: &[usize]) -> Route {
    let mut key = route.to_vec();
    key.sort_unstable();
    key
}

struct Column {
    route: Route,
    cost: i64,
    class: u8,
    score: i128,
}

struct ColumnPool {
    entries: HashMap<Route, Column>,
    order: BTreeSet<(u8, i128, Route)>,
    limit: usize,
}

impl ColumnPool {
    fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: BTreeSet::new(),
            limit,
        }
    }

    fn add_solution(
        &mut self,
        inst: &Instance,
        solution: &Solution,
        credits: &[i128],
        end: Option<Instant>,
    ) {
        if self.limit == 0 {
            return;
        }
        for route in &solution.routes {
            if expired(end) {
                break;
            }
            if let Some(cost) = inst.route_cost(route) {
                self.add(inst, route, cost, credits, false);
            }
        }
    }

    fn add(
        &mut self,
        inst: &Instance,
        route: &[usize],
        cost: i64,
        credits: &[i128],
        regional: bool,
    ) {
        let class = if route.len() == 1 {
            0
        } else if route.len() == 2 && route[1].checked_sub(inst.n()) == Some(route[0]) {
            1
        } else if regional {
            2
        } else {
            3
        };
        // Approximate the depot travel each service would avoid. Weight the
        // demand by its share of capacity, and keep the score in integer units.
        let score = 100 * i128::from(cost) - route.iter().map(|&node| credits[node]).sum::<i128>();
        self.insert(
            route_key(route),
            Column {
                route: route.to_vec(),
                cost,
                class,
                score,
            },
        );
    }

    fn insert(&mut self, key: Route, mut column: Column) {
        if let Some(old) = self.entries.get(&key) {
            if old.cost <= column.cost && old.class <= column.class {
                return;
            }
            column.class = column.class.min(old.class);
            if old.cost <= column.cost {
                column.route.clone_from(&old.route);
                column.score = old.score;
                column.cost = old.cost;
            }
            self.order.remove(&(old.class, old.score, key.clone()));
        } else if self.entries.len() == self.limit {
            let Some(worst) = self.order.last() else {
                return;
            };
            if (column.class, column.score, &key) >= (worst.0, worst.1, &worst.2) {
                return;
            }
            let (_, _, discarded) = self.order.pop_last().expect("column pool is full");
            self.entries.remove(&discarded);
        }
        self.order.insert((column.class, column.score, key.clone()));
        self.entries.insert(key, column);
    }
}

/// Enumerate short nearby service sequences. Smaller demand regimes have long
/// routes, so leave diversification there to the native neighborhoods.
fn enumerate_columns(
    inst: &Instance,
    columns: &mut ColumnPool,
    credits: &[i128],
    end: Option<Instant>,
) {
    let n = inst.n();
    let services = 2 * n;
    if services == 0 {
        return;
    }
    let capacity = inst.capacity();
    let amount: i128 = (1..=services)
        .map(|node| i128::from(inst.demand(node)))
        .sum();

    for node in 1..=services {
        if expired(end) {
            return;
        }
        if let Some(cost) = inst.route_cost(&[node]) {
            columns.add(inst, &[node], cost, credits, false);
        }
        if node <= n {
            let pair = [node, node + n];
            if let Some(cost) = inst.route_cost(&pair) {
                columns.add(inst, &pair, cost, credits, false);
            }
        }
    }
    if amount * 4 < i128::from(capacity) * services as i128 {
        return;
    }

    let width = [0, 40, 18, 9, 5, 3, 2];
    let visits_per_root = (columns.limit / services)
        .saturating_mul(24)
        .clamp(96, 1_200);
    // Reserve space for competitive route lengths at every root. Global
    // ranking otherwise keeps many variations around a few remote customers.
    let regional_quota = columns.limit.saturating_sub(3 * n) / services / 2;
    // Exchange service roles on the reversed pass to explore both route ends.
    // The transformed route has the same arc loads in reverse order.
    for reverse in [false, true] {
        let index = |node: usize| {
            if !reverse || node == 0 {
                node
            } else if node <= n {
                node + n
            } else {
                node - n
            }
        };
        let demand: Vec<_> = (0..=services)
            .map(|node| inst.demand(index(node)))
            .collect();
        let mut nearest = vec![Vec::new(); services + 1];
        for node in 1..=services {
            if expired(end) {
                return;
            }
            let mut next: Vec<_> = (1..=services)
                .filter(|&other| {
                    other != node
                        && node.checked_sub(n) != Some(other)
                        && ((node <= n && other > n) || demand[other] <= capacity - demand[node])
                })
                .collect();
            let by_extension = |&other: &usize| {
                let next = index(other);
                let radius = inst.dist(next, 0);
                let edge = inst.dist(index(node), next);
                (
                    100 * i128::from(edge) + 20 * i128::from(radius) - credits[next] / 2,
                    radius,
                    other,
                )
            };
            if next.len() > width[1] {
                next.select_nth_unstable_by_key(width[1], by_extension);
                next.truncate(width[1]);
            }
            next.sort_unstable_by_key(by_extension);
            nearest[node] = next;
        }
        let mut enumeration = Enumeration {
            inst,
            columns,
            credits,
            end,
            reverse,
            demand: &demand,
            nearest: &nearest,
            width,
            visits_left: 0,
            regional_quota,
            regional: HashMap::new(),
        };
        for root in 1..=services {
            if expired(end) {
                return;
            }
            enumeration.visits_left = visits_per_root;
            let mut route = Vec::with_capacity(width.len());
            route.push(root);
            let delivery_room = capacity - demand[root];
            let pickup_room = if root <= n { capacity } else { delivery_room };
            enumeration.extend(
                &mut route,
                inst.dist(0, index(root)),
                delivery_room,
                pickup_room,
                &index,
            );
            enumeration.save_regional();
        }
    }
}

struct Enumeration<'a> {
    inst: &'a Instance,
    columns: &'a mut ColumnPool,
    credits: &'a [i128],
    end: Option<Instant>,
    reverse: bool,
    demand: &'a [i64],
    nearest: &'a [Route],
    width: [usize; 7],
    visits_left: usize,
    regional_quota: usize,
    regional: HashMap<[usize; 7], (i128, i64, [usize; 7])>,
}

impl Enumeration<'_> {
    fn extend(
        &mut self,
        route: &mut Route,
        prefix_cost: i64,
        delivery_room: i64,
        pickup_room: i64,
        index: &impl Fn(usize) -> usize,
    ) {
        if self.visits_left == 0 || expired(self.end) {
            return;
        }
        self.visits_left -= 1;
        let n = self.inst.n();
        let last = *route.last().expect("a route has a root");
        if route.len() > 1 {
            if let Some(cost) = prefix_cost.checked_add(self.inst.dist(index(last), 0)) {
                let mut expanded = [0; 7];
                let span = &mut expanded[..route.len()];
                if self.reverse {
                    for (target, &node) in span.iter_mut().zip(route.iter().rev()) {
                        *target = index(node);
                    }
                } else {
                    span.copy_from_slice(route);
                }
                self.save_candidate(expanded, route.len(), cost);
            }
        }
        if route.len() == self.width.len() {
            return;
        }
        let mut tried = 0;
        for &next in &self.nearest[last] {
            if tried == self.width[route.len()] || self.visits_left == 0 {
                break;
            }
            if route.contains(&next) {
                continue;
            }
            let amount = self.demand[next];
            let (delivery_room, pickup_room) = if next <= n {
                if amount > delivery_room {
                    continue;
                }
                (delivery_room - amount, pickup_room)
            } else {
                if amount > pickup_room {
                    continue;
                }
                let pickup_room = pickup_room - amount;
                (delivery_room.min(pickup_room), pickup_room)
            };
            if let Some(cost) = prefix_cost.checked_add(self.inst.dist(index(last), index(next))) {
                tried += 1;
                route.push(next);
                self.extend(route, cost, delivery_room, pickup_room, index);
                route.pop();
            }
        }
    }

    fn save_candidate(&mut self, route: [usize; 7], length: usize, cost: i64) {
        let span = &route[..length];
        self.columns.add(self.inst, span, cost, self.credits, false);
        if self.regional_quota == 0 {
            return;
        }
        let mut key = route;
        key[..length].sort_unstable();
        let credit: i128 = span.iter().map(|&node| self.credits[node]).sum();
        let candidate = (100 * i128::from(cost) - credit, cost, route);
        let stored = self.regional.entry(key).or_insert(candidate);
        if candidate < *stored {
            *stored = candidate;
        }
    }

    fn save_regional(&mut self) {
        let mut candidates = [(); 8].map(|()| Vec::new());
        for (_, candidate) in self.regional.drain() {
            let length = candidate.2.iter().take_while(|&&node| node != 0).count();
            candidates[length].push(candidate);
        }
        for (length, weight) in [(2, 30), (3, 29), (4, 25), (5, 11), (6, 4), (7, 1)] {
            let candidates = &mut candidates[length];
            let keep = self.regional_quota.saturating_mul(weight).div_ceil(100);
            if candidates.len() > keep {
                candidates.select_nth_unstable(keep);
                candidates.truncate(keep);
            }
            for &(_, cost, route) in candidates.iter() {
                self.columns
                    .add(self.inst, &route[..length], cost, self.credits, true);
            }
        }
    }
}
