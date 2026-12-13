use std::cmp::Ordering;

use super::{InterSearch, Neighborhood};
use crate::{moves::Move, solution::Solution};
mod cache;
use cache::{ArcCosts, InsertionPredecessors};

pub(super) struct RepairScan {
    skip_shift_depots: bool,
    indexed_depots: bool,
    pub(super) exact_gain: bool,
    pub(super) counted_overload: bool,
    cached_neighbors: bool,
    masked_neighbors: bool,
    pub(super) paired_cross: bool,
    route_capacity: Vec<Ordering>,
    overloads: usize,
    ordered_depots: [Vec<usize>; 2],
    neighbors: Vec<Vec<(usize, usize)>>,
    neighbor_masks: Vec<u64>,
    insertions: Option<InsertionPredecessors>,
    arcs: Option<ArcCosts>,
}

impl RepairScan {
    pub(super) fn new() -> Option<Self> {
        let enabled = crate::repair_flags::enabled;
        let indexed_depots = enabled(2);
        let cached_neighbors = enabled(5);
        let scan = Self {
            skip_shift_depots: enabled(1),
            indexed_depots,
            exact_gain: enabled(3),
            counted_overload: enabled(4),
            cached_neighbors,
            masked_neighbors: indexed_depots && cached_neighbors && enabled(20),
            paired_cross: enabled(6),
            route_capacity: Vec::new(),
            overloads: 0,
            ordered_depots: [Vec::new(), Vec::new()],
            neighbors: Vec::new(),
            neighbor_masks: Vec::new(),
            insertions: enabled(13).then(InsertionPredecessors::default),
            arcs: enabled(14).then(ArcCosts::default),
        };
        (scan.optimized_browse()
            || scan.exact_gain
            || scan.counted_overload
            || scan.paired_cross
            || scan.optimized_insertion())
        .then_some(scan)
    }

    pub(super) fn optimized_browse(&self) -> bool {
        self.skip_shift_depots || self.indexed_depots || self.cached_neighbors
    }

    pub(super) fn optimized_insertion(&self) -> bool {
        self.insertions.is_some() || self.arcs.is_some()
    }

    pub(super) fn caches_arcs(&self) -> bool {
        self.arcs.is_some()
    }

    pub(super) fn capacity_feasible(&self) -> bool {
        self.overloads == 0
    }

    fn tracks_loads(&self) -> bool {
        self.indexed_depots || self.counted_overload
    }

    fn add_route(&mut self, capacity: Ordering) {
        let route = self.route_capacity.len();
        self.route_capacity.push(capacity);
        if self.counted_overload {
            self.overloads += usize::from(capacity.is_gt());
        }
        if self.indexed_depots && !capacity.is_eq() {
            self.ordered_depots[usize::from(capacity.is_gt())].push(route);
        }
    }

    fn update_route(&mut self, solution: &Solution, route: usize, capacity: i64) {
        if let Some(insertions) = &mut self.insertions {
            insertions.invalidate(route);
        }
        if let Some(arcs) = &mut self.arcs {
            arcs.invalidate(solution, route);
        }
        if !self.tracks_loads() {
            return;
        }
        let state = solution.load(route).cmp(&capacity);
        let previous = std::mem::replace(&mut self.route_capacity[route], state);
        if state == previous {
            return;
        }
        if self.counted_overload {
            self.overloads =
                self.overloads + usize::from(state.is_gt()) - usize::from(previous.is_gt());
        }
        if self.indexed_depots {
            if !previous.is_eq() {
                let prior_list = &mut self.ordered_depots[usize::from(previous.is_gt())];
                let prior = prior_list.binary_search(&route).expect("tracked depot");
                prior_list.remove(prior);
            }
            if !state.is_eq() {
                let new_list = &mut self.ordered_depots[usize::from(state.is_gt())];
                let next = new_list
                    .binary_search(&route)
                    .expect_err("depot changed groups");
                new_list.insert(next, route);
            }
        }
    }
}

impl InterSearch<'_> {
    pub(super) fn initialize_repair_routes(&mut self, solution: &Solution) -> bool {
        let Some(scan) = self.repair_scan.as_mut().filter(|scan| scan.tracks_loads()) else {
            return true;
        };
        let capacity = self.instance.capacity;
        for route in 0..solution.routes.len() {
            if route % 64 == 0 && (self.stop)() {
                return false;
            }
            scan.add_route(solution.load(route).cmp(&capacity));
        }
        true
    }

    pub(super) fn track_added_repair_route(&mut self) {
        if let Some(scan) = self.repair_scan.as_mut().filter(|scan| scan.tracks_loads()) {
            scan.add_route(Ordering::Less);
        }
    }

    pub(super) fn track_repair_move(
        &mut self,
        solution: &Solution,
        route_a: usize,
        route_b: usize,
    ) {
        let capacity = self.instance.capacity;
        if let Some(scan) = &mut self.repair_scan {
            scan.update_route(solution, route_a, capacity);
            scan.update_route(solution, route_b, capacity);
            if scan.counted_overload {
                debug_assert_eq!(
                    scan.overloads,
                    (0..solution.routes.len())
                        .filter(|&route| solution.load(route) > capacity)
                        .count()
                );
            }
        }
    }

    pub(super) fn browse_repair(&mut self, solution: &Solution, route: usize) -> bool {
        let scan = self.repair_scan.as_mut().unwrap();
        if scan.masked_neighbors && self.limit_adj <= u64::BITS as usize {
            return self.browse_masked_repair(solution, route);
        }
        let depot = solution.depot(route);
        let capacity = solution.load(route).cmp(&self.instance.capacity);
        let cache_neighbors = scan.cached_neighbors;
        if cache_neighbors && scan.neighbors.len() < solution.routes[route].len() {
            scan.neighbors
                .resize_with(solution.routes[route].len(), Vec::new);
        }
        for neighborhood in [
            Neighborhood::Shift,
            Neighborhood::SwapStar,
            Neighborhood::Cross,
        ] {
            if matches!(neighborhood, Neighborhood::Cross)
                && !self.browse_repair_node(solution, route, depot, capacity, neighborhood, None)
            {
                return false;
            }
            for (index, &a) in solution.routes[route].iter().enumerate() {
                if (self.stop)()
                    || !self.browse_repair_node(
                        solution,
                        route,
                        a,
                        capacity,
                        neighborhood,
                        cache_neighbors.then_some(index),
                    )
                {
                    return false;
                }
            }
        }
        true
    }

    fn browse_masked_repair(&mut self, solution: &Solution, route: usize) -> bool {
        let scan = self.repair_scan.as_mut().unwrap();
        let (feasible, destination) = match scan.route_capacity[route] {
            Ordering::Less => (true, Ordering::Greater),
            Ordering::Greater => (false, Ordering::Less),
            // Positive repair gain requires an overloaded route and a route
            // with spare capacity. An exactly full route has neither.
            Ordering::Equal => return !(self.stop)(),
        };
        let group = usize::from(feasible);
        let depot_count = scan.ordered_depots[group].len();
        if depot_count == 0 {
            return !(self.stop)();
        }

        let depot = solution.depot(route);
        let customers = &solution.routes[route];
        if scan.neighbor_masks.len() <= customers.len() {
            scan.neighbor_masks.resize(customers.len() + 1, 0);
        }
        for neighborhood in [
            Neighborhood::Shift,
            Neighborhood::SwapStar,
            Neighborhood::Cross,
        ] {
            let shift = matches!(neighborhood, Neighborhood::Shift);
            let cross = matches!(neighborhood, Neighborhood::Cross);
            for (index, a) in std::iter::once(depot)
                .chain(customers.iter().copied())
                .enumerate()
                .skip(usize::from(!cross))
            {
                if (self.stop)() {
                    return false;
                }
                if !solution.node_modified[a] {
                    continue;
                }
                if cross || (shift && !feasible) {
                    for depot_index in 0..depot_count {
                        if depot_index != 0 && depot_index % 64 == 0 && (self.stop)() {
                            return false;
                        }
                        let other =
                            self.repair_scan.as_ref().unwrap().ordered_depots[group][depot_index];
                        let b = solution.depot(other);
                        crate::repair_count!(depot_probes);
                        if shift {
                            self.consider(solution, Move::Shift { a, b }, route, other);
                        } else {
                            self.consider_cross(solution, a, b, route, other);
                        }
                    }
                }

                let neighbors = &self.instance.knn[solution.id(a)];
                let scan = self.repair_scan.as_mut().unwrap();
                let mut mask = if shift || index == 0 {
                    let prefix = &neighbors[..neighbors.len().min(self.limit_adj)];
                    let mask = opposite_neighbor_mask(
                        solution,
                        &scan.route_capacity,
                        route,
                        destination,
                        prefix,
                    );
                    // The source depot is visited only during Cross.
                    if index != 0 {
                        scan.neighbor_masks[index] = mask;
                    }
                    mask
                } else {
                    scan.neighbor_masks[index]
                };
                // Both passes over the KNN prefix are bounded by 64 entries.
                while mask != 0 {
                    let b = neighbors[mask.trailing_zeros() as usize];
                    mask &= mask - 1;
                    let other = solution.route_of(b);
                    self.visit_repair_neighbor(
                        solution,
                        a,
                        b,
                        route,
                        other,
                        feasible,
                        neighborhood,
                    );
                }
            }
        }
        true
    }

    fn browse_repair_node(
        &mut self,
        solution: &Solution,
        route: usize,
        a: usize,
        capacity: Ordering,
        neighborhood: Neighborhood,
        cache_index: Option<usize>,
    ) -> bool {
        if !solution.node_modified[a] {
            return true;
        }
        let feasible = !capacity.is_gt();
        if !matches!(neighborhood, Neighborhood::SwapStar)
            && !self.browse_repair_depots(solution, route, a, capacity, neighborhood)
        {
            return false;
        }
        if let Some(index) = cache_index {
            if matches!(neighborhood, Neighborhood::Shift) {
                let row = &mut self.repair_scan.as_mut().unwrap().neighbors[index];
                row.clear();
                for (position, &b) in self.instance.knn[solution.id(a)]
                    .iter()
                    .take(self.limit_adj)
                    .enumerate()
                {
                    if position % 64 == 0 && (self.stop)() {
                        return false;
                    }
                    if let Some(other) =
                        opposite_neighbor(solution, self.instance.capacity, route, feasible, b)
                    {
                        row.push((b, other));
                    }
                }
            }
            let len = self.repair_scan.as_ref().unwrap().neighbors[index].len();
            for position in 0..len {
                if position % 64 == 0 && (self.stop)() {
                    return false;
                }
                let (b, other) = self.repair_scan.as_ref().unwrap().neighbors[index][position];
                self.visit_repair_neighbor(solution, a, b, route, other, feasible, neighborhood);
            }
        } else {
            for &b in self.instance.knn[solution.id(a)]
                .iter()
                .take(self.limit_adj)
            {
                if let Some(other) =
                    opposite_neighbor(solution, self.instance.capacity, route, feasible, b)
                {
                    self.visit_repair_neighbor(
                        solution,
                        a,
                        b,
                        route,
                        other,
                        feasible,
                        neighborhood,
                    );
                }
            }
        }
        true
    }

    fn visit_repair_neighbor(
        &mut self,
        solution: &Solution,
        a: usize,
        b: usize,
        route: usize,
        other: usize,
        feasible: bool,
        neighborhood: Neighborhood,
    ) {
        match neighborhood {
            Neighborhood::Shift if feasible => {
                self.consider(solution, Move::Shift { a: b, b: a }, other, route)
            }
            Neighborhood::Shift => self.consider(solution, Move::Shift { a, b }, route, other),
            Neighborhood::SwapStar => self.consider_swap_star(solution, a, b, route, other),
            Neighborhood::Cross => self.consider_cross(solution, a, b, route, other),
        }
    }

    fn browse_repair_depots(
        &mut self,
        solution: &Solution,
        route: usize,
        a: usize,
        capacity: Ordering,
        neighborhood: Neighborhood,
    ) -> bool {
        let scan = self.repair_scan.as_ref().unwrap();
        let shift = matches!(neighborhood, Neighborhood::Shift);
        let indexed = scan.indexed_depots;
        let feasible = !capacity.is_gt();
        if (indexed && capacity.is_eq())
            || (shift && feasible && (scan.skip_shift_depots || indexed))
        {
            return !(self.stop)();
        }
        let group = usize::from(feasible);
        let visits = if indexed {
            scan.ordered_depots[group].len()
        } else {
            solution.routes.len()
        };
        if visits == 0 {
            return !(self.stop)();
        }
        let first_depot = solution.depot(0);
        for index in 0..visits {
            if (self.stop)() {
                return false;
            }
            let other = if indexed {
                self.repair_scan.as_ref().unwrap().ordered_depots[group][index]
            } else {
                index
            };
            crate::repair_count!(depot_probes);
            if !indexed {
                if other == route {
                    crate::repair_count!(same_route_skips);
                    continue;
                }
                let other_feasible = solution.load(other) <= self.instance.capacity;
                if other_feasible == feasible || (shift && feasible) {
                    crate::repair_count!(feasibility_skips);
                    continue;
                }
            }
            let b = first_depot + other;
            if shift {
                self.consider(solution, Move::Shift { a, b }, route, other);
            } else {
                self.consider_cross(solution, a, b, route, other);
            }
        }
        true
    }

    pub(super) fn opposite_move_gain(
        &self,
        solution: &Solution,
        movement: Move,
        route_a: usize,
        route_b: usize,
    ) -> i64 {
        let load_a = solution.load(route_a);
        let load_b = solution.load(route_b);
        let transfer = match movement {
            Move::Shift { a, .. } => self.instance.demand[solution.id(a)],
            Move::Swap { a, b } => self.instance.demand[a] - self.instance.demand[b],
            Move::Cross { a, b } => {
                (load_a - solution.accumulated_demand(a))
                    - (load_b - solution.accumulated_demand(b))
            }
            Move::CrossInverted { a, b } => {
                (load_a - solution.accumulated_demand(a)) - solution.accumulated_demand(b)
            }
            _ => unreachable!("repair candidate transfer"),
        };
        positive_gain(load_a, load_b, self.instance.capacity, transfer)
    }

    pub(super) fn consider_cross_pair(
        &mut self,
        solution: &Solution,
        a: usize,
        b: usize,
        route_a: usize,
        route_b: usize,
    ) {
        let load_a = solution.load(route_a);
        let load_b = solution.load(route_b);
        let capacity = self.instance.capacity;
        let prefix_b = solution.accumulated_demand(b);
        let tail_a = load_a - solution.accumulated_demand(a);
        let next_a = solution.next(a);
        let next_b = solution.next(b);
        let depot_a = solution.depot(route_a);
        let depot_b = solution.depot(route_b);
        let gain_filter = self.repair_scan.as_ref().unwrap().exact_gain;
        let mut common_cost = None;
        for (movement, transfer, empties) in [
            (
                Move::Cross { a, b },
                tail_a - (load_b - prefix_b),
                (a == depot_a && next_b == depot_b) || (next_a == depot_a && b == depot_b),
            ),
            (
                Move::CrossInverted { a, b },
                tail_a - prefix_b,
                (a == depot_a && b == depot_b) || (next_a == depot_a && next_b == depot_b),
            ),
        ] {
            crate::repair_count!(move_calls[movement]);
            if self.keep_nonempty && empties {
                crate::repair_count!(occupancy_rejections);
                continue;
            }
            let gain = if gain_filter {
                positive_gain(load_a, load_b, capacity, transfer)
            } else {
                let excess = |load: i64| (load - capacity).max(0);
                excess(load_a) + excess(load_b)
                    - excess(load_a - transfer)
                    - excess(load_b + transfer)
            };
            if gain <= 0 {
                crate::repair_count!(rejected_gains);
                continue;
            }
            let removed = *common_cost.get_or_insert_with(|| {
                -(self.outgoing_arc(solution, a) + self.outgoing_arc(solution, b))
            });
            let dist = |left, right| self.instance.dist(solution.id(left), solution.id(right));
            let added = if matches!(movement, Move::Cross { .. }) {
                dist(a, next_b) + dist(b, next_a)
            } else {
                dist(a, b) + dist(next_b, next_a)
            };
            crate::repair_count!(cost_evaluations);
            self.record_cost(movement, route_a, route_b, gain, removed + added);
        }
    }
}

fn opposite_neighbor(
    solution: &Solution,
    capacity: i64,
    route: usize,
    feasible: bool,
    neighbor: usize,
) -> Option<usize> {
    crate::repair_count!(knn_visits);
    if neighbor == 0 {
        return None;
    }
    let other = solution.route_of(neighbor);
    if other == usize::MAX {
        crate::repair_count!(detached_skips);
        return None;
    }
    if other == route {
        crate::repair_count!(same_route_skips);
        return None;
    }
    if feasible == (solution.load(other) <= capacity) {
        crate::repair_count!(feasibility_skips);
        return None;
    }
    Some(other)
}

fn opposite_neighbor_mask(
    solution: &Solution,
    route_capacity: &[Ordering],
    route: usize,
    destination: Ordering,
    neighbors: &[usize],
) -> u64 {
    let mut mask = 0;
    for (position, &neighbor) in neighbors.iter().enumerate() {
        crate::repair_count!(knn_visits);
        if neighbor == 0 {
            continue;
        }
        let other = solution.route_of(neighbor);
        if other == usize::MAX {
            crate::repair_count!(detached_skips);
        } else if other == route {
            crate::repair_count!(same_route_skips);
        } else if route_capacity[other] != destination {
            crate::repair_count!(feasibility_skips);
        } else {
            mask |= 1_u64 << position;
        }
    }
    mask
}

fn positive_gain(load_a: i64, load_b: i64, capacity: i64, transfer: i64) -> i64 {
    let (loaded, receiving, amount) = if load_a > capacity {
        (load_a, load_b, transfer)
    } else {
        // The transfer is a difference of nonnegative loads or customer demands.
        (load_b, load_a, -transfer)
    };
    let overload = loaded - capacity;
    let slack = capacity - receiving;
    // O + S equals the difference of two nonnegative route loads, which fits in i64.
    if overload <= 0 || slack <= 0 || amount <= 0 || amount >= loaded - receiving {
        return 0;
    }
    overload.min(amount) - (amount - slack).max(0)
}

#[cfg(all(test, feature = "repair-experiments"))]
mod tests;
