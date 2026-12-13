use std::collections::HashMap;

use super::InterSearch;
use crate::{moves::Move, solution::Solution};

#[derive(Default)]
pub(super) struct InsertionPredecessors {
    // The adjacency limit is constant for a search. Clearing a destination's
    // entries on mutation also invalidates its route-length-dependent scan mode.
    by_route: Vec<HashMap<usize, Predecessors>>,
}

impl InsertionPredecessors {
    pub(super) fn invalidate(&mut self, route: usize) {
        if let Some(entries) = self.by_route.get_mut(route) {
            crate::repair_count!(insertion_cache_invalidations, entries.len());
            entries.clear();
        }
    }
}

#[derive(Clone, Copy)]
struct Predecessors {
    first: (usize, f64),
    second: (usize, f64),
}

impl Predecessors {
    fn new() -> Self {
        Self {
            first: (usize::MAX, f64::MAX),
            second: (usize::MAX, f64::MAX),
        }
    }

    fn consider(&mut self, after: usize, cost: f64) {
        if after == self.first.0 || after == self.second.0 {
            return;
        }
        if cost < self.first.1 {
            self.second = self.first;
            self.first = (after, cost);
        } else if cost < self.second.1 {
            self.second = (after, cost);
        }
    }

    fn excluding(self, removed: usize, depot: usize) -> usize {
        let selected = if self.first.0 == removed {
            self.second.0
        } else {
            self.first.0
        };
        if selected == usize::MAX {
            depot
        } else {
            selected
        }
    }
}

#[derive(Default)]
pub(super) struct ArcCosts {
    by_handle: Vec<ArcFacts>,
}

#[derive(Clone, Copy, Default)]
struct ArcFacts {
    outgoing: Option<f64>,
    removal: Option<f64>,
}

impl ArcCosts {
    pub(super) fn invalidate(&mut self, solution: &Solution, route: usize) {
        if !self.by_handle.is_empty() {
            for handle in
                std::iter::once(solution.depot(route)).chain(solution.routes[route].iter().copied())
            {
                if let Some(entry) = self.by_handle.get_mut(handle) {
                    *entry = ArcFacts::default();
                }
            }
        }
    }

    fn facts(&mut self, solution: &Solution, handle: usize) -> &mut ArcFacts {
        if self.by_handle.len() <= handle {
            self.by_handle
                .resize(solution.node_modified.len(), ArcFacts::default());
        }
        &mut self.by_handle[handle]
    }
}

impl InterSearch<'_> {
    pub(in crate::improvement) fn repair_best_insertion(
        &mut self,
        solution: &Solution,
        node: usize,
        removed: usize,
        route: usize,
    ) -> Option<usize> {
        let depot = solution.depot(route);
        let cache = self.repair_scan.as_ref().unwrap().insertions.as_ref();
        let reuse = cache.is_some();
        if let Some(previous) = cache
            .and_then(|cache| cache.by_route.get(route))
            .and_then(|entries| entries.get(&node))
        {
            crate::repair_count!(insertion_cache_hits);
            return Some(previous.excluding(removed, depot));
        }
        if reuse {
            crate::repair_count!(insertion_cache_misses);
        }
        let mut rank = Predecessors::new();
        let instance = self.instance;
        if solution.routes[route].len() >= self.limit_adj {
            for (index, &near) in instance.knn[node].iter().take(self.limit_adj).enumerate() {
                if index % 64 == 0 && (self.stop)() {
                    return None;
                }
                if near == 0 {
                    self.insertion_probe(solution, node, depot, &mut rank);
                } else if (reuse || near != removed) && solution.route_of(near) == route {
                    self.insertion_probe(solution, node, near, &mut rank);
                }
            }
        } else {
            self.insertion_probe(solution, node, depot, &mut rank);
            for (index, &after) in solution.routes[route].iter().enumerate() {
                if index % 64 == 0 && (self.stop)() {
                    return None;
                }
                if reuse || after != removed {
                    self.insertion_probe(solution, node, after, &mut rank);
                }
            }
        }
        if let Some(cache) = &mut self.repair_scan.as_mut().unwrap().insertions {
            if cache.by_route.len() <= route {
                cache
                    .by_route
                    .resize_with(solution.routes.len(), HashMap::new);
            }
            cache.by_route[route].insert(node, rank);
        }
        Some(rank.excluding(removed, depot))
    }

    fn insertion_probe(
        &mut self,
        solution: &Solution,
        node: usize,
        after: usize,
        rank: &mut Predecessors,
    ) {
        crate::repair_count!(insertion_probes);
        let a = solution.id(after);
        let b = solution.id(solution.next(after));
        let cost = self.instance.dist(a, node) + self.instance.dist(node, b)
            - self.outgoing_arc(solution, after);
        rank.consider(after, cost);
    }

    pub(super) fn outgoing_arc(&mut self, solution: &Solution, handle: usize) -> f64 {
        let instance = self.instance;
        let compute = || instance.dist(solution.id(handle), solution.id(solution.next(handle)));
        if let Some(arcs) = self
            .repair_scan
            .as_mut()
            .and_then(|scan| scan.arcs.as_mut())
        {
            *arcs
                .facts(solution, handle)
                .outgoing
                .get_or_insert_with(compute)
        } else {
            compute()
        }
    }

    fn cached_removal(&mut self, solution: &Solution, node: usize) -> f64 {
        if let Some(delta) = self
            .repair_scan
            .as_mut()
            .unwrap()
            .arcs
            .as_mut()
            .unwrap()
            .facts(solution, node)
            .removal
        {
            return delta;
        }
        let prev = solution.id(solution.prev(node));
        let next = solution.id(solution.next(node));
        let actual = solution.id(node);
        let delta = self.instance.dist(prev, next)
            - self.instance.dist(actual, prev)
            - self.outgoing_arc(solution, node);
        self.repair_scan
            .as_mut()
            .unwrap()
            .arcs
            .as_mut()
            .unwrap()
            .facts(solution, node)
            .removal = Some(delta);
        delta
    }

    fn cached_shift_cost(&mut self, solution: &Solution, a: usize, b: usize) -> f64 {
        self.cached_removal(solution, a)
            + self.instance.dist(solution.id(a), solution.id(b))
            + self
                .instance
                .dist(solution.id(a), solution.id(solution.next(b)))
            - self.outgoing_arc(solution, b)
    }

    pub(in crate::improvement) fn cached_move_cost(
        &mut self,
        solution: &Solution,
        movement: Move,
    ) -> f64 {
        let instance = self.instance;
        let d = |a, b| instance.dist(solution.id(a), solution.id(b));
        let next = |node| solution.next(node);
        let prev = |node| solution.prev(node);
        crate::repair_count!(cost_evaluations);
        match movement {
            Move::Shift { a, b } => self.cached_shift_cost(solution, a, b),
            Move::Cross { a, b } => {
                -(self.outgoing_arc(solution, a) + self.outgoing_arc(solution, b))
                    + (d(a, next(b)) + d(b, next(a)))
            }
            Move::CrossInverted { a, b } => {
                -(self.outgoing_arc(solution, a) + self.outgoing_arc(solution, b))
                    + (d(a, b) + d(next(b), next(a)))
            }
            Move::SwapStar {
                a,
                b,
                prev_a,
                prev_b,
            } => match (next(prev_a) == b, next(prev_b) == a) {
                (false, false) => {
                    self.cached_shift_cost(solution, a, prev_a)
                        + self.cached_shift_cost(solution, b, prev_b)
                }
                (true, false) => {
                    -self.outgoing_arc(solution, prev_a) - self.outgoing_arc(solution, b)
                        + d(prev_a, a)
                        + d(next(b), a)
                        - self.outgoing_arc(solution, prev_b)
                        + d(prev_b, b)
                        + d(b, next(prev_b))
                        - self.outgoing_arc(solution, prev(a))
                        - self.outgoing_arc(solution, a)
                        + d(prev(a), next(a))
                }
                (false, true) => {
                    -self.outgoing_arc(solution, prev_b) - self.outgoing_arc(solution, a)
                        + d(prev_b, b)
                        + d(next(a), b)
                        - self.outgoing_arc(solution, prev_a)
                        + d(prev_a, a)
                        + d(a, next(prev_a))
                        - self.outgoing_arc(solution, prev(b))
                        - self.outgoing_arc(solution, b)
                        + d(prev(b), next(b))
                }
                (true, true) => {
                    // SwapStar candidates always involve different routes.
                    -(d(a, prev(a))
                        + self.outgoing_arc(solution, a)
                        + d(b, prev(b))
                        + self.outgoing_arc(solution, b))
                        + (d(a, prev(b)) + d(a, next(b)) + d(b, prev(a)) + d(b, next(a)))
                }
            },
            _ => unreachable!("repair costs cache inter-route candidates"),
        }
    }
}
