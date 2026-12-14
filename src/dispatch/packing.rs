use std::cmp::Ordering;
use std::mem::{self, size_of};

use super::{fleet_limit, ConstructionRng};
use crate::{
    checker::Fleet,
    instance::Instance,
    solution::{RebuildError, RebuildWork, Solution},
};

const RETRY_TAG: u64 = 0x5041434B5F445031;
const POLL_INTERVAL: usize = 256;

#[derive(Clone, Copy, Debug)]
pub struct PackingStats {
    /// Number of packing passes started, including a retry.
    pub passes: usize,
    /// Reachable states inspected by the subset-sum solver.
    pub transitions: u64,
    /// Charged work outside the subset-sum transitions.
    pub other_work: u64,
    /// Peak admitted packing and reconstruction buffer bytes.
    pub peak_bytes: usize,
    pub outcome: &'static str,
    /// Remaining shared wall budget at entry, absent for fixed-iteration runs.
    pub remaining: Option<std::time::Duration>,
    pub elapsed: std::time::Duration,
    pub retry_seed: Option<u64>,
    /// Constructor estimate. Only the dispatch checker can admit this cost.
    pub candidate_cost: Option<f64>,
}

impl Default for PackingStats {
    fn default() -> Self {
        Self {
            passes: 0,
            transitions: 0,
            other_work: 0,
            peak_bytes: 0,
            outcome: "not_attempted",
            remaining: None,
            elapsed: std::time::Duration::ZERO,
            retry_seed: None,
            candidate_cost: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Limits {
    states: usize,
    bytes: usize,
    transitions: u64,
    other_work: u64,
}

const LIMITS: Limits = Limits {
    states: 65_536,
    bytes: 8 * 1024 * 1024,
    transitions: 2_000_000,
    other_work: 4_000_000,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Halt {
    Miss,
    Resource,
    Allocation,
    Interrupted,
}

type PackingResult<T> = Result<T, Halt>;

struct Work<'a> {
    limits: Limits,
    stop: &'a mut dyn FnMut() -> bool,
    stats: PackingStats,
    until_poll: usize,
    live_bytes: usize,
}

impl<'a> Work<'a> {
    fn new(limits: Limits, stop: &'a mut dyn FnMut() -> bool) -> Self {
        Self {
            limits,
            stop,
            stats: PackingStats::default(),
            until_poll: 0,
            live_bytes: 0,
        }
    }

    fn poll(&mut self) -> PackingResult<()> {
        self.until_poll = POLL_INTERVAL;
        if (self.stop)() {
            Err(Halt::Interrupted)
        } else {
            Ok(())
        }
    }

    fn step(&mut self, transition: bool) -> PackingResult<()> {
        if self.until_poll == 0 {
            self.poll()?;
        }
        let (count, limit) = if transition {
            (&mut self.stats.transitions, self.limits.transitions)
        } else {
            (&mut self.stats.other_work, self.limits.other_work)
        };
        if *count >= limit {
            return Err(Halt::Resource);
        }
        *count += 1;
        self.until_poll -= 1;
        Ok(())
    }

    fn other(&mut self) -> PackingResult<()> {
        self.step(false)
    }

    fn admit(&mut self, additional: usize) -> PackingResult<()> {
        let peak = self
            .live_bytes
            .checked_add(additional)
            .filter(|&bytes| bytes <= self.limits.bytes)
            .ok_or(Halt::Resource)?;
        self.stats.peak_bytes = self.stats.peak_bytes.max(peak);
        Ok(())
    }

    fn reserve<T>(&mut self, buffer: &mut Vec<T>, capacity: usize) -> PackingResult<()> {
        if capacity <= buffer.capacity() {
            return Ok(());
        }
        self.poll()?;
        let previous = bytes::<T>(buffer.capacity())?;
        let planned = bytes::<T>(capacity)?;
        // A moving reallocation may briefly hold the old and new buffers.
        self.admit(planned)?;
        buffer
            .try_reserve_exact(capacity - buffer.len())
            .map_err(|_| Halt::Allocation)?;
        let actual = bytes::<T>(buffer.capacity())?;
        self.admit(actual)?;
        self.live_bytes += actual - previous;
        Ok(())
    }

    fn push<T>(&mut self, buffer: &mut Vec<T>, item: T) -> PackingResult<()> {
        if buffer.len() == buffer.capacity() {
            let capacity = buffer
                .capacity()
                .max(1)
                .checked_mul(2)
                .ok_or(Halt::Resource)?;
            self.reserve(buffer, capacity)?;
        }
        buffer.push(item);
        Ok(())
    }

    fn release<T>(&mut self, buffer: Vec<T>) {
        self.live_bytes -= buffer.capacity() * size_of::<T>();
        drop(buffer);
    }
}

fn bytes<T>(capacity: usize) -> PackingResult<usize> {
    capacity.checked_mul(size_of::<T>()).ok_or(Halt::Resource)
}

#[derive(Clone, Copy)]
struct Key {
    node: usize,
    id: i64,
    distance: f64,
}

impl Key {
    fn by_distance(left: &Self, right: &Self) -> Ordering {
        left.distance
            .total_cmp(&right.distance)
            .then_with(|| left.id.cmp(&right.id))
    }
}

/// Each merge append and comparison consumes work, including for large inputs. The merge
/// buffer is also used to establish the stable customer order before the first pass.
fn merge_sort<T: Copy>(
    items: &mut Vec<T>,
    buffer: &mut Vec<T>,
    work: &mut Work<'_>,
    compare: impl Fn(&T, &T) -> Ordering,
) -> PackingResult<()> {
    let len = items.len();
    if len < 2 {
        return Ok(());
    }
    work.reserve(buffer, len)?;
    let mut width = 1;
    while width < len {
        let step = width * 2;
        for start in (0..len).step_by(step) {
            let middle = (start + width).min(len);
            let end = (start + step).min(len);
            let (mut left, mut right) = (start, middle);
            while left < middle || right < end {
                work.other()?;
                let take_left = if left == middle {
                    false
                } else if right == end {
                    true
                } else {
                    work.other()?;
                    compare(&items[left], &items[right]) != Ordering::Greater
                };
                if take_left {
                    buffer.push(items[left]);
                    left += 1;
                } else {
                    buffer.push(items[right]);
                    right += 1;
                }
            }
        }
        mem::swap(items, buffer);
        buffer.clear();
        width = step;
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Link {
    predecessor: usize,
    customer: usize,
}

#[derive(Default)]
struct Subsets {
    links: Vec<Link>,
    reachable: Vec<usize>,
    best: usize,
}

impl Subsets {
    fn reset(&mut self, states: usize, work: &mut Work<'_>) -> PackingResult<()> {
        if states > work.limits.states {
            return Err(Halt::Resource);
        }
        for &sum in &self.reachable {
            work.other()?;
            self.links[sum] = Link::default();
        }
        self.reachable.clear();
        work.reserve(&mut self.links, states)?;
        work.reserve(&mut self.reachable, states)?;
        while self.links.len() < states {
            work.other()?;
            self.links.push(Link::default());
        }
        self.reachable.push(0);
        self.best = 0;
        Ok(())
    }

    fn fill(
        &mut self,
        instance: &Instance,
        ordered: &[Key],
        target: usize,
        divisor: i64,
        work: &mut Work<'_>,
    ) -> PackingResult<()> {
        if target == 0 {
            return Ok(());
        }
        for &key in ordered {
            work.other()?;
            let scaled = instance.demand[key.node] / divisor;
            let demand = usize::try_from(scaled)
                .ok()
                .filter(|&demand| demand <= target);
            let previous_len = self.reachable.len();
            for index in 0..previous_len {
                work.step(true)?;
                let Some(demand) = demand else { continue };
                let sum = self.reachable[index];
                if demand > target - sum {
                    continue;
                }
                let next = sum + demand;
                if self.links[next].customer != 0 {
                    continue;
                }
                self.links[next] = Link {
                    predecessor: sum,
                    customer: key.node,
                };
                self.reachable.push(next);
                self.best = self.best.max(next);
                if next == target {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn route(&self, anchor: usize, work: &mut Work<'_>) -> PackingResult<Vec<usize>> {
        work.poll()?;
        let mut route = Vec::new();
        work.push(&mut route, anchor)?;
        let mut sum = self.best;
        while sum != 0 {
            work.other()?;
            let link = self.links[sum];
            work.push(&mut route, link.customer)?;
            sum = link.predecessor;
        }
        for offset in 0..(route.len() - 1) / 2 {
            work.other()?;
            let end = route.len() - 1 - offset;
            route.swap(1 + offset, end);
        }
        Ok(route)
    }
}

struct Scratch {
    ordered: Vec<Key>,
    active: Vec<bool>,
    candidates: Vec<Key>,
    merge: Vec<Key>,
    subsets: Subsets,
    divisor: i64,
    demand: i64,
    positive: usize,
}

impl Scratch {
    fn new(instance: &Instance, limit: usize, work: &mut Work<'_>) -> PackingResult<Self> {
        let mut ordered = Vec::new();
        let mut active = Vec::new();
        let mut merge = Vec::new();
        let mut divisor = 0;
        let mut demand = 0;
        let mut positive = 0;
        work.reserve(&mut ordered, instance.size() - 1)?;
        work.reserve(&mut active, instance.size())?;
        active.push(false);
        for node in 1..instance.size() {
            work.other()?;
            let load = instance.demand[node];
            if load > instance.capacity {
                return Err(Halt::Miss);
            }
            if load > 0 {
                positive += 1;
                demand += load;
                let mut rest = load;
                while rest > 0 {
                    work.other()?;
                    (divisor, rest) = (rest, divisor % rest);
                }
            }
            active.push(false);
            ordered.push(Key {
                node,
                id: instance.external_id(node).expect("customer ID exists"),
                distance: 0.0,
            });
        }
        if i128::from(demand) > fleet_capacity(instance.capacity, limit) {
            return Err(Halt::Miss);
        }
        merge_sort(&mut ordered, &mut merge, work, |a, b| a.id.cmp(&b.id))?;
        Ok(Self {
            ordered,
            active,
            candidates: Vec::new(),
            merge,
            subsets: Subsets::default(),
            divisor,
            demand,
            positive,
        })
    }

    fn anchor(
        &self,
        instance: &Instance,
        remaining: usize,
        retry: &mut Option<ConstructionRng>,
        work: &mut Work<'_>,
    ) -> PackingResult<usize> {
        let mut draw = retry
            .as_mut()
            .map(|rng| (rng.next() % remaining as u64) as usize);
        let mut anchor = 0;
        for &key in &self.ordered {
            work.other()?;
            if !self.active[key.node] {
                continue;
            }
            if let Some(index) = &mut draw {
                if *index == 0 {
                    return Ok(key.node);
                }
                *index -= 1;
            } else if instance.demand[key.node] > instance.demand[anchor] {
                anchor = key.node;
            }
        }
        Ok(anchor)
    }

    fn pass(
        &mut self,
        instance: &Instance,
        limit: usize,
        mut retry: Option<ConstructionRng>,
        work: &mut Work<'_>,
    ) -> PackingResult<(Vec<Vec<usize>>, bool)> {
        for &key in &self.ordered {
            work.other()?;
            self.active[key.node] = instance.demand[key.node] > 0;
        }
        let mut remaining = self.positive;
        let mut demand = self.demand;
        let mut routes = Vec::new();
        while remaining > 0 && routes.len() < limit {
            work.poll()?;
            let anchor = self.anchor(instance, remaining, &mut retry, work)?;
            self.active[anchor] = false;
            remaining -= 1;
            demand -= instance.demand[anchor];

            let room = (instance.capacity - instance.demand[anchor]).min(demand);
            let target = usize::try_from(room / self.divisor).map_err(|_| Halt::Resource)?;
            let states = target.checked_add(1).ok_or(Halt::Resource)?;
            self.subsets.reset(states, work)?;
            if target > 0 {
                self.candidates.clear();
                work.reserve(&mut self.candidates, remaining)?;
                for &key in &self.ordered {
                    work.other()?;
                    if self.active[key.node] {
                        work.other()?;
                        self.candidates.push(Key {
                            distance: instance.dist(anchor, key.node),
                            ..key
                        });
                    }
                }
                merge_sort(
                    &mut self.candidates,
                    &mut self.merge,
                    work,
                    Key::by_distance,
                )?;
                self.subsets
                    .fill(instance, &self.candidates, target, self.divisor, work)?;
            }
            let route = self.subsets.route(anchor, work)?;
            for &node in &route[1..] {
                work.other()?;
                self.active[node] = false;
                remaining -= 1;
                demand -= instance.demand[node];
            }
            work.push(&mut routes, route)?;
            if i128::from(demand) > fleet_capacity(instance.capacity, limit - routes.len()) {
                break;
            }
        }
        Ok((routes, remaining == 0))
    }
}

fn fleet_capacity(capacity: i64, vehicles: usize) -> i128 {
    i128::from(capacity) * vehicles as i128
}

fn insertion_delta(instance: &Instance, a: usize, node: usize, b: usize) -> f64 {
    (instance.dist(a, node) - instance.dist(a, b)) + instance.dist(node, b)
}

fn insert_zero(
    instance: &Instance,
    routes: &mut [Vec<usize>],
    node: usize,
    work: &mut Work<'_>,
) -> PackingResult<()> {
    let mut best: Option<(f64, usize, usize)> = None;
    for (route_index, route) in routes.iter().enumerate() {
        let mut a = 0;
        for (position, b) in route.iter().copied().chain(std::iter::once(0)).enumerate() {
            work.other()?;
            let delta = insertion_delta(instance, a, node, b);
            if best.is_none_or(|(old, _, _)| delta.total_cmp(&old).is_lt()) {
                best = Some((delta, route_index, position));
            }
            a = b;
        }
    }
    let (_, route_index, position) = best.expect("at least one nonempty route");
    let route = &mut routes[route_index];
    let end = route.len();
    work.push(route, node)?;
    for index in (position..end).rev() {
        work.other()?;
        route.swap(index, index + 1);
    }
    Ok(())
}

fn singleton(routes: &mut Vec<Vec<usize>>, node: usize, work: &mut Work<'_>) -> PackingResult<()> {
    let mut route = Vec::new();
    work.reserve(&mut route, 1)?;
    route.push(node);
    work.push(routes, route)?;
    Ok(())
}

fn split(
    instance: &Instance,
    routes: &mut Vec<Vec<usize>>,
    work: &mut Work<'_>,
) -> PackingResult<()> {
    let mut best: Option<(f64, i64, usize, usize)> = None;
    for (route_index, route) in routes.iter().enumerate() {
        work.other()?;
        if route.len() < 2 {
            continue;
        }
        let mut a = 0;
        for (position, &node) in route.iter().enumerate() {
            work.other()?;
            let b = route.get(position + 1).copied().unwrap_or(0);
            let delta = (instance.dist(0, node) - instance.dist(a, node))
                + (instance.dist(node, 0) - instance.dist(node, b))
                + instance.dist(a, b);
            let id = instance.external_id(node).expect("customer ID exists");
            if best.is_none_or(|(old, old_id, _, _)| {
                delta.total_cmp(&old).then_with(|| id.cmp(&old_id)).is_lt()
            }) {
                best = Some((delta, id, route_index, position));
            }
            a = node;
        }
    }
    let (_, _, route_index, position) = best.expect("exact fleet has enough customers to split");
    let route = &mut routes[route_index];
    let node = route[position];
    for index in position..route.len() - 1 {
        work.other()?;
        route[index] = route[index + 1];
    }
    route.pop();
    singleton(routes, node, work)
}

fn finish_routes(
    instance: &Instance,
    fleet: Fleet,
    ordered: &[Key],
    routes: &mut Vec<Vec<usize>>,
    work: &mut Work<'_>,
) -> PackingResult<()> {
    let required = match fleet {
        Fleet::AtMost(_) => 0,
        Fleet::Exactly(limit) => limit,
    };
    for &key in ordered {
        work.other()?;
        if instance.demand[key.node] != 0 {
            continue;
        }
        if routes.len() < required.max(1) {
            singleton(routes, key.node, work)?;
        } else {
            insert_zero(instance, routes, key.node, work)?;
        }
    }
    while routes.len() < required {
        work.poll()?;
        split(instance, routes, work)?;
    }
    Ok(())
}

fn reconstruct(
    instance: &Instance,
    routes: Vec<Vec<usize>>,
    work: &mut Work<'_>,
) -> PackingResult<Solution> {
    Solution::try_from_routes(instance.size(), routes, instance, |event| match event {
        RebuildWork::Reserve(bytes) => {
            work.poll()?;
            work.admit(bytes)
        }
        RebuildWork::Poll => work.poll(),
        RebuildWork::Step => work.other(),
    })
    .map_err(|error| match error {
        RebuildError::Control(halt) => halt,
        RebuildError::Allocation => Halt::Allocation,
        RebuildError::Size => Halt::Resource,
    })
}

pub(crate) fn construct(
    instance: &Instance,
    fleet: Fleet,
    seed: u64,
    stop: &mut dyn FnMut() -> bool,
) -> (Option<Solution>, PackingStats) {
    construct_with_limits(instance, fleet, seed, stop, LIMITS)
}

fn construct_with_limits(
    instance: &Instance,
    fleet: Fleet,
    seed: u64,
    stop: &mut dyn FnMut() -> bool,
    limits: Limits,
) -> (Option<Solution>, PackingStats) {
    let mut work = Work::new(limits, stop);
    let result = construct_inner(instance, fleet, seed, &mut work);
    work.stats.retry_seed = (work.stats.passes == 2).then_some(seed ^ RETRY_TAG);
    work.stats.candidate_cost = result.as_ref().ok().map(|s| s.f);
    work.stats.outcome = match &result {
        Ok(_) => "success",
        Err(Halt::Miss) => "miss",
        Err(Halt::Resource) => "resource_limit",
        Err(Halt::Allocation) => "allocation_failure",
        Err(Halt::Interrupted) => "interrupted",
    };
    (result.ok(), work.stats)
}

fn construct_inner(
    instance: &Instance,
    fleet: Fleet,
    seed: u64,
    work: &mut Work<'_>,
) -> PackingResult<Solution> {
    work.poll()?;
    let customers = instance.size() - 1;
    let requested = fleet_limit(fleet);
    if (customers > 0 && requested == 0)
        || (matches!(fleet, Fleet::Exactly(_)) && requested > customers)
    {
        return Err(Halt::Miss);
    }
    let limit = requested.min(customers);
    let mut scratch = Scratch::new(instance, limit, work)?;
    for pass in 0..2 {
        work.poll()?;
        work.stats.passes += 1;
        let retry = (pass == 1).then(|| ConstructionRng(seed ^ RETRY_TAG));
        let (mut routes, complete) = scratch.pass(instance, limit, retry, work)?;
        work.poll()?;
        if complete {
            finish_routes(instance, fleet, &scratch.ordered, &mut routes, work)?;
            return reconstruct(instance, routes, work);
        }
        for route in routes.drain(..) {
            work.other()?;
            work.release(route);
        }
        work.release(routes);
    }
    Err(Halt::Miss)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checker::{check_external_routes, check_routes, Cost},
        instance::CoordinateStorage,
    };
    use std::{cell::Cell, path::Path};

    fn model(capacity: i64, demand: &[i64]) -> Instance {
        let dimension = demand.len() + 1;
        let matrix = (0..dimension)
            .map(|a| (0..dimension).map(|b| u64::from(a != b)).collect())
            .collect();
        let all_demands = std::iter::once(0).chain(demand.iter().copied()).collect();
        Instance::from_matrix(capacity, all_demands, matrix, 0).unwrap()
    }

    fn external(instance: &Instance, solution: &Solution) -> Vec<Vec<i64>> {
        solution
            .routes
            .iter()
            .map(|route| {
                route
                    .iter()
                    .map(|&node| instance.external_id(node).unwrap())
                    .collect()
            })
            .collect()
    }

    fn checked(instance: &Instance, fleet: Fleet) -> Solution {
        let (solution, stats) = construct(instance, fleet, 31_001, &mut || false);
        assert_eq!(stats.outcome, "success");
        let solution = solution.unwrap();
        let verified = check_routes(instance, &solution.routes, fleet, None).unwrap();
        assert_eq!(verified.cost.as_f64(), solution.f);
        assert!(solution.modified.iter().all(|&dirty| dirty));
        assert!(solution.node_modified.iter().all(|&dirty| dirty));
        solution
    }

    #[test]
    fn fleet_edges_and_deferred_zeros() {
        let instance = model(10, &[4, 3, 2]);
        assert_eq!(checked(&instance, Fleet::AtMost(3)).routes, [[1, 2, 3]]);
        assert_eq!(
            checked(&instance, Fleet::Exactly(3)).routes,
            [[3], [1], [2]]
        );

        let instance = model(10, &[4, 3, 2, 0]);
        assert_eq!(
            checked(&instance, Fleet::Exactly(3)).routes,
            [vec![2, 3], vec![4], vec![1]]
        );
        assert_eq!(checked(&instance, Fleet::AtMost(3)).routes, [[4, 1, 2, 3]]);

        let all_zero = model(10, &[0, 0, 0]);
        assert_eq!(checked(&all_zero, Fleet::AtMost(3)).routes, [[3, 2, 1]]);
        assert_eq!(
            checked(&all_zero, Fleet::Exactly(3)).routes,
            [[1], [2], [3]]
        );
        for demand in [0, 10] {
            let singleton = model(10, &[demand]);
            assert_eq!(checked(&singleton, Fleet::Exactly(1)).routes, [[1]]);
            assert_eq!(checked(&singleton, Fleet::AtMost(usize::MAX)).routes, [[1]]);
        }
        let empty = model(10, &[]);
        assert!(checked(&empty, Fleet::AtMost(3)).routes.is_empty());
        assert!(checked(&empty, Fleet::AtMost(0)).routes.is_empty());
        assert!(checked(&empty, Fleet::Exactly(0)).routes.is_empty());
        for (model, fleet, passes) in [
            (model(10, &[6, 6, 6]), Fleet::AtMost(2), 2),
            (model(10, &[11]), Fleet::AtMost(2), 0),
            (model(10, &[7, 7, 7]), Fleet::AtMost(2), 0),
            (model(10, &[0]), Fleet::AtMost(0), 0),
            (model(10, &[0]), Fleet::Exactly(0), 0),
            (model(10, &[4, 3, 2]), Fleet::Exactly(4), 0),
            (empty, Fleet::Exactly(1), 0),
        ] {
            let (solution, stats) = construct(&model, fleet, 31_001, &mut || false);
            assert!(solution.is_none());
            assert_eq!(stats.outcome, "miss");
            assert_eq!(stats.passes, passes);
        }
    }

    #[test]
    fn discovery_order_respects_external_ids_and_distance_storage() {
        const HEADER: &str = "NAME : sparse\nDIMENSION : 5\nCAPACITY : 10";
        const DEMANDS: &str = "DEMAND_SECTION
900000000000 0
350000000000 5
30 2
10 5
20 3
DEPOT_SECTION
900000000000
-1
EOF";
        let coordinate = format!(
            "{HEADER}\nEDGE_WEIGHT_TYPE : EUC_2D\nNODE_COORD_SECTION\n\
             900000000000 4 4\n350000000000 0 1\n30 -1 0\n10 0 0\n20 1 0\n{DEMANDS}"
        );
        let matrix = format!(
            "{HEADER}\nEDGE_WEIGHT_TYPE : EXPLICIT\nEDGE_WEIGHT_FORMAT : FULL_MATRIX\nEDGE_WEIGHT_SECTION\n\
             0 1 1 1 9\n1 0 2 1 5\n1 2 0 1 6\n1 1 1 0 4\n9 5 6 4 0\n{DEMANDS}"
        );
        let instances = [
            Instance::parse_with_storage(&coordinate, true, 0, CoordinateStorage::Dense).unwrap(),
            Instance::parse_with_storage(&coordinate, true, 0, CoordinateStorage::OnDemand)
                .unwrap(),
            Instance::parse(&matrix, true, 0).unwrap(),
        ];
        assert!(!instances[0].uses_on_demand_distances());
        assert!(instances[1].uses_on_demand_distances());
        let fleet = Fleet::Exactly(2);
        for instance in instances {
            assert_eq!(instance.external_id(0), Some(900_000_000_000));
            let solution = checked(&instance, fleet);
            let routes = external(&instance, &solution);
            assert_eq!(routes, [vec![10, 20, 30], vec![350_000_000_000]]);
            assert_eq!(
                check_external_routes(&instance, &routes, fleet, None)
                    .unwrap()
                    .loads,
                [10, 5]
            );
        }
    }

    #[test]
    fn scaling_clamping_and_caps() {
        let big = 2_000_000_000_000_000_000;
        let instance = model(big * 3, &[big, big, big, big]);
        let solution = checked(&instance, Fleet::Exactly(2));
        assert_eq!([solution.load(0), solution.load(1)], [big * 3, big]);
        checked(&model(i64::MAX, &[4, 3, 2]), Fleet::AtMost(1));

        let coprime = model(800_000_000, &[400_000_001, 399_999_999, 100_000_007]);
        let (solution, stats) = construct(&coprime, Fleet::AtMost(2), 31_001, &mut || false);
        assert!(solution.is_none());
        assert_eq!(stats.outcome, "resource_limit");
        assert_eq!(stats.transitions, 0);
        assert_eq!(stats.passes, 1);
        assert!(stats.peak_bytes < 1024);

        let input = model(10, &[4, 3, 2, 2]);
        for limits in [
            Limits {
                states: 2,
                ..LIMITS
            },
            Limits {
                bytes: 32,
                ..LIMITS
            },
            Limits {
                transitions: 1,
                ..LIMITS
            },
            Limits {
                other_work: 5,
                ..LIMITS
            },
        ] {
            let (solution, stats) =
                construct_with_limits(&input, Fleet::Exactly(2), 31_001, &mut || false, limits);
            assert!(solution.is_none());
            assert_eq!(stats.outcome, "resource_limit");
            assert!(stats.transitions <= limits.transitions);
            assert!(stats.other_work <= limits.other_work);
            assert!(stats.peak_bytes <= limits.bytes);
            assert!(stats.passes <= 1);
        }

        let impossible = model(10, &[6, 6, 7]);
        let (solution, stats) = construct_with_limits(
            &impossible,
            Fleet::AtMost(2),
            31_001,
            &mut || false,
            Limits {
                transitions: 3,
                ..LIMITS
            },
        );
        assert!(solution.is_none());
        assert_eq!(
            (stats.outcome, stats.passes, stats.transitions),
            ("resource_limit", 2, 3)
        );

        let mut stop = || false;
        let mut work = Work::new(
            Limits {
                bytes: usize::MAX,
                ..LIMITS
            },
            &mut stop,
        );
        let mut buffer = Vec::<u8>::new();
        assert_eq!(work.reserve(&mut buffer, usize::MAX), Err(Halt::Allocation));
        assert!(buffer.is_empty());
    }

    #[test]
    fn cancellation_at_every_poll_discards_the_candidate() {
        let mut demand = vec![1; 130];
        demand.extend([0, 0]);
        let instance = model(62, &demand);
        let fleet = Fleet::Exactly(10);
        let calls = Cell::new(0);
        let (some, stats) = construct(&instance, fleet, 31_001, &mut || {
            calls.set(calls.get() + 1);
            false
        });
        assert!(some.is_some());
        assert!(stats.transitions > 256);
        assert!(calls.get() > 70);
        for cut in 1..=calls.get() {
            let mut seen = 0;
            let (solution, stats) = construct(&instance, fleet, 31_001, &mut || {
                seen += 1;
                // Deliver a single interrupt so a retry cannot accidentally hide it.
                seen == cut
            });
            assert!(solution.is_none(), "poll {cut}");
            assert_eq!(stats.outcome, "interrupted", "poll {cut}");
            assert_eq!(seen, cut, "poll {cut}");
            assert!(stats.passes <= 1);
        }
    }

    #[test]
    fn combined_work_polls_after_at_most_256_operations() {
        let calls = Cell::new(0);
        let mut stop = || {
            calls.set(calls.get() + 1);
            false
        };
        let mut work = Work::new(LIMITS, &mut stop);
        for index in 0..1024 {
            work.step(index % 2 == 0).unwrap();
            assert_eq!(calls.get(), index / 256 + 1);
        }
    }

    #[test]
    fn cancelling_a_retry_does_not_start_another_pass() {
        let instance = model(10, &[6, 6, 6]);
        let calls = Cell::new(0);
        let (_, complete) = construct(&instance, Fleet::AtMost(2), 31_001, &mut || {
            calls.set(calls.get() + 1);
            false
        });
        assert_eq!((complete.outcome, complete.passes), ("miss", 2));

        let mut seen = 0;
        let (solution, stats) = construct(&instance, Fleet::AtMost(2), 31_001, &mut || {
            seen += 1;
            seen == calls.get()
        });
        assert!(solution.is_none());
        assert_eq!((stats.outcome, stats.passes), ("interrupted", 2));
        assert_eq!(seen, calls.get());
    }

    fn oracle(demands: &[i64], capacity: i64, limit: usize) -> bool {
        fn place(demands: &[i64], remaining: &mut [i64]) -> bool {
            let Some((&demand, tail)) = demands.split_first() else {
                return true;
            };
            let mut tried = Vec::new();
            for index in 0..remaining.len() {
                let room = remaining[index];
                if room < demand || tried.contains(&room) {
                    continue;
                }
                tried.push(room);
                remaining[index] -= demand;
                if place(tail, remaining) {
                    return true;
                }
                remaining[index] = room;
            }
            false
        }

        assert!(demands.len() <= 10);
        let mut sorted = demands.to_vec();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        place(&sorted, &mut vec![capacity; limit])
    }

    #[test]
    fn compare_small_packings_with_exact_oracle() {
        let mut feasible = 0;
        let mut heuristic_misses = 0;
        let mut rng = ConstructionRng(29_533);
        let patterns = (0..4_096).map(|mask| {
            let demands = (0..6)
                .map(|index| ((mask >> (index * 2)) & 3) as i64)
                .collect::<Vec<_>>();
            (demands, 5)
        });
        let generated = (0..256).map(|_| {
            let demands = (0..10)
                .map(|_| (rng.next() % 11) as i64)
                .collect::<Vec<_>>();
            (demands, 15)
        });
        let tight = std::iter::once((vec![3, 8, 11, 4, 2, 12, 9, 3, 5, 11], 17));
        for (demands, capacity) in patterns.chain(generated).chain(tight) {
            let instance = model(capacity, &demands);
            for limit in 1..=5 {
                let can_pack = oracle(&demands, capacity, limit);
                feasible += usize::from(can_pack);
                for fleet in [Fleet::AtMost(limit), Fleet::Exactly(limit)] {
                    let (solution, stats) = construct(&instance, fleet, 31_001, &mut || false);
                    if let Some(solution) = solution {
                        assert!(can_pack, "{demands:?}, {fleet:?}");
                        check_routes(&instance, &solution.routes, fleet, None).unwrap();
                    } else {
                        assert_eq!(stats.outcome, "miss");
                        heuristic_misses += usize::from(can_pack);
                    }
                }
            }
        }
        assert!(feasible > 10_000);
        assert!(heuristic_misses > 0);
        eprintln!("oracle checked {feasible} feasible fleet limits and observed {heuristic_misses} heuristic misses across both policies");
    }

    #[test]
    fn subset_fill_agrees_with_exhaustive_subsets_for_every_anchor() {
        let patterns = [[1, 2, 2, 5, 5, 8], [2, 2, 4, 6, 6, 8], [1, 1, 1, 1, 1, 1]];
        for demands in patterns {
            let instance = model(20, &demands);
            for anchor in 1..instance.size() {
                let order: Vec<_> = (1..instance.size())
                    .filter(|&node| node != anchor)
                    .map(|node| Key {
                        node,
                        id: instance.external_id(node).unwrap(),
                        distance: instance.dist(anchor, node),
                    })
                    .collect();
                for capacity in instance.demand[anchor]..=instance.capacity {
                    let target = (capacity - instance.demand[anchor]) as usize;
                    let mut stop = || false;
                    let mut work = Work::new(LIMITS, &mut stop);
                    let mut subsets = Subsets::default();
                    subsets.reset(target + 1, &mut work).unwrap();
                    subsets
                        .fill(&instance, &order, target, 1, &mut work)
                        .unwrap();
                    let expected = (0..1 << order.len())
                        .map(|mask| {
                            order
                                .iter()
                                .enumerate()
                                .filter(|(bit, _)| mask & (1 << bit) != 0)
                                .map(|(_, key)| instance.demand[key.node])
                                .sum::<i64>()
                        })
                        .filter(|&sum| sum <= target as i64)
                        .max()
                        .unwrap();
                    let route = subsets.route(anchor, &mut work).unwrap();
                    let mut unique = route.clone();
                    unique.sort_unstable();
                    unique.dedup();
                    assert_eq!(unique.len(), route.len(), "{route:?}");
                    assert_eq!(route[0], anchor);
                    let filled = route[1..]
                        .iter()
                        .map(|&node| instance.demand[node])
                        .sum::<i64>();
                    assert_eq!(
                        filled, expected,
                        "{demands:?}, anchor {anchor}, room {target}"
                    );
                }
            }
        }
    }

    /// Run with cargo test --release --locked --lib forced_public_x -- --ignored --nocapture.
    /// Read the PACKING_X lines as JSON objects after removing the prefix.
    #[test]
    #[ignore = "release-mode sweep of the public X development corpus"]
    fn forced_public_x() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("benchmarks/public");
        let manifest = include_str!("../../benchmarks/public/manifest.csv");
        let fixtures = [
            ("X-n101-k25", 37_747, 1),
            ("X-n469-k138", 253_996, 2),
            ("X-n586-k159", 210_051, 2),
            ("X-n819-k171", 189_252, 2),
        ];
        let mut pass_counts = [[0usize; 3]; 2];
        for row in manifest.lines().skip(1) {
            let columns: Vec<_> = row.split(',').collect();
            if columns[1] != "X" {
                continue;
            }
            let name = columns[0];
            let k = name.rsplit_once("-k").unwrap().1.parse::<usize>().unwrap();
            let instance = Instance::read(root.join(columns[5]), true, 0).unwrap();
            for (index, fleet) in [Fleet::AtMost(k), Fleet::Exactly(k)]
                .into_iter()
                .enumerate()
            {
                let (solution, stats) = construct(&instance, fleet, 31_001, &mut || false);
                let solution = solution.unwrap_or_else(|| panic!("{name} {fleet:?}: {stats:?}"));
                let routes = external(&instance, &solution);
                let checked = check_external_routes(&instance, &routes, fleet, None).unwrap();
                assert_eq!(stats.outcome, "success");
                assert_eq!(checked.cost.as_f64(), solution.f);
                let fixture = fixtures.iter().find(|(fixture, _, _)| *fixture == name);
                let expected_passes = fixture.map_or(1, |&(_, _, passes)| passes);
                assert_eq!(stats.passes, expected_passes, "{name} {fleet:?}");
                if let Some(&(_, cost, _)) = fixture {
                    assert_eq!(checked.cost, Cost::Integer(cost), "{name} {fleet:?}");
                }
                pass_counts[index][stats.passes] += 1;
                let policy = if index == 0 { "at_most" } else { "exactly" };
                println!(
                    r#"PACKING_X {{"instance":"{name}","fleet":"{policy}","limit":{k},"passes":{},"cost":{},"transitions":{},"other_work":{},"peak_bytes":{},"routes":{:?}}}"#,
                    stats.passes,
                    checked.cost,
                    stats.transitions,
                    stats.other_work,
                    stats.peak_bytes,
                    routes
                );
            }
        }
        assert_eq!(pass_counts, [[0, 97, 3]; 2]);
    }
}
