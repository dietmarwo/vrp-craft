use std::cmp::Ordering;
use std::time::Instant;

use super::route::{Route, ScheduleScratch, EPS};
use super::{exact, fragments};
use super::{DarpOptions, DarpProblem, DarpResult, DarpRoute, DarpSolution, DarpStats};

type Plan = Vec<Route>;

pub(super) struct Search<'a> {
    pub problem: &'a DarpProblem,
    options: &'a DarpOptions,
    deadline: Option<Instant>,
    rng: Random,
    pub stats: DarpStats,
    scratch: ScheduleScratch,
}

pub(super) fn run(
    problem: &DarpProblem,
    options: &DarpOptions,
    warm: Option<DarpSolution>,
    use_fragments: bool,
) -> DarpResult {
    let started = Instant::now();
    let mut search = Search {
        problem,
        options,
        deadline: options
            .time_limit
            .and_then(|limit| started.checked_add(limit)),
        rng: Random(options.seed),
        stats: DarpStats::default(),
        scratch: ScheduleScratch::default(),
    };
    let mut pool = Pool::new(problem, options.pool_size);
    let mut current = warm.map(|solution| {
        let plan = search.plan_from_solution(&solution);
        pool.offer(solution);
        plan
    });

    if problem.requests == 0 {
        pool.offer(DarpSolution {
            routes: Vec::new(),
            cost: 0.0,
        });
        return pool.finish(search.stats);
    }
    if problem.vehicles == 0
        || (0..problem.requests).any(|request| {
            problem.demands[request] > problem.capacity
                || problem.travel[problem.pickup(request)][problem.delivery(request)]
                    > problem.max_ride[request] + EPS
        })
    {
        return pool.finish(search.stats);
    }

    if use_fragments && current.is_none() && problem.requests > exact::MAX_REQUESTS {
        let fragment_deadline = options.time_limit.and_then(|limit| {
            started.checked_add((limit / 3).min(std::time::Duration::from_millis(350)))
        });
        for attempt in 0..24 {
            let seed = options.seed.wrapping_add(attempt as u64);
            let Some(routes) =
                fragments::construct(problem, &mut search.stats, attempt, seed, fragment_deadline)
            else {
                if fragment_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    break;
                }
                continue;
            };
            let mut plan: Plan = routes
                .into_iter()
                .map(|nodes| Route::new(problem, nodes))
                .collect();
            plan.resize_with(search.vehicles(), || Route::new(problem, Vec::new()));
            if search.offer(&mut pool, &plan) {
                current = Some(plan);
                break;
            }
        }
    }

    if current.is_none() && !search.expired() {
        current = search.construct(0);
        if let Some(plan) = &current {
            search.offer(&mut pool, plan);
        }
    }

    if problem.requests <= exact::MAX_REQUESTS && !search.expired() {
        let requests: Vec<_> = (0..problem.requests).collect();
        let slots: Vec<_> = (0..search.vehicles()).collect();
        if let Some(plan) = search.exact_move(current.as_ref(), &slots, &requests) {
            search.offer(&mut pool, &plan);
            current = Some(plan);
        }
    }

    let mut weights = [1.0; 3];
    let mut stalled = 0;
    for iteration in 0..options.iterations {
        if search.expired() {
            break;
        }
        search.stats.iterations += 1;
        let Some(plan) = &current else {
            current = search.construct(iteration + 1);
            if let Some(plan) = &current {
                search.offer(&mut pool, plan);
            }
            continue;
        };

        let previous_cost = cost(plan);
        let incumbent = pool.best_cost();
        let mut destroy_operator = None;
        let candidate = match iteration % 6 {
            0 => search.relocate(plan),
            1 => search.swap(plan),
            2 => search.chain(plan),
            3 if iteration % 24 == 3 && problem.requests > exact::MAX_REQUESTS => {
                search.exact_neighborhood(plan)
            }
            _ => {
                let operator = search.rng.weighted_index(&weights);
                destroy_operator = Some(operator);
                search.destroy_repair(plan, operator, stalled)
            }
        };
        let mut reward = 0.2;
        if let Some(candidate) = candidate {
            let candidate_cost = cost(&candidate);
            let added = search.offer(&mut pool, &candidate);
            if candidate_cost < incumbent - EPS {
                stalled = 0;
                reward = 5.0;
            } else {
                stalled += 1;
                if candidate_cost < previous_cost - EPS {
                    reward = 2.0;
                } else if added {
                    reward = 1.0;
                }
            }

            let average_arc = previous_cost / (2.0 * problem.requests as f64);
            let temperature = average_arc * (0.05 + 0.02 * (stalled.min(40) as f64));
            if candidate_cost <= previous_cost + EPS
                || (temperature > 0.0
                    && search.rng.unit() < ((previous_cost - candidate_cost) / temperature).exp())
            {
                current = Some(candidate);
            }
        } else {
            stalled += 1;
        }
        if let Some(operator) = destroy_operator {
            weights[operator] = 0.85 * weights[operator] + 0.15 * reward;
        }
        if stalled > 0 && stalled % 24 == 0 && !pool.entries.is_empty() {
            let index = search.rng.index(pool.entries.len());
            current = Some(search.plan_from_solution(&pool.entries[index].solution));
        }
    }
    pool.finish(search.stats)
}

impl<'a> Search<'a> {
    pub fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
    }

    fn vehicles(&self) -> usize {
        self.problem.vehicles.min(self.problem.requests)
    }

    fn empty_plan(&self) -> Plan {
        vec![Route::new(self.problem, Vec::new()); self.vehicles()]
    }

    fn plan_from_solution(&self, solution: &DarpSolution) -> Plan {
        let mut plan: Plan = solution
            .routes
            .iter()
            .map(|route| Route::new(self.problem, route.nodes.clone()))
            .collect();
        plan.resize_with(self.vehicles(), || Route::new(self.problem, Vec::new()));
        plan
    }

    fn offer(&mut self, pool: &mut Pool, plan: &Plan) -> bool {
        let mut routes = Vec::new();
        let travel = cost(plan);
        if !travel.is_finite() {
            return false;
        }
        for route in plan.iter().filter(|route| !route.nodes.is_empty()) {
            let Some(starts) = self.check(route) else {
                return false;
            };
            routes.push(DarpRoute {
                nodes: route.nodes.clone(),
                starts,
                cost: route.cost,
            });
        }
        let mut seen = vec![false; self.problem.end()];
        for node in routes.iter().flat_map(|route| route.nodes.iter().copied()) {
            if std::mem::replace(&mut seen[node], true) {
                return false;
            }
        }
        if seen[1..].iter().any(|&visited| !visited) {
            return false;
        }
        pool.offer(DarpSolution {
            routes,
            cost: travel,
        })
    }

    pub fn check(&mut self, route: &Route) -> Option<Vec<f64>> {
        self.stats.route_checks += 1;
        self.scratch
            .check(self.problem, route)
            .then(|| self.scratch.starts.clone())
    }

    pub fn feasible(&mut self, route: &Route) -> bool {
        self.stats.route_checks += 1;
        self.scratch.check(self.problem, route)
    }

    fn dual(&self, request: usize) -> f64 {
        self.options
            .dual_prices
            .as_ref()
            .map_or(0.0, |duals| duals[request])
    }

    fn construct(&mut self, attempt: usize) -> Option<Plan> {
        let pending: Vec<_> = (0..self.problem.requests).collect();
        let order = match attempt % 5 {
            0 => RepairOrder::PickupDeadline,
            1 => RepairOrder::Slack,
            2 => RepairOrder::PickupStart,
            3 => RepairOrder::DeliveryDeadline,
            _ => RepairOrder::Random,
        };
        self.repair(self.empty_plan(), pending, order)
    }

    /// Best feasible pickup and delivery gaps, preserving the other stops.
    /// Candidate costs use arc differences. Exact scheduling starts with the
    /// cheapest surviving pair, after the prefix, suffix and load checks.
    fn best_insertion(&mut self, route: &Route, request: usize) -> Option<Route> {
        if self.expired() {
            return None;
        }
        let problem = self.problem;
        let pickup = problem.pickup(request);
        let delivery = problem.delivery(request);
        let demand = problem.demands[request];
        let remaining_capacity = problem.capacity.checked_sub(demand)?;
        let direct = problem.travel[pickup][delivery];
        let max_ride = problem.max_ride[request];
        if direct > max_ride + EPS {
            return None;
        }
        let size = route.nodes.len();
        let mut positions = Vec::new();
        for p in 0..=size {
            if p % 16 == 0 && self.expired() {
                return None;
            }
            if !route.prefix_ok[p] || route.loads[p] > remaining_capacity {
                continue;
            }
            let before_pickup = route.node(problem, p);
            let after_pickup = route.node(problem, p + 1);
            let pickup_start = problem.windows[pickup].0.max(
                route.earliest[p]
                    + problem.service[before_pickup]
                    + problem.travel[before_pickup][pickup],
            );
            if !pickup_start.is_finite() || pickup_start > problem.windows[pickup].1 + EPS {
                continue;
            }
            let pickup_depart = pickup_start + problem.service[pickup];
            let pickup_delta = problem.travel[before_pickup][pickup]
                + problem.travel[pickup][after_pickup]
                - problem.travel[before_pickup][after_pickup];
            let mut depart = pickup_depart;
            let mut elapsed = 0.0;
            let mut previous = pickup;

            for d in p..=size {
                if d % 128 == 0 && self.expired() {
                    return None;
                }
                self.stats.insertion_trials += 1;
                let after = route.node(problem, d + 1);
                let tail = problem.travel[previous][delivery];
                if elapsed + tail <= max_ride + EPS {
                    let start = problem.windows[delivery]
                        .0
                        .max(depart + tail)
                        .max(pickup_depart + direct);
                    if start.is_finite()
                        && start <= problem.windows[delivery].1 + EPS
                        && start + problem.service[delivery] + problem.travel[delivery][after]
                            <= route.latest[d + 1] + EPS
                    {
                        let delta = if d > p {
                            pickup_delta + tail + problem.travel[delivery][after]
                                - problem.travel[previous][after]
                        } else {
                            problem.travel[before_pickup][pickup]
                                + tail
                                + problem.travel[delivery][after]
                                - problem.travel[before_pickup][after]
                        };
                        if delta.is_finite() {
                            positions.push((delta, p, d));
                        }
                    }
                }

                if d == size || route.loads[d + 1] > remaining_capacity {
                    break;
                }
                let leg = problem.travel[previous][after];
                let earliest = problem.windows[after].0.max(depart + leg);
                if !earliest.is_finite() || earliest > problem.windows[after].1 + EPS {
                    break;
                }
                elapsed += leg + problem.service[after];
                if elapsed > max_ride + EPS {
                    break;
                }
                depart = earliest + problem.service[after];
                previous = after;
            }
        }
        let compare = |a: &(f64, usize, usize), b: &(f64, usize, usize)| {
            a.0.total_cmp(&b.0)
                .then_with(|| (a.1, a.2).cmp(&(b.1, b.2)))
        };
        let check_position = |search: &mut Self, &(_, p, d): &(f64, usize, usize)| {
            let mut nodes = Vec::with_capacity(size + 2);
            nodes.extend_from_slice(&route.nodes[..p]);
            nodes.push(pickup);
            nodes.extend_from_slice(&route.nodes[p..d]);
            nodes.push(delivery);
            nodes.extend_from_slice(&route.nodes[d..]);
            let candidate = Route::new(problem, nodes);
            search.feasible(&candidate).then_some(candidate)
        };
        if positions.is_empty() || self.expired() {
            return None;
        }
        let (_, cheapest, rest) = positions.select_nth_unstable_by(0, compare);
        if let Some(candidate) = check_position(self, cheapest) {
            return Some(candidate);
        }
        if self.expired() {
            return None;
        }
        rest.sort_unstable_by(compare);
        for position in rest {
            if self.expired() {
                break;
            }
            if let Some(candidate) = check_position(self, position) {
                return Some(candidate);
            }
        }
        None
    }

    /// Regret repair caches each request's best insertion on every unchanged
    /// route. One empty route is enough because vehicles are interchangeable.
    fn repair(
        &mut self,
        mut plan: Plan,
        pending: Vec<usize>,
        order_rule: RepairOrder,
    ) -> Option<Plan> {
        struct Insertion {
            route: Option<Route>,
        }
        let mut revisions = vec![0; plan.len()];
        let mut memo: Vec<Vec<Option<(usize, Insertion)>>> = pending
            .iter()
            .map(|_| (0..plan.len()).map(|_| None).collect())
            .collect();
        let mut priority = vec![0.0; self.problem.requests];
        let dual_scale = self.options.dual_prices.as_ref().map_or(1.0, |duals| {
            duals
                .iter()
                .fold(1.0_f64, |largest, value| largest.max(value.abs()))
        });
        for &request in &pending {
            let pickup = self.problem.pickup(request);
            let window = self.problem.windows[pickup];
            let delivery = self.problem.windows[self.problem.delivery(request)];
            let slack = (window.1 - window.0).clamp(0.0, 1.0e9);
            let jitter = self.rng.unit();
            let time_jitter = jitter * 0.5 * slack;
            let score = match order_rule {
                RepairOrder::Slack => (1.0 + slack).ln() + jitter * 1.5,
                RepairOrder::PickupStart => window.0 + time_jitter,
                RepairOrder::PickupDeadline => finite_deadline(window) + time_jitter,
                RepairOrder::DeliveryDeadline => finite_deadline(delivery) + time_jitter,
                RepairOrder::Random => jitter,
            };
            priority[request] = score - self.dual(request) / dual_scale;
        }
        let mut order: Vec<_> = (0..pending.len()).collect();
        order.sort_unstable_by(|&a, &b| {
            priority[pending[a]]
                .total_cmp(&priority[pending[b]])
                .then_with(|| a.cmp(&b))
        });

        while !order.is_empty() {
            if self.expired() {
                return None;
            }
            let empty = plan.iter().position(|route| route.nodes.is_empty());
            let mut chosen: Option<(usize, usize, usize, f64, f64)> = None;
            for (order_index, &index) in order.iter().enumerate() {
                let request = pending[index];
                let mut best = (f64::INFINITY, 0);
                let mut second = f64::INFINITY;
                for (slot, route) in plan.iter().enumerate() {
                    if route.nodes.is_empty() && Some(slot) != empty {
                        continue;
                    }
                    let entry = &mut memo[index][slot];
                    if entry
                        .as_ref()
                        .is_none_or(|(revision, _)| *revision != revisions[slot])
                    {
                        *entry = Some((
                            revisions[slot],
                            Insertion {
                                route: self.best_insertion(route, request),
                            },
                        ));
                    }
                    if let Some(inserted) =
                        entry.as_ref().and_then(|(_, entry)| entry.route.as_ref())
                    {
                        let delta = inserted.cost - route.cost;
                        if delta < best.0 {
                            second = best.0;
                            best = (delta, slot);
                        } else if delta < second {
                            second = delta;
                        }
                    }
                }
                if best.0.is_finite() {
                    let regret = second - best.0;
                    let adjusted = best.0 - self.dual(request);
                    if chosen.is_none_or(|(_, _, _, old_regret, old_adjusted)| {
                        regret > old_regret || (regret == old_regret && adjusted < old_adjusted)
                    }) {
                        chosen = Some((order_index, index, best.1, regret, adjusted));
                    }
                }
                if order_index + 1 >= order_rule.lookahead() && chosen.is_some() {
                    break;
                }
            }
            if let Some((order_index, index, slot, _, _)) = chosen {
                let (_, insertion) = memo[index][slot].take()?;
                plan[slot] = insertion.route?;
                revisions[slot] += 1;
                order.remove(order_index);
                memo[index].clear();
            } else {
                // If a tight request has no direct insertion, make room for
                // it by transferring one already assigned request.
                let ejection =
                    order
                        .iter()
                        .enumerate()
                        .take(4)
                        .find_map(|(order_index, &index)| {
                            self.repair_ejection(&plan, pending[index])
                                .map(|changes| (order_index, index, changes))
                        });
                let (order_index, index, changes) = ejection?;
                for (slot, route) in changes {
                    plan[slot] = route;
                    revisions[slot] += 1;
                }
                order.remove(order_index);
                memo[index].clear();
            }
        }
        // A directed shortcut after a removal can make a route infeasible.
        // Routes without a reinsertion have not gone through the scheduler.
        for (route, revision) in plan.iter().zip(revisions) {
            if revision == 0 && !route.nodes.is_empty() {
                self.feasible(route).then_some(())?;
            }
        }
        cost(&plan).is_finite().then_some(plan)
    }

    fn repair_ejection(&mut self, plan: &Plan, blocked: usize) -> Option<[(usize, Route); 2]> {
        if plan.len() < 2 || self.expired() {
            return None;
        }
        let pickup = self.problem.pickup(blocked);
        let blocked_window = self.problem.windows[pickup];
        let mut targets: Vec<_> = plan
            .iter()
            .enumerate()
            .filter(|(_, route)| !route.nodes.is_empty())
            .collect();
        let similarity = |request| {
            let other = self.problem.pickup(request);
            let window = self.problem.windows[other];
            let gap = (blocked_window.0 - window.1)
                .max(window.0 - blocked_window.1)
                .max(0.0);
            gap + self.problem.travel[pickup][other] + self.problem.travel[other][pickup]
        };
        targets.sort_unstable_by(|a, b| {
            let nearest = |route: &Route| {
                route
                    .requests(self.problem)
                    .map(similarity)
                    .fold(f64::INFINITY, f64::min)
            };
            nearest(a.1)
                .total_cmp(&nearest(b.1))
                .then_with(|| a.0.cmp(&b.0))
        });
        for (target, route) in targets.into_iter().take(12) {
            let mut victims: Vec<_> = route.requests(self.problem).collect();
            victims.sort_unstable_by(|&a, &b| {
                similarity(a)
                    .total_cmp(&similarity(b))
                    .then_with(|| a.cmp(&b))
            });
            for victim in victims.into_iter().take(6) {
                if self.expired() {
                    return None;
                }
                let reduced = route.without(self.problem, victim);
                let Some(replacement) = self.best_insertion(&reduced, blocked) else {
                    continue;
                };
                let mut empty_checked = false;
                for (receiver, base) in plan.iter().enumerate() {
                    if receiver == target || (base.nodes.is_empty() && empty_checked) {
                        continue;
                    }
                    empty_checked |= base.nodes.is_empty();
                    if let Some(received) = self.best_insertion(base, victim) {
                        return Some([(target, replacement), (receiver, received)]);
                    }
                }
            }
        }
        None
    }

    fn random_route(&mut self, plan: &Plan, exclude: Option<usize>) -> Option<usize> {
        let eligible: Vec<_> = plan
            .iter()
            .enumerate()
            .filter(|(index, route)| !route.nodes.is_empty() && Some(*index) != exclude)
            .map(|(index, _)| index)
            .collect();
        (!eligible.is_empty()).then(|| eligible[self.rng.index(eligible.len())])
    }

    fn random_request(&mut self, route: &Route) -> usize {
        let requests: Vec<_> = route.requests(self.problem).collect();
        requests[self.rng.index(requests.len())]
    }

    fn relocate(&mut self, plan: &Plan) -> Option<Plan> {
        self.stats.relocations += 1;
        let source = self.random_route(plan, None)?;
        let request = self.random_request(&plan[source]);
        let reduced = plan[source].without(self.problem, request);
        let can_remove = self.feasible(&reduced);
        let mut best: Option<(f64, usize, Route)> = None;
        let mut empty_checked = false;
        for (target, route) in plan.iter().enumerate() {
            if self.expired() {
                break;
            }
            let base = if target == source {
                &reduced
            } else {
                if !can_remove || (route.nodes.is_empty() && empty_checked) {
                    continue;
                }
                empty_checked |= route.nodes.is_empty();
                route
            };
            if let Some(inserted) = self.best_insertion(base, request) {
                let delta = if target == source {
                    inserted.cost - plan[source].cost
                } else {
                    reduced.cost + inserted.cost - plan[source].cost - route.cost
                };
                if delta < -EPS && best.as_ref().is_none_or(|(old, _, _)| delta < *old) {
                    best = Some((delta, target, inserted));
                }
            }
        }
        let (_, target, inserted) = best?;
        let mut candidate = plan.clone();
        candidate[source] = reduced;
        candidate[target] = inserted;
        Some(candidate)
    }

    fn swap(&mut self, plan: &Plan) -> Option<Plan> {
        self.stats.swaps += 1;
        let first = self.random_route(plan, None)?;
        let second = self.random_route(plan, Some(first))?;
        let request_a = self.random_request(&plan[first]);
        let other_requests: Vec<_> = plan[second].requests(self.problem).collect();
        let start = self.rng.index(other_requests.len());
        let reduced_a = plan[first].without(self.problem, request_a);
        let mut best = None;
        let mut best_cost = plan[first].cost + plan[second].cost - EPS;
        for &request_b in other_requests
            .iter()
            .cycle()
            .skip(start)
            .take(other_requests.len().min(8))
        {
            if self.expired() {
                break;
            }
            let reduced_b = plan[second].without(self.problem, request_b);
            if let Some(a) = self.best_insertion(&reduced_a, request_b) {
                if let Some(b) = self.best_insertion(&reduced_b, request_a) {
                    let travel = a.cost + b.cost;
                    if travel < best_cost {
                        best_cost = travel;
                        best = Some((a, b));
                    }
                }
            }
        }
        let (a, b) = best?;
        let mut candidate = plan.clone();
        candidate[first] = a;
        candidate[second] = b;
        Some(candidate)
    }

    fn chain(&mut self, plan: &Plan) -> Option<Plan> {
        self.stats.chains += 1;
        if plan.len() < 3 {
            return None;
        }
        let source = self.random_route(plan, None)?;
        let target = self.random_route(plan, Some(source))?;
        let incoming = self.random_request(&plan[source]);
        let source_route = plan[source].without(self.problem, incoming);
        self.feasible(&source_route).then_some(())?;
        let mut best = None;
        let mut best_delta = -EPS;
        let ejections: Vec<_> = plan[target].requests(self.problem).collect();
        let start = self.rng.index(ejections.len());
        for &outgoing in ejections
            .iter()
            .cycle()
            .skip(start)
            .take(ejections.len().min(4))
        {
            if self.expired() {
                break;
            }
            let target_base = plan[target].without(self.problem, outgoing);
            let Some(target_route) = self.best_insertion(&target_base, incoming) else {
                continue;
            };
            let mut empty_checked = false;
            for (third, base) in plan.iter().enumerate() {
                if third == source || third == target || (base.nodes.is_empty() && empty_checked) {
                    continue;
                }
                empty_checked |= base.nodes.is_empty();
                if let Some(third_route) = self.best_insertion(base, outgoing) {
                    let delta = source_route.cost + target_route.cost + third_route.cost
                        - plan[source].cost
                        - plan[target].cost
                        - base.cost;
                    if delta < best_delta {
                        best_delta = delta;
                        best = Some((target_route.clone(), third, third_route));
                    }
                }
            }
        }
        let (target_route, third, third_route) = best?;
        let mut candidate = plan.clone();
        candidate[source] = source_route;
        candidate[target] = target_route;
        candidate[third] = third_route;
        Some(candidate)
    }

    fn destroy_repair(&mut self, plan: &Plan, operator: usize, stalled: usize) -> Option<Plan> {
        self.stats.destroy_repairs += 1;
        let size = self.problem.requests;
        let limit = (2 + size / 8 + stalled / 12).min(size);
        let count = 1 + self.rng.index(limit);
        let mut partial = plan.clone();
        let mut pending = Vec::with_capacity(count);
        let seed = self.rng.index(size);
        let mut available: Vec<_> = (0..size).collect();
        for _ in 0..count {
            if self.expired() {
                return None;
            }
            let selected = match operator {
                0 => self.rng.index(available.len()),
                1 => {
                    let mut best = (f64::NEG_INFINITY, 0);
                    for (index, &request) in available.iter().enumerate() {
                        let route = partial
                            .iter()
                            .find(|route| route.nodes.contains(&self.problem.pickup(request)))?;
                        let saving = route.cost - removal_cost(self.problem, route, request);
                        let score = saving - self.dual(request);
                        if score > best.0 {
                            best = (score, index);
                        }
                    }
                    best.1
                }
                _ => {
                    let mut best = (f64::INFINITY, 0);
                    for (index, &request) in available.iter().enumerate() {
                        let p = self.problem.pickup(seed);
                        let d = self.problem.delivery(seed);
                        let q = self.problem.pickup(request);
                        let e = self.problem.delivery(request);
                        let distance = self.problem.travel[p][q] + self.problem.travel[d][e];
                        let score = distance * (0.8 + 0.4 * self.rng.unit()) + self.dual(request);
                        if score < best.0 {
                            best = (score, index);
                        }
                    }
                    best.1
                }
            };
            let request = available.swap_remove(selected);
            let pickup = self.problem.pickup(request);
            let route = partial
                .iter_mut()
                .find(|route| route.nodes.contains(&pickup))?;
            *route = route.without(self.problem, request);
            pending.push(request);
        }
        self.repair(partial, pending, RepairOrder::Slack)
    }

    fn exact_neighborhood(&mut self, plan: &Plan) -> Option<Plan> {
        let first = self.random_route(plan, None)?;
        let a = &plan[first];
        if a.nodes.len() / 2 > exact::MAX_REQUESTS {
            return None;
        }
        let compatible: Vec<_> = plan
            .iter()
            .enumerate()
            .filter(|(index, route)| {
                *index != first && (a.nodes.len() + route.nodes.len()) / 2 <= exact::MAX_REQUESTS
            })
            .map(|(index, _)| index)
            .collect();
        let mut slots = vec![first];
        if !compatible.is_empty() {
            slots.push(compatible[self.rng.index(compatible.len())]);
        }
        let requests: Vec<_> = slots
            .iter()
            .flat_map(|&slot| plan[slot].requests(self.problem))
            .collect();
        self.exact_move(Some(plan), &slots, &requests)
    }

    fn exact_move(
        &mut self,
        plan: Option<&Plan>,
        slots: &[usize],
        requests: &[usize],
    ) -> Option<Plan> {
        let upper = plan.map_or(f64::INFINITY, |plan| {
            slots.iter().map(|&slot| plan[slot].cost).sum()
        });
        let replacement = exact::optimize(self, requests, slots.len(), upper)?;
        let mut candidate = plan.cloned().unwrap_or_else(|| self.empty_plan());
        for (offset, &slot) in slots.iter().enumerate() {
            let nodes = replacement.get(offset).cloned().unwrap_or_default();
            candidate[slot] = Route::new(self.problem, nodes);
        }
        Some(candidate)
    }
}

#[derive(Clone, Copy)]
enum RepairOrder {
    Slack,
    PickupStart,
    PickupDeadline,
    DeliveryDeadline,
    Random,
}

impl RepairOrder {
    fn lookahead(self) -> usize {
        match self {
            Self::PickupDeadline => 5,
            Self::PickupStart => 1,
            Self::DeliveryDeadline => 4,
            Self::Slack | Self::Random => 12,
        }
    }
}

fn finite_deadline((lower, upper): (f64, f64)) -> f64 {
    if upper.is_finite() {
        upper
    } else {
        lower
    }
}

fn removal_cost(problem: &DarpProblem, route: &Route, request: usize) -> f64 {
    let pickup = problem.pickup(request);
    let delivery = problem.delivery(request);
    let mut previous = 0;
    let mut count = 0;
    let mut cost = 0.0;
    for &node in &route.nodes {
        if node != pickup && node != delivery {
            cost += problem.travel[previous][node];
            previous = node;
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        cost + problem.travel[previous][problem.end()]
    }
}

fn cost(plan: &Plan) -> f64 {
    plan.iter().map(|route| route.cost).sum()
}

struct PoolEntry {
    solution: DarpSolution,
    successors: Vec<usize>,
}

struct Pool {
    entries: Vec<PoolEntry>,
    limit: usize,
    size: usize,
}

impl Pool {
    fn new(problem: &DarpProblem, limit: usize) -> Self {
        Self {
            entries: Vec::new(),
            limit,
            size: problem.end() + 1,
        }
    }

    fn best_cost(&self) -> f64 {
        self.entries
            .first()
            .map_or(f64::INFINITY, |entry| entry.solution.cost)
    }

    fn offer(&mut self, solution: DarpSolution) -> bool {
        let mut successors = vec![0; self.size];
        for route in &solution.routes {
            let mut previous = None;
            for node in route
                .nodes
                .iter()
                .copied()
                .chain(std::iter::once(self.size - 1))
            {
                if let Some(previous) = previous {
                    successors[previous] = node;
                }
                previous = Some(node);
            }
        }
        let compare = |entry: &PoolEntry| {
            solution
                .cost
                .total_cmp(&entry.solution.cost)
                .then_with(|| successors.cmp(&entry.successors))
        };
        let capacity = self.limit.max(1);
        let diversity = (self.size / 16).max(2);
        let similar = |entry: &PoolEntry| {
            successors
                .iter()
                .zip(&entry.successors)
                .filter(|(a, b)| a != b)
                .count()
                < diversity
        };
        if self
            .entries
            .iter()
            .any(|entry| similar(entry) && compare(entry) != Ordering::Less)
            || self.entries.len() >= capacity
                && compare(&self.entries[capacity - 1]) != Ordering::Less
        {
            return false;
        }
        self.entries.retain(|entry| !similar(entry));
        let index = self
            .entries
            .partition_point(|entry| compare(entry) == Ordering::Greater);
        self.entries.insert(
            index,
            PoolEntry {
                solution,
                successors,
            },
        );
        self.entries.truncate(capacity);
        true
    }

    fn finish(self, stats: DarpStats) -> DarpResult {
        let best = self.entries.first().map(|entry| entry.solution.clone());
        let pool = self
            .entries
            .into_iter()
            .take(self.limit)
            .map(|entry| entry.solution)
            .collect();
        DarpResult { best, pool, stats }
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        value ^ (value >> 31)
    }

    fn index(&mut self, length: usize) -> usize {
        ((u128::from(self.next()) * length as u128) >> 64) as usize
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 * (1.0 / (1_u64 << 53) as f64)
    }

    fn weighted_index(&mut self, weights: &[f64]) -> usize {
        let mut value = self.unit() * weights.iter().sum::<f64>();
        for (index, &weight) in weights.iter().enumerate() {
            value -= weight;
            if value < 0.0 {
                return index;
            }
        }
        weights.len() - 1
    }
}
