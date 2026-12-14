//! Route-ordered storage plus indexed links. Each active route has a unique
//! depot handle; all such handles map to instance index zero.
use std::mem::size_of;

use crate::{instance::Instance, repair_flags};

const DETACHED: usize = usize::MAX;

pub(crate) enum RebuildWork {
    /// Admit the total size of the new buffers before any are allocated.
    Reserve(usize),
    /// Check cancellation at an allocation or reconstruction boundary.
    Poll,
    /// Charge one bounded unit of reconstruction work.
    Step,
}

#[derive(Debug)]
pub(crate) enum RebuildError<E> {
    Control(E),
    Allocation,
    Size,
}

fn rebuild_buffer<T, E>(
    capacity: usize,
    checkpoint: &mut impl FnMut(RebuildWork) -> Result<(), RebuildError<E>>,
) -> Result<Vec<T>, RebuildError<E>> {
    checkpoint(RebuildWork::Poll)?;
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(capacity)
        .map_err(|_| RebuildError::Allocation)?;
    Ok(buffer)
}

#[derive(Clone, Debug)]
pub struct Solution {
    dimension: usize,
    pub routes: Vec<Vec<usize>>,
    pub modified: Vec<bool>,
    pub node_modified: Vec<bool>,
    pub f: f64,
    next_node: Vec<usize>,
    prev_node: Vec<usize>,
    owner: Vec<usize>,
    prefix: Vec<i64>,
    positions: Option<Vec<usize>>,
    loads: Vec<i64>,
    costs: Vec<f64>,
}

impl Solution {
    pub fn new(dimension: usize, route_count: usize) -> Self {
        let mut state = Self {
            dimension,
            routes: Vec::new(),
            modified: Vec::new(),
            node_modified: vec![false; dimension],
            f: 0.0,
            next_node: vec![DETACHED; dimension],
            prev_node: vec![DETACHED; dimension],
            owner: vec![DETACHED; dimension],
            prefix: vec![0; dimension],
            positions: None,
            loads: Vec::new(),
            costs: Vec::new(),
        };
        for _ in 0..route_count {
            state.add_route();
        }
        state
    }

    pub fn from_routes(dimension: usize, routes: Vec<Vec<usize>>, i: &Instance) -> Self {
        let mut state = Self::new(dimension, routes.len());
        state.routes = routes;
        state.rebuild(i);
        state
    }

    /// Rebuild a cold start with all nodes and routes marked dirty, accounting for
    /// the buffers and allowing the caller to stop during allocation or rebuild.
    pub(crate) fn try_from_routes<E>(
        dimension: usize,
        routes: Vec<Vec<usize>>,
        instance: &Instance,
        mut work: impl FnMut(RebuildWork) -> Result<(), E>,
    ) -> Result<Self, RebuildError<E>> {
        let mut checkpoint = |event| work(event).map_err(RebuildError::Control);
        let route_count = routes.len();
        let node_count = dimension
            .checked_add(route_count)
            .ok_or(RebuildError::Size)?;
        let node_bytes = 3 * size_of::<usize>() + size_of::<i64>() + size_of::<bool>();
        let route_bytes = size_of::<i64>() + size_of::<f64>() + size_of::<bool>();
        let total_bytes = node_count
            .checked_mul(node_bytes)
            .and_then(|nodes| nodes.checked_add(route_count.checked_mul(route_bytes)?))
            .ok_or(RebuildError::Size)?;
        checkpoint(RebuildWork::Reserve(total_bytes))?;

        let mut state = Self {
            dimension,
            routes,
            modified: rebuild_buffer(route_count, &mut checkpoint)?,
            node_modified: rebuild_buffer(node_count, &mut checkpoint)?,
            f: 0.0,
            next_node: rebuild_buffer(node_count, &mut checkpoint)?,
            prev_node: rebuild_buffer(node_count, &mut checkpoint)?,
            owner: rebuild_buffer(node_count, &mut checkpoint)?,
            prefix: rebuild_buffer(node_count, &mut checkpoint)?,
            positions: None,
            loads: rebuild_buffer(route_count, &mut checkpoint)?,
            costs: rebuild_buffer(route_count, &mut checkpoint)?,
        };
        for _ in 0..node_count {
            checkpoint(RebuildWork::Step)?;
            state.node_modified.push(true);
            state.next_node.push(DETACHED);
            state.prev_node.push(DETACHED);
            state.owner.push(DETACHED);
            state.prefix.push(0);
        }
        for (route, nodes) in state.routes.iter().enumerate() {
            checkpoint(RebuildWork::Step)?;
            crate::repair_count!(link_rebuilds);
            crate::repair_count!(nodes_relinked, nodes.len() + 1);
            let depot = state.depot(route);
            let mut previous = depot;
            let mut load = 0;
            state.owner[depot] = route;
            for &node in nodes {
                checkpoint(RebuildWork::Step)?;
                debug_assert!(node > 0 && node < dimension);
                state.owner[node] = route;
                state.prev_node[node] = previous;
                state.next_node[previous] = node;
                load += instance.demand[node];
                state.prefix[node] = load;
                previous = node;
            }
            state.prev_node[depot] = previous;
            state.next_node[previous] = depot;
            state.loads.push(load);
            state.modified.push(true);

            let mut last = 0;
            let mut cost = 0.0;
            for &node in nodes {
                checkpoint(RebuildWork::Step)?;
                cost += instance.dist(last, node);
                last = node;
            }
            checkpoint(RebuildWork::Step)?;
            cost += instance.dist(last, 0);
            state.costs.push(cost);
            state.f += cost;
        }
        checkpoint(RebuildWork::Poll)?;
        Ok(state)
    }

    pub fn next(&self, node: usize) -> usize {
        self.next_node[node]
    }
    pub fn prev(&self, node: usize) -> usize {
        self.prev_node[node]
    }
    pub fn depot(&self, r: usize) -> usize {
        self.dimension + r
    }
    pub fn id(&self, node: usize) -> usize {
        if node < self.dimension {
            node
        } else {
            0
        }
    }
    pub fn route_of(&self, node: usize) -> usize {
        self.owner[node]
    }
    pub fn load(&self, route: usize) -> i64 {
        self.loads[route]
    }
    pub fn route_cost(&self, route: usize) -> f64 {
        self.costs[route]
    }
    #[cfg(feature = "repair-profile")]
    pub(crate) fn restore_costs(&mut self, objective: f64, costs: Vec<f64>) {
        self.f = objective;
        self.costs = costs;
    }
    pub fn accumulated_demand(&self, node: usize) -> i64 {
        self.prefix[node]
    }

    pub fn add_route(&mut self) -> usize {
        let route = self.routes.len();
        let depot = self.depot(route);
        self.routes.push(Vec::new());
        self.modified.push(true);
        self.loads.push(0);
        self.costs.push(0.0);
        self.next_node.push(depot);
        self.prev_node.push(depot);
        self.owner.push(route);
        self.node_modified.push(false);
        self.prefix.push(0);
        route
    }

    fn set_links(&mut self, r: usize, i: &Instance) {
        crate::repair_count!(link_rebuilds);
        crate::repair_count!(nodes_relinked, self.routes[r].len() + 1);
        let depot = self.depot(r);
        let mut prev = depot;
        let mut load = 0;
        self.owner[depot] = r;
        self.prefix[depot] = 0;
        for &node in &self.routes[r] {
            debug_assert!(node > 0 && node < self.dimension);
            self.owner[node] = r;
            self.prev_node[node] = prev;
            self.next_node[prev] = node;
            load += i.demand[node];
            self.prefix[node] = load;
            prev = node;
        }
        self.prev_node[depot] = prev;
        self.next_node[prev] = depot;
        self.loads[r] = load;
        self.update_positions(r, 0);
    }

    fn update_positions(&mut self, route: usize, start: usize) {
        if let Some(positions) = &mut self.positions {
            for (offset, &node) in self.routes[route][start..].iter().enumerate() {
                positions[node] = start + offset;
            }
        }
    }

    #[cfg(all(test, feature = "repair-experiments"))]
    pub(crate) fn assert_positions(&self) {
        if let Some(index) = &self.positions {
            for (node, &position) in index.iter().enumerate() {
                let owner = self.route_of(node);
                if owner == DETACHED {
                    assert_eq!(position, DETACHED);
                } else {
                    assert_eq!(self.routes[owner][position], node);
                }
            }
        }
    }

    fn customer_position(&mut self, route: usize, node: usize) -> usize {
        if repair_flags::enabled(15) && repair_flags::in_repair() {
            let positions = self.positions.get_or_insert_with(|| {
                crate::repair_count!(observed_allocations);
                let mut positions = vec![DETACHED; self.dimension];
                for nodes in &self.routes {
                    for (offset, &customer) in nodes.iter().enumerate() {
                        positions[customer] = offset;
                    }
                }
                positions
            });
            let position = positions[node];
            debug_assert_eq!(self.routes[route].get(position), Some(&node));
            position
        } else {
            self.routes[route]
                .iter()
                .position(|&customer| customer == node)
                .expect("attached customer")
        }
    }

    fn after_position(&mut self, route: usize, after: usize) -> usize {
        if after == self.depot(route) {
            0
        } else {
            self.customer_position(route, after) + 1
        }
    }

    fn set_links_after_edit(&mut self, route: usize, position: usize, i: &Instance, suffix: bool) {
        if suffix {
            self.set_links_suffix(route, position, i);
        } else {
            self.set_links(route, i);
        }
    }

    fn set_links_suffix(&mut self, route: usize, position: usize, i: &Instance) {
        crate::repair_count!(link_rebuilds);
        crate::repair_count!(
            nodes_relinked,
            self.routes[route].len() - position + 1 + usize::from(position != 0)
        );
        let depot = self.depot(route);
        let mut prev = if position == 0 {
            depot
        } else {
            self.routes[route][position - 1]
        };
        let mut load = self.prefix[prev];
        for &node in &self.routes[route][position..] {
            self.owner[node] = route;
            self.prev_node[node] = prev;
            self.next_node[prev] = node;
            load += i.demand[node];
            self.prefix[node] = load;
            prev = node;
        }
        self.prev_node[depot] = prev;
        self.next_node[prev] = depot;
        self.loads[route] = load;
        self.update_positions(route, position);
    }

    pub fn rebuild(&mut self, i: &Instance) {
        self.owner.fill(DETACHED);
        self.prev_node.fill(DETACHED);
        self.next_node.fill(DETACHED);
        self.prefix.fill(0);
        if let Some(positions) = &mut self.positions {
            positions.fill(DETACHED);
        }
        self.f = 0.0;
        for r in 0..self.routes.len() {
            self.set_links(r, i);
            let mut last = 0;
            let mut cost = 0.0;
            for &node in &self.routes[r] {
                cost += i.dist(last, node);
                last = node;
            }
            cost += i.dist(last, 0);
            self.costs[r] = cost;
            self.f += cost;
        }
    }

    pub fn remove(&mut self, node: usize, i: &Instance) -> f64 {
        debug_assert!(node > 0 && node < self.dimension);
        let r = self.route_of(node);
        let prev = self.prev(node);
        let next = self.next(node);
        let delta = i.dist(self.id(prev), self.id(next))
            - i.dist(node, self.id(prev))
            - i.dist(node, self.id(next));
        let pos = self.customer_position(r, node);
        let suffix = repair_flags::enabled(17) && repair_flags::in_repair();
        if suffix && pos + 1 == self.routes[r].len() {
            self.routes[r].pop();
        } else {
            self.routes[r].remove(pos);
        }
        self.modified[r] = true;
        for handle in [node, prev, next] {
            self.node_modified[handle] = true;
        }
        self.owner[node] = DETACHED;
        self.prev_node[node] = DETACHED;
        self.next_node[node] = DETACHED;
        self.prefix[node] = 0;
        if let Some(positions) = &mut self.positions {
            positions[node] = DETACHED;
        }
        self.set_links_after_edit(r, pos, i, suffix);
        self.costs[r] += delta;
        self.f += delta;
        delta
    }

    pub fn insert_after(&mut self, node: usize, after: usize, i: &Instance) -> f64 {
        debug_assert!(node > 0 && node < self.dimension && self.owner[node] == DETACHED);
        let r = self.route_of(after);
        let next = self.next(after);
        let prev = self.prev(after);
        let delta = -i.dist(self.id(after), self.id(next))
            + i.dist(node, self.id(after))
            + i.dist(node, self.id(next));
        let pos = self.after_position(r, after);
        let suffix = repair_flags::enabled(17) && repair_flags::in_repair();
        if suffix && pos == self.routes[r].len() {
            self.routes[r].push(node);
        } else {
            self.routes[r].insert(pos, node);
        }
        crate::repair_count!(shifted_customers);
        self.modified[r] = true;
        // Match the three flags touched by Route.addAfter in the Java reference.
        for handle in [node, next, prev] {
            self.node_modified[handle] = true;
        }
        self.set_links_after_edit(r, pos, i, suffix);
        self.costs[r] += delta;
        self.f += delta;
        delta
    }

    /// Apply a bounded ordinary Cross without relinking either route between shifts.
    pub(crate) fn cross_tails(&mut self, a: usize, b: usize, i: &Instance) -> bool {
        let ra = self.route_of(a);
        let rb = self.route_of(b);
        // A move is atomic with respect to repair's stop checks. Leave larger transfers
        // on the reference path and bound the work of this experimental implementation.
        if ra == rb || self.routes[ra].len() + self.routes[rb].len() > 256 {
            return false;
        }
        let cut_a = self.after_position(ra, a);
        let cut_b = self.after_position(rb, b);
        let tail_a = &self.routes[ra][cut_a..];
        let tail_b = &self.routes[rb][cut_b..];
        let moved = tail_a.len() + tail_b.len();
        if !(2..=128).contains(&moved) {
            return false;
        }

        let depot_a = self.depot(ra);
        let depot_b = self.depot(rb);
        let b_next = self.next(b);
        let b_prev = self.prev(b);
        let a_prev_after_removal = if a == depot_a { depot_a } else { self.prev(a) };
        let last_a = tail_a.last().copied().unwrap_or(b);
        let dimension = self.dimension;
        let id = |node| if node < dimension { node } else { 0 };
        let dist = |x, y| i.dist(id(x), id(y));

        // The reference removes each outgoing node from just after the cut, then inserts
        // it after the previous transfer. Reproduce those exact per-shift FP operations
        // and the flags of intermediate neighbors before modifying either route vector.
        for (source, destination, source_anchor, source_depot, tail, mut after, mut prev, next) in [
            (ra, rb, a, depot_a, tail_a, b, b_prev, b_next),
            (
                rb,
                ra,
                last_a,
                depot_b,
                tail_b,
                a,
                a_prev_after_removal,
                depot_a,
            ),
        ] {
            for (offset, &node) in tail.iter().enumerate() {
                let successor = tail.get(offset + 1).copied().unwrap_or(source_depot);
                let remove = dist(source_anchor, successor)
                    - dist(node, source_anchor)
                    - dist(node, successor);
                let insert = -dist(after, next) + dist(node, after) + dist(node, next);
                self.costs[source] += remove;
                self.f += remove;
                self.costs[destination] += insert;
                self.f += insert;
                for handle in [node, source_anchor, successor, next, prev] {
                    self.node_modified[handle] = true;
                }
                prev = after;
                after = node;
            }
        }

        let (left, right) = self.routes.split_at_mut(ra.max(rb));
        let (route_a, route_b) = if ra < rb {
            (&mut left[ra], &mut right[0])
        } else {
            (&mut right[0], &mut left[rb])
        };
        if cut_a < route_a.len() {
            crate::repair_count!(observed_allocations);
        }
        let outgoing = route_a.split_off(cut_a);
        route_a.extend(route_b.drain(cut_b..));
        route_b.extend(outgoing);
        self.modified[ra] = true;
        self.modified[rb] = true;
        self.set_links(ra, i);
        self.set_links(rb, i);
        crate::repair_count!(shifted_customers, moved);
        true
    }

    pub(crate) fn update_route_order(
        &mut self,
        r: usize,
        order: Vec<usize>,
        delta: f64,
        i: &Instance,
    ) {
        self.routes[r] = order;
        self.set_links(r, i);
        self.modified[r] = true;
        self.costs[r] += delta;
        self.f += delta;
    }

    pub fn invert_route(&mut self, r: usize, i: &Instance) {
        self.routes[r].reverse();
        self.set_links(r, i);
        // The native search admits symmetric instances only.
    }

    pub fn remove_empty(&mut self, i: &Instance) {
        let mut r = 0;
        let mut changed = false;
        while r < self.routes.len() {
            if self.routes[r].is_empty() {
                let old_last = self.routes.len() - 1;
                self.routes.swap_remove(r);
                self.modified.swap_remove(r);
                self.loads.swap_remove(r);
                self.costs.swap_remove(r);
                let depot = self.depot(r);
                self.node_modified.swap_remove(depot);
                self.prev_node.pop();
                self.next_node.pop();
                self.owner.pop();
                self.prefix.pop();
                changed = true;
                debug_assert_eq!(old_last, self.routes.len());
            } else {
                r += 1;
            }
        }
        if changed {
            // Moving a route changes its depot handle. Preserve incremental floating costs.
            for route in 0..self.routes.len() {
                self.set_links(route, i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(rounded: bool) -> Instance {
        Instance::from_euclidean(
            10,
            vec![0, 1, 2, 3, 4, 5],
            vec![
                (0.0, 0.0),
                (1.0, 4.0),
                (-2.0, 4.0),
                (3.0, -8.0),
                (4.0, 7.0),
                (1.0, 11.0),
            ],
            rounded,
            5,
        )
        .unwrap()
    }

    #[test]
    fn fallible_rebuild_matches_ordinary_dirty_state() {
        for rounded in [false, true] {
            let instance = model(rounded);
            for routes in [vec![], vec![vec![3, 1], vec![], vec![2, 4]]] {
                let mut ordinary =
                    Solution::from_routes(instance.size(), routes.clone(), &instance);
                ordinary.modified.fill(true);
                ordinary.node_modified.fill(true);
                let mut reserved = None;
                let rebuilt =
                    Solution::try_from_routes(instance.size(), routes, &instance, |event| {
                        if let RebuildWork::Reserve(bytes) = event {
                            assert!(reserved.replace(bytes).is_none());
                        }
                        Ok::<_, ()>(())
                    })
                    .unwrap();
                assert_eq!(rebuilt.dimension, ordinary.dimension);
                assert_eq!(rebuilt.routes, ordinary.routes);
                assert_eq!(rebuilt.modified, ordinary.modified);
                assert_eq!(rebuilt.node_modified, ordinary.node_modified);
                assert_eq!(rebuilt.next_node, ordinary.next_node);
                assert_eq!(rebuilt.prev_node, ordinary.prev_node);
                assert_eq!(rebuilt.owner, ordinary.owner);
                assert_eq!(rebuilt.prefix, ordinary.prefix);
                assert_eq!(rebuilt.positions, ordinary.positions);
                assert_eq!(rebuilt.loads, ordinary.loads);
                assert_eq!(rebuilt.costs, ordinary.costs);
                assert_eq!(rebuilt.f.to_bits(), ordinary.f.to_bits());
                let bytes = rebuilt.modified.capacity() * size_of::<bool>()
                    + rebuilt.node_modified.capacity() * size_of::<bool>()
                    + rebuilt.next_node.capacity() * size_of::<usize>()
                    + rebuilt.prev_node.capacity() * size_of::<usize>()
                    + rebuilt.owner.capacity() * size_of::<usize>()
                    + rebuilt.prefix.capacity() * size_of::<i64>()
                    + rebuilt.loads.capacity() * size_of::<i64>()
                    + rebuilt.costs.capacity() * size_of::<f64>();
                assert_eq!(reserved, Some(bytes));
            }
        }
    }

    #[test]
    fn fallible_rebuild_can_stop_at_each_checkpoint() {
        let instance = model(false);
        let routes = vec![vec![1, 3, 4], vec![2, 5]];
        let mut checkpoints = 0;
        Solution::try_from_routes(instance.size(), routes.clone(), &instance, |_| {
            checkpoints += 1;
            Ok::<_, ()>(())
        })
        .unwrap();

        for cancel_at in 1..=checkpoints {
            let mut visited = 0;
            let result =
                Solution::try_from_routes(instance.size(), routes.clone(), &instance, |_| {
                    visited += 1;
                    if visited == cancel_at {
                        Err(cancel_at)
                    } else {
                        Ok(())
                    }
                });
            assert!(matches!(result, Err(RebuildError::Control(at)) if at == cancel_at));
            assert_eq!(visited, cancel_at);
        }

        let overflow =
            Solution::try_from_routes(usize::MAX, routes, &instance, |_| -> Result<(), ()> {
                panic!("overflow reached a rebuild checkpoint")
            });
        assert!(matches!(overflow, Err(RebuildError::Size)));
    }
}
