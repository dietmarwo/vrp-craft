//! Exact pricing of routes for instances whose routes are short.
//!
//! Given one price per service, find every feasible route whose cost minus the
//! prices of its services is below a threshold. A dynamic program over the
//! picked-up amount and the peak load first bounds the best completion of any
//! partial route. It allows a service to repeat, so its values are lower
//! bounds. A depth-first enumeration of elementary routes then prunes with
//! those bounds and evaluates each survivor exactly.
//!
//! With the dual prices of a set-partitioning linear program this is the
//! pricing step of column generation. When it returns no route below zero and
//! reports a complete search, the linear program is solved over all routes and
//! its value is a lower bound on the cost of any solution.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::sync::{mpsc, RwLock};
use std::time::Instant;

use super::{Instance, Route};

/// Largest capacity, after dividing by the common divisor of all quantities.
const MAX_LEVELS: usize = 255;
/// Longest route, in services, for which the enumeration is attempted.
const MAX_SERVICES: usize = 16;
/// Upper limit on dynamic-programming work, in elementary operations.
const MAX_WORK: u128 = 8_000_000_000;

/// One priced route.
#[derive(Clone, Debug, PartialEq)]
pub struct PricedRoute {
    pub route: Route,
    pub cost: i64,
    pub reduced_cost: f64,
}

/// The result of one pricing call.
#[derive(Clone, Debug)]
pub struct Priced {
    /// The cheapest ordering of each service set, most negative reduced cost first.
    pub routes: Vec<PricedRoute>,
    /// A lower bound on the reduced cost of every feasible route.
    pub relaxed_minimum: f64,
    /// True when more service sets lie below the threshold than `limit` allowed.
    /// The returned routes are then the `limit` best ones.
    pub truncated: bool,
    /// False when a node limit or the deadline stopped the enumeration.
    pub complete: bool,
}

/// A heap entry, ordered by reduced cost so the worst route is on top.
struct Worst(f64, Route);

impl PartialEq for Worst {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Worst {}

impl PartialOrd for Worst {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Worst {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .total_cmp(&other.0)
            .then_with(|| self.1.cmp(&other.1))
    }
}

fn gcd(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// How many of the smallest quantities fit in one vehicle.
fn most_services(quantities: &[i64], capacity: i64) -> usize {
    let mut sorted = quantities.to_vec();
    sorted.sort_unstable();
    let mut total = 0i64;
    sorted
        .iter()
        .take_while(|&&quantity| {
            total += quantity;
            total <= capacity
        })
        .count()
}

type LoadState = (usize, usize);

/// Reusable tables for pricing one instance.
pub struct Pricer<'a> {
    inst: &'a Instance,
    services: usize,
    levels: usize,
    amount: Vec<usize>,
    arc: Vec<f32>,
    home: Vec<f32>,
    offsets: Vec<usize>,
    slack: f64,
}

impl<'a> Pricer<'a> {
    /// Returns None when exact pricing does not suit the instance: a zero
    /// quantity, a capacity with too many distinct levels, routes that can
    /// hold more than ten services, or distances too large for the bound
    /// tables.
    pub fn new(inst: &'a Instance) -> Option<Self> {
        let n = inst.n();
        let services = 2 * n;
        if n == 0 || (1..=services).any(|node| inst.demand(node) <= 0) {
            return None;
        }
        let divisor = (1..=services).fold(inst.capacity(), |g, node| gcd(g, inst.demand(node)));
        let levels = usize::try_from(inst.capacity() / divisor).ok()?;
        if levels > MAX_LEVELS {
            return None;
        }
        let delivery: Vec<_> = (1..=n).map(|node| inst.demand(node)).collect();
        let pickup: Vec<_> = (n + 1..=services).map(|node| inst.demand(node)).collect();
        if most_services(&delivery, inst.capacity()) + most_services(&pickup, inst.capacity())
            > MAX_SERVICES
        {
            return None;
        }
        let width = services + 1;
        let states = (levels + 1) * (levels + 2) / 2;
        if states as u128 * (width * width) as u128 > MAX_WORK {
            return None;
        }
        let mut longest = 0i64;
        let mut arc = vec![f32::INFINITY; width * width];
        let mut home = vec![f32::INFINITY; width];
        for from in 0..=services {
            for to in 1..=services {
                let forbidden = from == to || (from > n && from - n == to);
                let distance = inst.dist(from, to);
                longest = longest.max(distance);
                if !forbidden {
                    arc[from * width + to] = distance as f32;
                }
            }
            if from > 0 {
                home[from] = inst.dist(from, 0) as f32;
            }
        }
        if longest > 1_000_000 {
            return None;
        }
        let mut offsets = Vec::with_capacity(levels + 2);
        let mut offset = 0;
        for picked in 0..=levels + 1 {
            offsets.push(offset);
            offset += levels + 1 - picked.min(levels + 1);
        }
        let amount = std::iter::once(0)
            .chain((1..=services).map(|node| (inst.demand(node) / divisor) as usize))
            .collect();
        Some(Self {
            inst,
            services,
            levels,
            amount,
            arc,
            home,
            offsets,
            // Bound tables use single precision. The slack keeps their
            // rounding from pruning a route that lies below the threshold.
            slack: 2e-5 * (longest as f64 + 1.0) * 16.0,
        })
    }

    #[inline]
    fn state(&self, picked: usize, peak: usize) -> usize {
        debug_assert!(picked <= peak && peak <= self.levels);
        self.offsets[picked] + (peak - picked)
    }

    /// The state reached by serving `node`, or None if capacity forbids it.
    #[inline]
    fn next(&self, node: usize, picked: usize, peak: usize) -> Option<(usize, usize)> {
        let amount = self.amount[node];
        if node <= self.inst.n() {
            // A delivery was on board from the start, so it raises every earlier load.
            (peak + amount <= self.levels).then_some((picked, peak + amount))
        } else {
            let picked = picked + amount;
            (picked <= self.levels).then_some((picked, peak.max(picked)))
        }
    }

    /// Best completion from one state, given the finished table of all later states.
    fn completion(
        &self,
        table: &[f32],
        prices: &[f32],
        picked: usize,
        peak: usize,
        out: &mut [f32],
    ) {
        let width = self.services + 1;
        let mut value = vec![f32::INFINITY; width];
        for node in 1..=self.services {
            if let Some((next_picked, next_peak)) = self.next(node, picked, peak) {
                value[node] =
                    table[self.state(next_picked, next_peak) * width + node] - prices[node];
            }
        }
        for (from, best) in out.iter_mut().enumerate() {
            let row = &self.arc[from * width..(from + 1) * width];
            *best = row
                .iter()
                .zip(&value)
                .fold(self.home[from], |best, (&distance, &rest)| {
                    best.min(distance + rest)
                });
        }
    }

    fn wave(&self, sum: usize) -> impl Iterator<Item = LoadState> + '_ {
        (sum.saturating_sub(self.levels)..=sum / 2).map(move |picked| (picked, sum - picked))
    }

    /// Visit repeat-allowed states in increasing order, because each step adds
    /// positive demand and therefore increases the state sum.
    fn reachable(&self, end: Option<Instant>) -> Option<Vec<bool>> {
        let mut marked = vec![false; self.offsets[self.levels + 1]];
        marked[0] = true;
        for sum in 0..=2 * self.levels {
            if end.is_some_and(|end| Instant::now() >= end) {
                return None;
            }
            for (picked, peak) in self.wave(sum) {
                if marked[self.state(picked, peak)] {
                    for node in 1..=self.services {
                        if let Some((p, q)) = self.next(node, picked, peak) {
                            marked[self.state(p, q)] = true;
                        }
                    }
                }
            }
        }
        Some(marked)
    }

    fn fill_wave(&self, table: &mut [f32], wave: &[LoadState], fresh: &[f32]) {
        let width = self.services + 1;
        for (&(picked, peak), values) in wave.iter().zip(fresh.chunks_exact(width)) {
            let base = self.state(picked, peak) * width;
            table[base..base + width].copy_from_slice(values);
        }
    }

    fn block(&self, table: &[f32], prices: &[f32], states: &[LoadState], out: &mut [f32]) {
        let width = self.services + 1;
        for (&(picked, peak), row) in states.iter().zip(out.chunks_exact_mut(width)) {
            self.completion(table, prices, picked, peak, row);
        }
    }

    fn wave_share(&self, states: usize, threads: usize) -> usize {
        let width = self.services + 1;
        // This estimate counts the full dense minimum's lane comparisons.
        if states * width * width < 256_000 {
            states
        } else {
            states.div_ceil(threads.clamp(1, states))
        }
    }

    /// Best completion from every node in every state, allowing repeated services.
    ///
    /// Serving a node raises the sum of the picked-up amount and the peak
    /// load. States with equal sums are therefore independent.
    fn completions(
        &self,
        prices: &[f32],
        threads: usize,
        end: Option<Instant>,
    ) -> Option<Vec<f32>> {
        let width = self.services + 1;
        let marked = self.reachable(end)?;
        let waves = (0..=2 * self.levels).rev().map(|sum| {
            self.wave(sum)
                .filter(|&(picked, peak)| marked[self.state(picked, peak)])
                .collect::<Vec<_>>()
        });
        let table = vec![f32::INFINITY; self.offsets[self.levels + 1] * width];
        if threads > 1 {
            return self.team_completions(prices, threads, end, table, waves.collect());
        }

        let mut table = table;
        let mut fresh = Vec::new();
        for wave in waves {
            if end.is_some_and(|end| Instant::now() >= end) {
                return None;
            }
            if wave.is_empty() {
                continue;
            }
            fresh.resize(wave.len() * width, f32::INFINITY);
            self.block(&table, prices, &wave, &mut fresh);
            self.fill_wave(&mut table, &wave, &fresh);
        }
        Some(table)
    }

    /// The coordinator computes the first chunk. Scoped workers reuse output
    /// buffers, and each response allows the coordinator to publish that chunk
    /// after the worker has dropped its read lock. No next wave is sent until
    /// every chunk of the current one is present.
    fn team_completions(
        &self,
        prices: &[f32],
        threads: usize,
        end: Option<Instant>,
        table: Vec<f32>,
        waves: Vec<Vec<LoadState>>,
    ) -> Option<Vec<f32>> {
        let width = self.services + 1;
        let table = RwLock::new(table);
        type Block = (usize, std::ops::Range<usize>, Vec<f32>);
        let finished = std::thread::scope(|scope| {
            let mut workers = Vec::new();
            let max_chunks = waves
                .iter()
                .map(|wave| {
                    if wave.is_empty() {
                        0
                    } else {
                        wave.len().div_ceil(self.wave_share(wave.len(), threads))
                    }
                })
                .max()
                .unwrap_or(0);
            for _ in 1..max_chunks {
                let (send, receive) = mpsc::channel::<Block>();
                let (complete, result) = mpsc::channel();
                let table = &table;
                let waves = &waves;
                scope.spawn(move || {
                    while let Ok((index, range, mut out)) = receive.recv() {
                        out.resize(range.len() * width, f32::INFINITY);
                        self.block(
                            &table.read().unwrap(),
                            prices,
                            &waves[index][range],
                            &mut out,
                        );
                        if complete.send(out).is_err() {
                            break;
                        }
                    }
                });
                workers.push((send, result, Vec::new()));
            }
            let mut fresh = Vec::new();
            for (index, wave) in waves.iter().enumerate() {
                if end.is_some_and(|end| Instant::now() >= end) {
                    return false;
                }
                if wave.is_empty() {
                    continue;
                }
                let share = self.wave_share(wave.len(), threads);
                let chunks = wave.len().div_ceil(share);
                for (offset, (send, _, out)) in workers[..chunks - 1].iter_mut().enumerate() {
                    let start = (offset + 1) * share;
                    let range = start..(start + share).min(wave.len());
                    send.send((index, range, std::mem::take(out)))
                        .expect("pricing worker stopped");
                }
                fresh.resize(share * width, f32::INFINITY);
                self.block(&table.read().unwrap(), prices, &wave[..share], &mut fresh);
                for (_, receive, out) in &mut workers[..chunks - 1] {
                    *out = receive.recv().expect("pricing worker stopped");
                }
                let mut table = table.write().unwrap();
                self.fill_wave(&mut table, &wave[..share], &fresh);
                for (states, (_, _, out)) in wave[share..].chunks(share).zip(&workers) {
                    self.fill_wave(&mut table, states, out);
                }
            }
            true
        });
        finished.then(|| table.into_inner().unwrap())
    }

    /// Finds the routes whose reduced cost is below `threshold`.
    ///
    /// `prices` holds one value per service, deliveries first. At most
    /// `limit` routes are kept, the most negative ones, so memory stays
    /// bounded. Once `limit` routes are held, the search prunes against the
    /// worst of them. `node_limit` bounds the enumeration. The bound tables
    /// are built on `threads` threads. The result does not depend on that
    /// number.
    pub fn price(
        &self,
        prices: &[f64],
        threshold: f64,
        limit: usize,
        node_limit: u64,
        threads: usize,
        end: Option<Instant>,
    ) -> Result<Priced, String> {
        if prices.len() != self.services || prices.iter().any(|price| !price.is_finite()) {
            return Err("one finite price per service is required".into());
        }
        if !threshold.is_finite() {
            return Err("the threshold must be finite".into());
        }
        let single: Vec<f32> = std::iter::once(0.0)
            .chain(prices.iter().map(|&price| price as f32))
            .collect();
        let largest = prices.iter().fold(0f64, |a, &b| a.max(b.abs()));
        let slack = self.slack + 2e-5 * largest * 16.0;
        let Some(table) = self.completions(&single, threads, end) else {
            return Ok(Priced {
                routes: Vec::new(),
                relaxed_minimum: f64::NEG_INFINITY,
                truncated: false,
                complete: false,
            });
        };
        let relaxed_minimum = f64::from(table[0]) - slack;
        let mut search = Search {
            pricer: self,
            table: &table,
            prices,
            threshold,
            slack,
            bound: threshold + slack,
            limit,
            truncated: false,
            end,
            nodes_left: node_limit,
            complete: true,
            route: Vec::with_capacity(MAX_SERVICES),
            visited: vec![false; self.services + 1],
            found: HashMap::new(),
            worst: BinaryHeap::new(),
        };
        if limit > 0 {
            search.extend(0, 0, 0, 0.0, 0);
        } else {
            search.truncated = relaxed_minimum < threshold;
        }
        let (complete, truncated) = (search.complete, search.truncated);
        let mut routes: Vec<_> = search.found.into_values().collect();
        routes.sort_by(|a, b| {
            a.reduced_cost
                .total_cmp(&b.reduced_cost)
                .then_with(|| a.route.cmp(&b.route))
        });
        Ok(Priced {
            routes,
            relaxed_minimum,
            truncated,
            complete,
        })
    }
}

struct Search<'a> {
    pricer: &'a Pricer<'a>,
    table: &'a [f32],
    prices: &'a [f64],
    threshold: f64,
    slack: f64,
    bound: f64,
    limit: usize,
    truncated: bool,
    end: Option<Instant>,
    nodes_left: u64,
    complete: bool,
    route: Route,
    visited: Vec<bool>,
    found: HashMap<Route, PricedRoute>,
    /// Keys of `found` by reduced cost, worst on top. Entries whose route
    /// was since replaced by a cheaper ordering are skipped when popped.
    worst: BinaryHeap<Worst>,
}

impl Search<'_> {
    fn keep(&mut self, key: Route, candidate: PricedRoute) {
        if let Some(old) = self.found.get_mut(&key) {
            if candidate.cost < old.cost {
                self.worst.push(Worst(candidate.reduced_cost, key));
                *old = candidate;
            }
            return;
        }
        if self.found.len() == self.limit {
            // Drop the worst held route, or the candidate if it is worse.
            self.truncated = true;
            while let Some(Worst(reduced, top)) = self.worst.peek() {
                let current = self.found.get(top).map(|route| route.reduced_cost);
                if current == Some(*reduced) {
                    break;
                }
                self.worst.pop();
            }
            let Some(Worst(worst, _)) = self.worst.peek() else {
                return;
            };
            if candidate.reduced_cost >= *worst {
                self.threshold = self.threshold.min(*worst);
                self.bound = self.threshold + self.slack;
                return;
            }
            let Worst(_, dropped) = self.worst.pop().expect("a held route has a heap entry");
            self.found.remove(&dropped);
        }
        self.worst.push(Worst(candidate.reduced_cost, key.clone()));
        self.found.insert(key, candidate);
        // Until a distinct qualifying key has actually been omitted, keep
        // the original cutoff. Tightening at equality can hide truncation.
        if self.truncated && self.found.len() == self.limit {
            // Only routes better than the worst held one can still enter.
            while let Some(Worst(reduced, top)) = self.worst.peek() {
                if self.found.get(top).map(|route| route.reduced_cost) == Some(*reduced) {
                    self.threshold = self.threshold.min(*reduced);
                    self.bound = self.threshold + self.slack;
                    break;
                }
                self.worst.pop();
            }
        }
    }

    fn extend(&mut self, last: usize, picked: usize, peak: usize, reduced: f64, cost: i64) {
        if self.nodes_left == 0 {
            self.complete = false;
            return;
        }
        self.nodes_left -= 1;
        if self.nodes_left % 4096 == 0 && self.end.is_some_and(|end| Instant::now() >= end) {
            self.nodes_left = 0;
            self.complete = false;
            return;
        }
        let pricer = self.pricer;
        let inst = pricer.inst;
        let n = inst.n();
        let width = pricer.services + 1;
        for node in 1..=pricer.services {
            if self.visited[node] || (last > n && last - n == node) {
                continue;
            }
            let Some((next_picked, next_peak)) = pricer.next(node, picked, peak) else {
                continue;
            };
            let distance = inst.dist(last, node);
            let next_reduced = reduced + distance as f64 - self.prices[node - 1];
            let rest = self.table[pricer.state(next_picked, next_peak) * width + node];
            if next_reduced + f64::from(rest) >= self.bound {
                continue;
            }
            // Exhausting the last node is fine only when no viable
            // sibling remains. Check before publishing another route.
            if self.nodes_left == 0 {
                self.complete = false;
                return;
            }
            let next_cost = cost + distance;
            self.route.push(node);
            self.visited[node] = true;
            let home = inst.dist(node, 0);
            let total = next_reduced + home as f64;
            if total < self.threshold {
                let mut key = self.route.clone();
                key.sort_unstable();
                let candidate = PricedRoute {
                    route: self.route.clone(),
                    cost: next_cost + home,
                    reduced_cost: total,
                };
                self.keep(key, candidate);
            }
            self.extend(node, next_picked, next_peak, next_reduced, next_cost);
            self.visited[node] = false;
            self.route.pop();
            if !self.complete {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9e3779b97f4a7c15);
        let value = (*state ^ (*state >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        let value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        value ^ (value >> 31)
    }

    fn instance(seed: u64, n: usize, capacity: i64) -> Instance {
        let mut state = seed;
        let points: Vec<(i64, i64)> = std::iter::once((0, 0))
            .chain((0..n).map(|_| {
                (
                    (random(&mut state) % 41) as i64 - 20,
                    (random(&mut state) % 41) as i64 - 20,
                )
            }))
            .collect();
        let distance = points
            .iter()
            .map(|a| {
                points
                    .iter()
                    .map(|b| {
                        (((a.0 - b.0).pow(2) + (a.1 - b.1).pow(2)) as f64)
                            .sqrt()
                            .round() as i64
                    })
                    .collect()
            })
            .collect();
        let mut quantity = || 2 + (random(&mut state) % (capacity as u64 - 4)) as i64;
        let delivery = (0..n).map(|_| quantity()).collect();
        let pickup = (0..n).map(|_| quantity()).collect();
        Instance::new(capacity, delivery, pickup, distance).unwrap()
    }

    /// Every feasible elementary route, by exhaustive extension.
    fn enumerate(inst: &Instance, route: &mut Route, all: &mut HashMap<Route, (i64, Route)>) {
        for node in 1..=2 * inst.n() {
            if route.contains(&node) {
                continue;
            }
            route.push(node);
            // A later service never lowers an earlier load, so an infeasible
            // prefix has no feasible extension.
            if let Some(cost) = inst.route_cost(route) {
                let mut key = route.clone();
                key.sort_unstable();
                let entry = all.entry(key).or_insert((cost, route.clone()));
                if cost < entry.0 {
                    *entry = (cost, route.clone());
                }
                enumerate(inst, route, all);
            }
            route.pop();
        }
    }

    #[test]
    fn pricing_matches_exhaustive_enumeration() {
        for (seed, n, capacity) in [(1, 4, 10), (2, 5, 12), (3, 5, 9), (4, 4, 7)] {
            let inst = instance(seed, n, capacity);
            let pricer = Pricer::new(&inst).unwrap();
            let mut all = HashMap::new();
            enumerate(&inst, &mut Vec::new(), &mut all);
            let mut state = seed + 100;
            for threshold in [-1e-6, 3.0, 8.0, 1e9] {
                let prices: Vec<f64> = (1..=2 * n)
                    .map(|node| {
                        (random(&mut state) % 2000) as f64 / 1000.0 * inst.dist(0, node) as f64
                    })
                    .collect();
                let reduced = |route: &Route, cost: i64| {
                    cost as f64 - route.iter().map(|&node| prices[node - 1]).sum::<f64>()
                };
                let expected: HashMap<_, _> = all
                    .iter()
                    .filter(|(_, (cost, route))| reduced(route, *cost) < threshold)
                    .map(|(key, (cost, _))| (key.clone(), *cost))
                    .collect();
                let priced = pricer
                    .price(&prices, threshold, usize::MAX, u64::MAX, 1, None)
                    .unwrap();
                let again = pricer
                    .price(&prices, threshold, usize::MAX, u64::MAX, 3, None)
                    .unwrap();
                assert_eq!(again.routes, priced.routes);
                assert_eq!(again.relaxed_minimum, priced.relaxed_minimum);
                assert!(priced.complete && !priced.truncated);
                assert_eq!(priced.routes.len(), expected.len());
                for item in &priced.routes {
                    let mut key = item.route.clone();
                    key.sort_unstable();
                    assert_eq!(expected.get(&key), Some(&item.cost));
                    assert_eq!(inst.route_cost(&item.route), Some(item.cost));
                    assert!((item.reduced_cost - reduced(&item.route, item.cost)).abs() < 1e-9);
                }
                let best = all
                    .values()
                    .map(|(cost, route)| reduced(route, *cost))
                    .fold(f64::INFINITY, f64::min);
                assert!(priced.relaxed_minimum <= best + 1e-9);
                assert!(priced
                    .routes
                    .windows(2)
                    .all(|pair| pair[0].reduced_cost <= pair[1].reduced_cost));
            }
        }
    }

    #[test]
    fn reachable_waves_match_dense_reference() {
        for (seed, n, capacity) in [(71, 6, 11), (74, 7, 19), (82, 8, 33), (91, 7, 54)] {
            let instance = instance(seed, n, capacity);
            let pricer = Pricer::new(&instance).unwrap();
            let width = pricer.services + 1;
            let prices: Vec<f32> = (0..width)
                .map(|node| (node as f32 * 11.75) - 23.0)
                .collect();
            let marked = pricer.reachable(None).unwrap();
            assert!(marked[0]);
            assert!(marked.iter().any(|&state| !state));
            let mut dense = vec![f32::INFINITY; marked.len() * width];
            let mut row = vec![f32::INFINITY; width];
            for sum in (0..=2 * pricer.levels).rev() {
                for (picked, peak) in pricer.wave(sum) {
                    pricer.completion(&dense, &prices, picked, peak, &mut row);
                    let state = pricer.state(picked, peak);
                    dense[state * width..(state + 1) * width].copy_from_slice(&row);
                    if marked[state] {
                        for node in 1..=pricer.services {
                            if let Some((p, q)) = pricer.next(node, picked, peak) {
                                assert!(marked[pricer.state(p, q)]);
                            }
                        }
                    }
                }
            }
            let serial = pricer.completions(&prices, 1, None).unwrap();
            let parallel = pricer.completions(&prices, 2, None).unwrap();
            for (state, &reachable) in marked.iter().enumerate() {
                let row = state * width..(state + 1) * width;
                for (s, (p, dense)) in serial[row.clone()]
                    .iter()
                    .zip(parallel[row.clone()].iter().zip(&dense[row]))
                {
                    assert_eq!(s.to_bits(), p.to_bits());
                    if reachable {
                        assert_eq!(s.to_bits(), dense.to_bits());
                    } else {
                        assert_eq!(*s, f32::INFINITY);
                    }
                }
            }
        }
    }

    #[test]
    fn last_node_and_column_limits_preserve_coverage_flags() {
        let inst = Instance::new(1, vec![1, 1], vec![1, 1], vec![vec![0; 3]; 3]).unwrap();
        let pricer = Pricer::new(&inst).unwrap();
        for workers in [1, 2] {
            for prices in [[10., 1., 0., 0.], [1., 1., 0., 0.]] {
                for limit in 1..=7 {
                    let r = pricer
                        .price(&prices, 0., limit, 100, workers, None)
                        .unwrap();
                    assert!(r.complete);
                    assert_eq!(r.routes.len(), limit.min(6));
                    assert_eq!(r.truncated, limit < 6);
                }
                for nodes in 0..=10 {
                    let r = pricer
                        .price(&prices, 0., 100, nodes, workers, None)
                        .unwrap();
                    if r.complete {
                        assert_eq!(r.routes.len(), 6);
                    }
                    if nodes == 3 {
                        assert!(!r.complete);
                    }
                }
                let all = pricer.price(&prices, 0., 100, 100, workers, None).unwrap();
                let exact = (1..100)
                    .find(|&n| {
                        pricer
                            .price(&prices, 0., 100, n, workers, None)
                            .unwrap()
                            .complete
                    })
                    .unwrap();
                assert_eq!(
                    pricer
                        .price(&prices, 0., 100, exact, workers, None)
                        .unwrap()
                        .routes,
                    all.routes
                );
            }
        }
    }

    #[test]
    fn limits_are_reported_and_unsuitable_instances_are_declined() {
        let inst = instance(5, 5, 12);
        let pricer = Pricer::new(&inst).unwrap();
        let prices = vec![100.0; 10];
        let full = pricer
            .price(&prices, 0.0, usize::MAX, u64::MAX, 2, None)
            .unwrap();
        assert!(full.complete && !full.truncated && full.routes.len() > 3);
        for limit in 1..full.routes.len() {
            let cut = pricer
                .price(&prices, 0.0, limit, u64::MAX, 2, None)
                .unwrap();
            assert!(cut.complete && cut.truncated);
            let reduced =
                |routes: &[PricedRoute]| routes.iter().map(|r| r.reduced_cost).collect::<Vec<_>>();
            assert_eq!(reduced(&cut.routes), reduced(&full.routes[..limit]));
        }
        let exact = pricer
            .price(&prices, 0.0, full.routes.len(), u64::MAX, 2, None)
            .unwrap();
        assert!(!exact.truncated && exact.routes == full.routes);
        let none = pricer.price(&prices, 0.0, 0, u64::MAX, 2, None).unwrap();
        assert!(none.routes.is_empty() && none.truncated);
        let stopped = pricer.price(&prices, 0.0, usize::MAX, 2, 2, None).unwrap();
        assert!(!stopped.complete);
        let expired = pricer
            .price(&prices, 0.0, usize::MAX, u64::MAX, 2, Some(Instant::now()))
            .unwrap();
        assert!(!expired.complete && expired.routes.is_empty());
        assert!(pricer.price(&prices[1..], 0.0, 1, 1, 1, None).is_err());
        assert!(pricer.price(&[f64::NAN; 10], 0.0, 1, 1, 1, None).is_err());

        let zero = Instance::new(10, vec![0, 5], vec![5, 5], vec![vec![0; 3]; 3]).unwrap();
        assert!(Pricer::new(&zero).is_none());
        let long = Instance::new(100, vec![1; 12], vec![1; 12], vec![vec![0; 13]; 13]).unwrap();
        assert!(Pricer::new(&long).is_none());
        let fine =
            Instance::new(1000, vec![300, 400], vec![500, 600], vec![vec![0; 3]; 3]).unwrap();
        assert!(Pricer::new(&fine).is_some());
        let coprime =
            Instance::new(1009, vec![300, 400], vec![500, 600], vec![vec![0; 3]; 3]).unwrap();
        assert!(Pricer::new(&coprime).is_none());
    }
}
