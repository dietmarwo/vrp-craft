//! Optimizes interleavings of fixed delivery and pickup lists.

use crate::vrpddp::{Instance, Route, Solution};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

const CACHE_ENTRIES: usize = 4096;
const MEMORY_LIMIT: usize = 32 * 1024 * 1024;
type Lists = (Route, Route);
type Witness = (i64, Route);
type Entry = (Arc<Lists>, Arc<Witness>);

#[derive(Default)]
struct Work {
    touched: Vec<Entry>,
    staged_bytes: usize,
    states: u64,
    end: Option<Instant>,
    #[cfg(test)]
    remaining: Option<std::cell::Cell<usize>>,
}

impl Work {
    fn check(&self) -> Option<()> {
        #[cfg(test)]
        if let Some(remaining) = &self.remaining {
            remaining.set(remaining.get().checked_sub(1)?);
        }
        (!self.end.is_some_and(|end| Instant::now() >= end)).then_some(())
    }
}

/// One decoder and cache for a single immutable instance.
pub struct Decoder<'a> {
    instance: &'a Instance,
    cached: HashMap<Arc<Lists>, Arc<Witness>>,
    lru: VecDeque<Arc<Lists>>,
    bytes: usize,
    pub states: u64,
    #[cfg(test)]
    interrupt_after: Option<usize>,
}

impl<'a> Decoder<'a> {
    pub fn new(instance: &'a Instance) -> Self {
        Self {
            instance,
            cached: HashMap::new(),
            lru: VecDeque::new(),
            bytes: 0,
            states: 0,
            #[cfg(test)]
            interrupt_after: None,
        }
    }

    fn work(&self, end: Option<Instant>) -> Work {
        Work {
            end,
            #[cfg(test)]
            remaining: self.interrupt_after.map(std::cell::Cell::new),
            ..Work::default()
        }
    }

    pub fn route(
        &mut self,
        members: &[usize],
        inherited: Option<&[usize]>,
        end: Option<Instant>,
    ) -> Option<Route> {
        let mut work = self.work(end);
        let route = self.build(members, inherited, &mut work)?;
        self.commit(work)?;
        Some(route)
    }

    pub fn cover(
        &mut self,
        groups: &[Route],
        inherited: Option<&[Route]>,
        end: Option<Instant>,
    ) -> Option<Solution> {
        let mut work = self.work(end);
        work.check()?;
        let mut routes = Vec::new();
        let mut audit_cost = 0i64;
        for (index, group) in groups.iter().enumerate() {
            work.check()?;
            if group.is_empty() {
                continue;
            }
            let prior = inherited.and_then(|routes| routes.get(index));
            let route = self.build(group, prior.map(Vec::as_slice), &mut work)?;
            audit_cost = audit_cost.checked_add(walk(self.instance, &route)?)?;
            routes.push(route);
        }
        let solution = self.instance.evaluate(&routes).ok()?;
        if solution.cost != audit_cost {
            return None;
        }
        self.commit(work)?;
        Some(solution)
    }

    fn commit(&mut self, work: Work) -> Option<()> {
        // The cache write set stays private until every cancellation point passes.
        for _ in &work.touched {
            work.check()?;
        }
        work.check()?;
        let states = self.states.checked_add(work.states)?;
        for (key, witness) in work.touched {
            if self.cached.contains_key(&key) {
                if let Some(position) = self.lru.iter().position(|old| old == &key) {
                    self.lru.remove(position);
                }
                self.lru.push_back(key);
                continue;
            }
            let bytes = entry_bytes(&key, &witness);
            if bytes > MEMORY_LIMIT {
                continue;
            }
            while self.lru.len() >= CACHE_ENTRIES || self.bytes + bytes > MEMORY_LIMIT {
                let oldest = self.lru.pop_front().expect("cache accounting");
                let old = self.cached.remove(&oldest).expect("cache accounting");
                self.bytes -= entry_bytes(&oldest, &old);
            }
            self.bytes += bytes;
            self.cached.insert(key.clone(), witness);
            self.lru.push_back(key);
        }
        self.states = states;
        Some(())
    }

    fn build(
        &self,
        members: &[usize],
        inherited: Option<&[usize]>,
        work: &mut Work,
    ) -> Option<Route> {
        work.check()?;
        let mut sorted = members.to_vec();
        sorted.sort_unstable();
        let n = self.instance.n();
        if sorted.is_empty()
            || sorted[0] == 0
            || sorted[sorted.len() - 1] > 2 * n
            || sorted.windows(2).any(|pair| pair[0] == pair[1])
        {
            return None;
        }
        let split = sorted.partition_point(|&node| node <= n);
        let (delivery, pickup) = sorted.split_at(split);
        prefix(self.instance, delivery)?;
        prefix(self.instance, pickup)?;

        let mut lists = Vec::new();
        if let Some(old) = inherited {
            let mut old_members = old.to_vec();
            old_members.sort_unstable();
            if old_members == sorted {
                verified(self.instance, old)?;
                return Some(old.to_vec());
            }
            let mut inherited_lists = Lists::default();
            for &node in old {
                if sorted.binary_search(&node).is_ok() {
                    let side = if node <= n {
                        &mut inherited_lists.0
                    } else {
                        &mut inherited_lists.1
                    };
                    if !side.contains(&node) {
                        side.push(node);
                    }
                }
            }
            lists.push((
                insertion(self.instance, inherited_lists.0, delivery, work)?,
                insertion(self.instance, inherited_lists.1, pickup, work)?,
            ));
        }

        let delivery = insertion(self.instance, Vec::new(), delivery, work)?;
        let pickup = insertion(self.instance, Vec::new(), pickup, work)?;
        let fallback: Route = delivery.iter().chain(&pickup).copied().collect();
        let mut best = verified(self.instance, &fallback).map(|cost| (cost, fallback));
        let mut reverse_delivery = delivery.clone();
        reverse_delivery.reverse();
        let mut reverse_pickup = pickup.clone();
        reverse_pickup.reverse();
        for deliveries in [&delivery, &reverse_delivery] {
            for pickups in [&pickup, &reverse_pickup] {
                let pair = (deliveries.clone(), pickups.clone());
                if !lists.contains(&pair) {
                    lists.push(pair);
                }
            }
        }

        for key in lists {
            work.check()?;
            let key = Arc::new(key);
            let witness = if let Some(witness) = self.cached.get(&key) {
                witness.clone()
            } else if let Some((_, witness)) =
                work.touched.iter().rev().find(|(old, _)| old == &key)
            {
                witness.clone()
            } else {
                let Some(witness) = interleave(self.instance, &key, work)? else {
                    continue;
                };
                Arc::new(witness)
            };
            if best.as_ref().is_none_or(|old| witness.0 < old.0) {
                best = Some((*witness).clone());
            }
            let staged_bytes = work.staged_bytes.checked_add(entry_bytes(&key, &witness))?;
            if staged_bytes > MEMORY_LIMIT {
                return None;
            }
            work.staged_bytes = staged_bytes;
            work.touched.push((key, witness));
        }
        best.map(|(_, route)| route)
    }
}

fn entry_bytes(key: &Lists, witness: &Witness) -> usize {
    // Account for vector allocations and conservatively budget table and LRU overhead.
    256 + (key.0.capacity() + key.1.capacity() + witness.1.capacity()) * size_of::<usize>()
}

fn insertion(inst: &Instance, mut order: Route, nodes: &[usize], work: &Work) -> Option<Route> {
    let mut remaining: Route = nodes
        .iter()
        .copied()
        .filter(|node| !order.contains(node))
        .collect();
    while !remaining.is_empty() {
        let mut best = None;
        for (index, &node) in remaining.iter().enumerate() {
            work.check()?;
            for pos in 0..=order.len() {
                let left = if pos == 0 { 0 } else { order[pos - 1] };
                let right = order.get(pos).copied().unwrap_or(0);
                let bypass = if order.is_empty() {
                    0
                } else {
                    inst.dist(left, right)
                };
                let delta = i128::from(inst.dist(left, node)) + i128::from(inst.dist(node, right))
                    - i128::from(bypass);
                let candidate = (delta, node, pos, index);
                if best.is_none_or(|previous| candidate < previous) {
                    best = Some(candidate);
                }
            }
        }
        let (_, node, pos, index) = best?;
        remaining.swap_remove(index);
        order.insert(pos, node);
    }
    Some(order)
}

fn prefix(inst: &Instance, list: &[usize]) -> Option<Vec<i64>> {
    let mut result = Vec::with_capacity(list.len() + 1);
    let mut sum = 0i64;
    result.push(0);
    for &node in list {
        sum = sum.checked_add(inst.demand(node))?;
        if sum > inst.capacity() {
            return None;
        }
        result.push(sum);
    }
    Some(result)
}

#[derive(Clone, Copy)]
struct State {
    cost: i64,
    predecessor: usize,
}

fn interleave(inst: &Instance, lists: &Lists, work: &mut Work) -> Option<Option<Witness>> {
    work.check()?;
    let (a, b) = lists;
    let (Some(d), Some(p)) = (prefix(inst, a), prefix(inst, b)) else {
        return Some(None);
    };
    if a.is_empty() && b.is_empty() {
        return Some(None);
    }
    let cols = p.len();
    let cells = d.len().checked_mul(cols)?.checked_mul(2)?;
    if cells.checked_mul(size_of::<Option<State>>())? > MEMORY_LIMIT {
        return None;
    }
    let mut dp = Vec::new();
    dp.try_reserve_exact(cells).ok()?;
    dp.resize(cells, None);
    dp[0] = Some(State {
        cost: 0,
        predecessor: 0,
    });
    let index = |i, j, kind| (i * cols + j) * 2 + kind;
    for layer in 0..=a.len() + b.len() {
        work.check()?;
        for i in layer.saturating_sub(b.len())..=layer.min(a.len()) {
            let j = layer - i;
            for kind in 0..2 {
                let Some(State { cost, .. }) = dp[index(i, j, kind)] else {
                    continue;
                };
                work.states = work.states.checked_add(1)?;
                let node = match kind {
                    0 if i > 0 => a[i - 1],
                    1 => b[j - 1],
                    _ => 0,
                };
                let next_delivery = a.get(i).filter(|&&next| node != next + inst.n());
                let next_pickup = b
                    .get(j)
                    .filter(|_| p[j + 1] <= inst.capacity() - (d[a.len()] - d[i]));
                for (next, ni, nj, next_kind) in
                    [(next_delivery, i + 1, j, 0), (next_pickup, i, j + 1, 1)]
                {
                    let Some(&next) = next else { continue };
                    let Some(next_cost) = cost.checked_add(inst.dist(node, next)) else {
                        continue;
                    };
                    let target = &mut dp[index(ni, nj, next_kind)];
                    if target.is_none_or(|old| next_cost < old.cost) {
                        *target = Some(State {
                            cost: next_cost,
                            predecessor: kind,
                        });
                    }
                }
            }
        }
    }
    let terminal = [a.last(), b.last()]
        .into_iter()
        .enumerate()
        .filter_map(|(kind, node)| {
            let state = dp[index(a.len(), b.len(), kind)]?;
            Some((state.cost.checked_add(inst.dist(*node?, 0))?, kind))
        })
        .min();
    let Some((cost, mut kind)) = terminal else {
        return Some(None);
    };
    let (mut i, mut j) = (a.len(), b.len());
    let mut order = Vec::with_capacity(i + j);
    while i + j > 0 {
        let predecessor = dp[index(i, j, kind)]?.predecessor;
        if kind == 0 {
            i -= 1;
            order.push(a[i]);
        } else {
            j -= 1;
            order.push(b[j]);
        }
        kind = predecessor;
    }
    order.reverse();
    (verified(inst, &order) == Some(cost)).then_some(Some((cost, order)))
}

fn verified(inst: &Instance, route: &[usize]) -> Option<i64> {
    let cost = walk(inst, route)?;
    (inst.route_cost(route) == Some(cost)).then_some(cost)
}

fn walk(inst: &Instance, route: &[usize]) -> Option<i64> {
    let n = inst.n();
    let mut load = 0i128;
    for &node in route {
        if !(1..=2 * n).contains(&node) {
            return None;
        }
        if node <= n {
            load = load.checked_add(i128::from(inst.demand(node)))?;
        }
    }
    let capacity = i128::from(inst.capacity());
    if route.is_empty() || load > capacity {
        return None;
    }
    let mut cost = 0i128;
    let mut last = 0;
    for &node in route {
        let quantity = i128::from(inst.demand(node));
        if node <= n {
            if last == n + node {
                return None;
            }
            load = load.checked_sub(quantity)?;
        } else {
            load = load.checked_add(quantity)?;
        }
        if !(0..=capacity).contains(&load) {
            return None;
        }
        cost = cost.checked_add(i128::from(inst.dist(last, node)))?;
        last = node;
    }
    i64::try_from(cost.checked_add(i128::from(inst.dist(last, 0)))?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(seed: &mut u64, bound: usize) -> usize {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((*seed >> 32) as usize) % bound
    }

    fn oracle(inst: &Instance, a: &[usize], b: &[usize], order: &mut Route) -> Option<i64> {
        if a.is_empty() && b.is_empty() {
            return inst.route_cost(order);
        }
        let mut best = None;
        if let Some((&node, rest)) = a.split_first() {
            order.push(node);
            best = oracle(inst, rest, b, order);
            order.pop();
        }
        if let Some((&node, rest)) = b.split_first() {
            order.push(node);
            if let Some(cost) = oracle(inst, a, rest, order) {
                best = Some(best.map_or(cost, |old| old.min(cost)));
            }
            order.pop();
        }
        best
    }

    #[test]
    fn fixed_lists_match_exhaustive_interleavings() {
        let mut seed = 530;
        for _ in 0..2048 {
            let n = 5;
            let cap = 1 + random(&mut seed, 15);
            let d = (0..n).map(|_| random(&mut seed, cap + 1) as i64).collect();
            let p = (0..n).map(|_| random(&mut seed, cap + 1) as i64).collect();
            let mut matrix = vec![vec![0; n + 1]; n + 1];
            for i in 0..=n {
                for j in 0..=i {
                    let cost = random(&mut seed, 23) as i64;
                    matrix[i][j] = cost;
                    matrix[j][i] = cost;
                }
            }
            let inst = Instance::new(cap as i64, d, p, matrix).unwrap();
            let mut a: Route = (1..=n).collect();
            let mut b: Route = (n + 1..=2 * n).collect();
            for list in [&mut a, &mut b] {
                for i in (1..n).rev() {
                    list.swap(i, random(&mut seed, i + 1));
                }
                list.truncate(random(&mut seed, n + 1));
            }
            let expected = oracle(&inst, &a, &b, &mut Vec::new());
            let actual = interleave(&inst, &(a.clone(), b.clone()), &mut Work::default()).unwrap();
            assert_eq!(actual.as_ref().map(|w| w.0), expected);
            if let Some((cost, route)) = actual {
                assert_eq!(walk(&inst, &route), Some(cost));
                assert_eq!(inst.route_cost(&route), Some(cost));
                assert_eq!(
                    route
                        .iter()
                        .copied()
                        .filter(|&node| node <= n)
                        .collect::<Route>(),
                    a
                );
                assert_eq!(
                    route
                        .iter()
                        .copied()
                        .filter(|&node| node > n)
                        .collect::<Route>(),
                    b
                );
            }
        }
    }

    #[test]
    fn every_small_split_assignment_matches_brute_force() {
        let inst = Instance::new(4, vec![4, 2, 0], vec![0, 1, 4], vec![vec![1; 4]; 4]).unwrap();
        let mut decoder = Decoder::new(&inst);
        for bits in 0..64 {
            let mut groups = [Vec::new(), Vec::new()];
            for id in 1..=6 {
                groups[(bits >> (id - 1)) & 1].push(id);
            }
            let expected = groups.iter().all(|group| {
                if group.is_empty() {
                    return true;
                }
                let d: Route = group.iter().copied().filter(|&node| node <= 3).collect();
                let p: Route = group.iter().copied().filter(|&node| node > 3).collect();
                oracle(&inst, &d, &p, &mut Vec::new()).is_some()
            });
            let actual = decoder.cover(&groups, None, None);
            assert_eq!(actual.is_some(), expected);
            if let Some(actual) = actual {
                assert_eq!(inst.evaluate(&actual.routes).unwrap(), actual);
            }
        }
    }

    #[test]
    fn validates_boundaries_coverage_and_overflow() {
        let instance = Instance::new(
            1,
            vec![1, 0],
            vec![0, 1],
            vec![vec![0, 1, 1], vec![1, 3, i64::MAX], vec![1, i64::MAX, 5]],
        )
        .unwrap();
        let mut decoder = Decoder::new(&instance);
        assert_eq!(decoder.route(&[1, 3], Some(&[3, 1]), None), None);
        assert_eq!(decoder.route(&[1, 3], None, None), Some(vec![1, 3]));
        assert_eq!(decoder.route(&[1, 4], None, None), None);
        assert_eq!(decoder.route(&[3, 3], None, None), None);
        assert_eq!(decoder.cover(&[vec![1, 3], vec![2]], None, None), None);
        assert_eq!(
            decoder.cover(&[vec![1, 3], vec![2, 4], vec![4]], None, None),
            None
        );
        assert_eq!(
            decoder
                .cover(&[vec![1, 3], vec![], vec![2, 4]], None, None)
                .unwrap()
                .cost,
            12
        );
        assert!(Instance::new(1, vec![0], vec![0], vec![vec![0, 1], vec![2, 0]]).is_err());
    }

    #[test]
    fn interruption_leaves_counter_and_cache_unchanged_through_eviction() {
        let inst = Instance::new(5, vec![1; 3], vec![1; 3], vec![vec![1; 4]; 4]).unwrap();
        let mut decoder = Decoder::new(&inst);
        // Populate the cache so the uninterrupted transaction must evict a key.
        for id in 0..CACHE_ENTRIES {
            let key = Arc::new((vec![id], Vec::new()));
            let witness = Arc::new((0, Vec::new()));
            decoder.bytes += entry_bytes(&key, &witness);
            decoder.cached.insert(key.clone(), witness);
            decoder.lru.push_back(key);
        }
        let cache = decoder.cached.clone();
        let order = decoder.lru.clone();
        let bytes = decoder.bytes;
        let groups = [vec![1, 2, 3, 4, 5, 6]];
        for count in 0..1000 {
            decoder.interrupt_after = Some(count);
            if let Some(solution) = decoder.cover(&groups, None, None) {
                assert_eq!(solution.cost, 7);
                assert!(count > 20);
                assert_ne!(decoder.cached, cache);
                assert_eq!(decoder.lru.len(), CACHE_ENTRIES);
                assert!(decoder.states > 0);
                return;
            }
            assert_eq!(decoder.cached, cache);
            assert_eq!(decoder.lru, order);
            assert_eq!(decoder.bytes, bytes);
            assert_eq!(decoder.states, 0);
        }
        panic!("no uninterrupted transaction");
    }
}
