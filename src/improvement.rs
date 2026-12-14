use crate::{checker::Fleet, instance::Instance, moves::Move, solution::Solution};

mod candidates;
mod intra;
mod repair_scan;
pub use intra::intra_search;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepairOutcome {
    Feasible,
    Stalled,
    Interrupted,
}

#[derive(Clone, Copy, Debug)]
pub struct RepairReport {
    pub outcome: RepairOutcome,
    pub moves: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct LocalReport {
    pub completed: bool,
    pub moves: u64,
}

pub(crate) enum LocalCheckpoint {
    IntraRoute(usize),
    IntraSweep,
    InterMove(u64),
}

type LocalObserver<'a> = dyn FnMut(LocalCheckpoint, &Solution, u64, &mut dyn FnMut() -> bool) + 'a;

/// Java reference repair, including the final intra-route pass.
pub fn make_feasible(
    solution: &mut Solution,
    instance: &Instance,
    limit_adj: usize,
    max_routes: usize,
    epsilon: f64,
) -> bool {
    let mut stop = || false;
    let mut search = InterSearch::new(instance, limit_adj, Phase::Repair, epsilon, &mut stop);
    search
        .repair(solution, Fleet::AtMost(max_routes), true)
        .outcome
        == RepairOutcome::Feasible
}

/// Stop after the first capacity-feasible state so production callers can emit it immediately.
pub fn make_feasible_until(
    solution: &mut Solution,
    instance: &Instance,
    limit_adj: usize,
    fleet: Fleet,
    epsilon: f64,
    stop: &mut dyn FnMut() -> bool,
) -> RepairReport {
    let scoped_moves = (15..=18).any(crate::repair_flags::enabled);
    let _scope = scoped_moves.then(crate::repair_flags::Scope::enter);
    #[cfg(feature = "repair-profile")]
    let _profile = crate::repair_profile::begin(solution, instance, limit_adj, fleet, epsilon);
    let mut guarded;
    let stop: &mut dyn FnMut() -> bool = if scoped_moves {
        guarded = || {
            let _pause = crate::repair_flags::Scope::pause();
            stop()
        };
        &mut guarded
    } else {
        stop
    };
    let report = InterSearch::new(instance, limit_adj, Phase::Repair, epsilon, stop)
        .repair(solution, fleet, false);
    #[cfg(feature = "repair-profile")]
    crate::repair_profile::remaining_excess(solution, instance.capacity);
    #[cfg(feature = "repair-profile")]
    crate::repair_profile::finish(&report, solution);
    report
}

pub(crate) fn make_feasible_reference_until(
    solution: &mut Solution,
    instance: &Instance,
    limit_adj: usize,
    fleet: Fleet,
    epsilon: f64,
    stop: &mut dyn FnMut() -> bool,
) -> RepairReport {
    InterSearch::new(instance, limit_adj, Phase::Repair, epsilon, stop)
        .repair(solution, fleet, true)
}

/// Apply the Java inter-route best-improvement search to the modified routes.
pub fn local_search(
    solution: &mut Solution,
    instance: &Instance,
    limit_adj: usize,
    epsilon: f64,
    remove_empty: bool,
) {
    InterSearch::new(instance, limit_adj, Phase::Local, epsilon, &mut || false)
        .run(solution, &mut None);
    if remove_empty {
        solution.remove_empty(instance);
    }
}

/// Improve a dispatch plan while preserving its required fleet occupancy.
pub fn local_search_until(
    solution: &mut Solution,
    instance: &Instance,
    limit_adj: usize,
    fleet: Fleet,
    epsilon: f64,
    stop: &mut dyn FnMut() -> bool,
) -> LocalReport {
    local_search_observed_until(solution, instance, limit_adj, fleet, epsilon, stop, None)
}

pub(crate) fn local_search_observed_until(
    solution: &mut Solution,
    instance: &Instance,
    limit_adj: usize,
    fleet: Fleet,
    epsilon: f64,
    stop: &mut dyn FnMut() -> bool,
    mut observe: Option<&mut LocalObserver<'_>>,
) -> LocalReport {
    let mut search = InterSearch::new(instance, limit_adj, Phase::Local, epsilon, stop);
    search.keep_nonempty = matches!(fleet, Fleet::Exactly(_));
    let completed =
        search.run_intra_routes(solution, &mut observe) && search.run(solution, &mut observe);
    if completed {
        solution.remove_empty(instance);
    }
    LocalReport {
        completed,
        moves: search.moves,
    }
}

pub(crate) fn local_search_reference_until(
    solution: &mut Solution,
    instance: &Instance,
    limit_adj: usize,
    fleet: Fleet,
    epsilon: f64,
    stop: &mut dyn FnMut() -> bool,
) -> LocalReport {
    let mut search = InterSearch::new(instance, limit_adj, Phase::Local, epsilon, stop);
    search.keep_nonempty = matches!(fleet, Fleet::Exactly(_));
    let completed = search.run(solution, &mut None);
    if completed {
        solution.remove_empty(instance);
    }
    LocalReport {
        completed,
        moves: search.moves,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Repair,
    Local,
}

#[derive(Clone, Copy)]
struct Candidate {
    movement: Move,
    route_a: usize,
    route_b: usize,
    evaluation: f64,
    gain: i64,
}

impl Candidate {
    fn pair(self) -> (usize, usize) {
        (
            self.route_a.min(self.route_b),
            self.route_a.max(self.route_b),
        )
    }

    fn touches(self, route: usize) -> bool {
        self.route_a == route || self.route_b == route
    }
}

#[derive(Clone, Copy)]
enum Neighborhood {
    Shift,
    SwapStar,
    Cross,
}

struct InterSearch<'a> {
    instance: &'a Instance,
    limit_adj: usize,
    phase: Phase,
    epsilon: f64,
    candidates: candidates::Candidates,
    repair_scan: Option<repair_scan::RepairScan>,
    keep_nonempty: bool,
    stop_on_feasible: bool,
    stop: &'a mut dyn FnMut() -> bool,
    moves: u64,
}

impl<'a> InterSearch<'a> {
    fn new(
        instance: &'a Instance,
        limit_adj: usize,
        phase: Phase,
        epsilon: f64,
        stop: &'a mut dyn FnMut() -> bool,
    ) -> Self {
        Self {
            instance,
            limit_adj,
            phase,
            epsilon,
            candidates: candidates::Candidates::default(),
            repair_scan: None,
            keep_nonempty: false,
            stop_on_feasible: false,
            stop,
            moves: 0,
        }
    }

    fn repair(&mut self, solution: &mut Solution, fleet: Fleet, reference: bool) -> RepairReport {
        if !reference {
            self.candidates.configure(candidates::Options::repair());
            self.repair_scan = repair_scan::RepairScan::new();
            if !self.initialize_repair_routes(solution) {
                return RepairReport {
                    outcome: RepairOutcome::Interrupted,
                    moves: self.moves,
                };
            }
        }
        let max_routes = match fleet {
            Fleet::AtMost(limit) | Fleet::Exactly(limit) => limit,
        };
        self.keep_nonempty = matches!(fleet, Fleet::Exactly(_));
        self.stop_on_feasible = !reference;
        if self.keep_nonempty {
            let outcome = self.restore_nonempty(solution, max_routes);
            if outcome != RepairOutcome::Feasible {
                return RepairReport {
                    outcome,
                    moves: self.moves,
                };
            }
        }
        let outcome = loop {
            if (self.stop)() {
                break RepairOutcome::Interrupted;
            }
            if !reference && self.capacity_feasible(solution) {
                #[cfg(feature = "repair-profile")]
                let _cleanup = crate::repair_profile::time(crate::repair_profile::Region::Cleanup);
                solution.remove_empty(self.instance);
                break RepairOutcome::Feasible;
            }
            if !self.run(solution, &mut None) {
                break RepairOutcome::Interrupted;
            }
            if self.capacity_feasible(solution) {
                if reference && !self.run_intra_routes(solution, &mut None) {
                    break RepairOutcome::Interrupted;
                }
                #[cfg(feature = "repair-profile")]
                let _cleanup = crate::repair_profile::time(crate::repair_profile::Region::Cleanup);
                solution.remove_empty(self.instance);
                break RepairOutcome::Feasible;
            }
            if solution.routes.len() >= max_routes {
                break RepairOutcome::Stalled;
            }
            solution.add_route();
            self.track_added_repair_route();
            crate::repair_count!(new_routes);
            #[cfg(feature = "move-replay")]
            crate::moves::replay::opened(solution.routes.len());
        };
        RepairReport {
            outcome,
            moves: self.moves,
        }
    }

    fn capacity_feasible(&self, solution: &Solution) -> bool {
        if let Some(scan) = self
            .repair_scan
            .as_ref()
            .filter(|scan| scan.counted_overload)
        {
            return scan.capacity_feasible();
        }
        (0..solution.routes.len()).all(|route| solution.load(route) <= self.instance.capacity)
    }

    fn restore_nonempty(&mut self, solution: &mut Solution, routes: usize) -> RepairOutcome {
        #[cfg(feature = "repair-profile")]
        let _timer = crate::repair_profile::time(crate::repair_profile::Region::Occupancy);
        if solution.routes.len() > routes {
            return RepairOutcome::Stalled;
        }
        while solution.routes.len() < routes {
            if (self.stop)() {
                return RepairOutcome::Interrupted;
            }
            solution.add_route();
            self.track_added_repair_route();
            crate::repair_count!(new_routes);
        }
        for route in 0..routes {
            if !solution.routes[route].is_empty() {
                continue;
            }
            let mut best = None;
            let mut best_delta = f64::INFINITY;
            let depot = solution.depot(route);
            for donor in 0..routes {
                if solution.routes[donor].len() < 2 {
                    continue;
                }
                for &node in &solution.routes[donor] {
                    if (self.stop)() {
                        return RepairOutcome::Interrupted;
                    }
                    if self.instance.demand[node] > self.instance.capacity {
                        continue;
                    }
                    let movement = Move::Shift { a: node, b: depot };
                    crate::repair_count!(move_calls[movement]);
                    let delta = movement.cost(solution, self.instance);
                    if delta < best_delta {
                        best = Some(movement);
                        best_delta = delta;
                    }
                }
            }
            let Some(movement) = best else {
                return RepairOutcome::Stalled;
            };
            crate::repair_count!(restored_slots);
            #[cfg(feature = "repair-profile")]
            crate::repair_profile::applied(
                movement,
                best_delta,
                0,
                crate::repair_profile::MovePhase::Occupancy,
            );
            let donor = self.repair_scan.as_ref().map(|_| {
                let Move::Shift { a, .. } = movement else {
                    unreachable!("occupancy shift")
                };
                solution.route_of(a)
            });
            movement.apply(solution, self.instance);
            if let Some(donor) = donor {
                self.track_repair_move(solution, donor, route);
            }
            self.moves += 1;
        }
        RepairOutcome::Feasible
    }

    fn run_intra_routes(
        &mut self,
        solution: &mut Solution,
        observe: &mut Option<&mut LocalObserver<'_>>,
    ) -> bool {
        let mut completed = 0;
        for route in 0..solution.routes.len() {
            if !solution.modified[route] {
                continue;
            }
            if !self.run_intra(solution, route) {
                return false;
            }
            if let Some(observe) = observe {
                completed += 1;
                if completed % 4 == 0 {
                    observe(
                        LocalCheckpoint::IntraRoute(completed),
                        solution,
                        self.moves,
                        self.stop,
                    );
                }
            }
        }
        if let Some(observe) = observe {
            observe(LocalCheckpoint::IntraSweep, solution, self.moves, self.stop);
        }
        true
    }

    fn run_intra(&mut self, solution: &mut Solution, route: usize) -> bool {
        #[cfg(feature = "repair-profile")]
        let _timer = crate::repair_profile::time(crate::repair_profile::Region::Intra);
        intra::intra_search_until(
            solution,
            self.instance,
            route,
            self.limit_adj,
            self.stop,
            &mut self.moves,
        )
    }

    fn run(
        &mut self,
        solution: &mut Solution,
        observe: &mut Option<&mut LocalObserver<'_>>,
    ) -> bool {
        let mut committed = 0;
        #[cfg(feature = "repair-profile")]
        let browse = crate::repair_profile::time(crate::repair_profile::Region::Browse);
        self.candidates.ensure_routes(solution.routes.len());
        for route in 0..solution.routes.len() {
            if (self.stop)() || (solution.modified[route] && !self.browse(solution, route)) {
                return false;
            }
        }
        #[cfg(feature = "repair-profile")]
        drop(browse);

        while !self.candidates.is_empty() {
            if (self.stop)() {
                return false;
            }
            // Java's stable sort preserves the previous order of equally ranked pairs.
            #[cfg(feature = "repair-profile")]
            let ranking = crate::repair_profile::time(crate::repair_profile::Region::Ranking);
            let Some(best) = self.candidates.rank_best(self.stop) else {
                return false;
            };
            #[cfg(feature = "repair-profile")]
            drop(ranking);
            #[cfg(feature = "repair-profile")]
            let application =
                crate::repair_profile::time(crate::repair_profile::Region::Application);
            #[cfg(feature = "repair-profile")]
            crate::repair_profile::applied(
                best.movement,
                best.evaluation,
                best.gain,
                crate::repair_profile::MovePhase::Inter,
            );
            #[cfg(feature = "repair-profile")]
            let mut before = 0;
            #[cfg(feature = "repair-profile")]
            crate::repair_profile::count(|c| before = c.shifted_customers);
            #[cfg(not(feature = "move-replay"))]
            best.movement.apply(solution, self.instance);
            #[cfg(feature = "move-replay")]
            best.movement
                .apply_ranked(solution, self.instance, best.evaluation, best.gain);
            #[cfg(feature = "repair-profile")]
            crate::repair_profile::count(|c| c.inter_transfers += c.shifted_customers - before);
            if self.phase == Phase::Repair {
                self.track_repair_move(solution, best.route_a, best.route_b);
            }
            #[cfg(feature = "repair-profile")]
            drop(application);
            self.moves += 1;
            if self.phase == Phase::Repair
                && self.stop_on_feasible
                && self.capacity_feasible(solution)
            {
                return true;
            }
            if !self.run_intra(solution, best.route_a) || !self.run_intra(solution, best.route_b) {
                return false;
            }
            if let Some(observe) = observe {
                committed += 1;
                if (committed - 1) % 16 == 0 {
                    observe(
                        LocalCheckpoint::InterMove(committed),
                        solution,
                        self.moves,
                        self.stop,
                    );
                }
            }

            #[cfg(feature = "repair-profile")]
            let invalidation =
                crate::repair_profile::time(crate::repair_profile::Region::Invalidation);
            if !self
                .candidates
                .invalidate(best.route_a, best.route_b, self.stop)
            {
                return false;
            }
            #[cfg(feature = "repair-profile")]
            drop(invalidation);
            #[cfg(feature = "repair-profile")]
            let rebrowse = crate::repair_profile::time(crate::repair_profile::Region::Rebrowse);
            for route in [best.route_a, best.route_b] {
                crate::repair_count!(rescans);
                if !self.browse(solution, route) {
                    return false;
                }
            }
            #[cfg(feature = "repair-profile")]
            drop(rebrowse);
        }
        !(self.stop)()
    }

    fn browse(&mut self, solution: &Solution, route: usize) -> bool {
        if solution.routes[route].is_empty() {
            return true;
        }
        if self
            .repair_scan
            .as_ref()
            .is_some_and(repair_scan::RepairScan::optimized_browse)
        {
            return self.browse_repair(solution, route);
        }
        for neighborhood in [
            Neighborhood::Shift,
            Neighborhood::SwapStar,
            Neighborhood::Cross,
        ] {
            let depot = solution.depot(route);
            if matches!(neighborhood, Neighborhood::Cross) {
                self.browse_node(solution, route, depot, neighborhood);
            }
            for &customer in &solution.routes[route] {
                if (self.stop)() {
                    return false;
                }
                self.browse_node(solution, route, customer, neighborhood);
            }
        }
        true
    }

    fn browse_node(
        &mut self,
        solution: &Solution,
        route: usize,
        a: usize,
        neighborhood: Neighborhood,
    ) {
        if !solution.node_modified[a] {
            return;
        }
        if self.phase == Phase::Repair && !matches!(neighborhood, Neighborhood::SwapStar) {
            self.browse_depots(solution, route, a, neighborhood);
        }
        let neighbors = &self.instance.knn[solution.id(a)];
        for &b in neighbors.iter().take(self.limit_adj) {
            crate::repair_count!(knn_visits);
            if b == 0 {
                if self.phase == Phase::Local && !matches!(neighborhood, Neighborhood::SwapStar) {
                    self.browse_depots(solution, route, a, neighborhood);
                }
                continue;
            }

            let other = solution.route_of(b);
            if other == route {
                crate::repair_count!(same_route_skips);
                continue;
            }
            if other == usize::MAX {
                crate::repair_count!(detached_skips);
                continue;
            }
            let feasible_a = solution.load(route) <= self.instance.capacity;
            let feasible_b = solution.load(other) <= self.instance.capacity;
            if self.phase == Phase::Repair && feasible_a == feasible_b {
                crate::repair_count!(feasibility_skips);
                continue;
            }

            match neighborhood {
                Neighborhood::Shift => {
                    if self.phase == Phase::Local || !feasible_a {
                        self.consider(solution, Move::Shift { a, b }, route, other);
                    }
                    if self.phase == Phase::Local || !feasible_b {
                        self.consider(solution, Move::Shift { a: b, b: a }, other, route);
                    }
                }
                Neighborhood::SwapStar => self.consider_swap_star(solution, a, b, route, other),
                Neighborhood::Cross => self.consider_cross(solution, a, b, route, other),
            }
        }
    }

    fn browse_depots(
        &mut self,
        solution: &Solution,
        route: usize,
        a: usize,
        neighborhood: Neighborhood,
    ) {
        let feasible_a = solution.load(route) <= self.instance.capacity;
        for other in 0..solution.routes.len() {
            if (self.stop)() {
                return;
            }
            crate::repair_count!(depot_probes);
            if other == route {
                crate::repair_count!(same_route_skips);
                continue;
            }
            let feasible_b = solution.load(other) <= self.instance.capacity;
            let b = solution.depot(other);
            match neighborhood {
                Neighborhood::Shift => {
                    if self.phase == Phase::Local || (!feasible_a && feasible_b) {
                        self.consider(solution, Move::Shift { a, b }, route, other);
                    } else {
                        crate::repair_count!(feasibility_skips);
                    }
                }
                Neighborhood::Cross => {
                    if self.phase == Phase::Local || feasible_a != feasible_b {
                        self.consider_cross(solution, a, b, route, other);
                    } else {
                        crate::repair_count!(feasibility_skips);
                    }
                }
                Neighborhood::SwapStar => unreachable!("SwapStar excludes depot neighbors"),
            }
        }
    }

    fn consider_cross(
        &mut self,
        solution: &Solution,
        a: usize,
        b: usize,
        route_a: usize,
        route_b: usize,
    ) {
        if self
            .repair_scan
            .as_ref()
            .is_some_and(|scan| scan.paired_cross)
        {
            self.consider_cross_pair(solution, a, b, route_a, route_b);
            return;
        }
        self.consider(solution, Move::Cross { a, b }, route_a, route_b);
        self.consider(solution, Move::CrossInverted { a, b }, route_a, route_b);
    }

    fn consider_swap_star(
        &mut self,
        solution: &Solution,
        a: usize,
        b: usize,
        route_a: usize,
        route_b: usize,
    ) {
        crate::repair_count!(swap_star_calls);
        let gain = self.candidate_gain(solution, Move::Swap { a, b }, route_a, route_b);
        if self.eligible_gain(gain) {
            let (prev_a, prev_b) = if self
                .repair_scan
                .as_ref()
                .is_some_and(repair_scan::RepairScan::optimized_insertion)
            {
                let Some(prev_a) = self.repair_best_insertion(solution, a, b, route_b) else {
                    return;
                };
                let Some(prev_b) = self.repair_best_insertion(solution, b, a, route_a) else {
                    return;
                };
                (prev_a, prev_b)
            } else {
                (
                    self.best_insertion(solution, a, b, route_b),
                    self.best_insertion(solution, b, a, route_a),
                )
            };
            let movement = Move::SwapStar {
                a,
                b,
                prev_a,
                prev_b,
            };
            self.record_candidate(solution, movement, route_a, route_b, gain);
        } else {
            crate::repair_count!(rejected_gains);
        }
    }

    fn best_insertion(
        &self,
        solution: &Solution,
        node: usize,
        removed: usize,
        route: usize,
    ) -> usize {
        let depot = solution.depot(route);
        let mut best = depot;
        let mut best_cost = f64::MAX;
        let mut consider = |after| {
            crate::repair_count!(insertion_probes);
            let a = solution.id(after);
            let b = solution.id(solution.next(after));
            let cost = self.instance.dist(a, node) + self.instance.dist(node, b)
                - self.instance.dist(a, b);
            if cost < best_cost {
                best = after;
                best_cost = cost;
            }
        };

        // Java counts the depot when deciding whether to use the restricted list.
        if solution.routes[route].len() >= self.limit_adj {
            for &near in self.instance.knn[node].iter().take(self.limit_adj) {
                if near == 0 {
                    consider(depot);
                } else if near != removed && solution.route_of(near) == route {
                    consider(near);
                }
            }
        } else {
            consider(depot);
            for &after in &solution.routes[route] {
                if after != removed {
                    consider(after);
                }
            }
        }
        best
    }

    fn eligible_gain(&self, gain: i64) -> bool {
        match self.phase {
            Phase::Local => gain >= 0,
            Phase::Repair => gain > 0,
        }
    }

    fn consider(&mut self, solution: &Solution, movement: Move, route_a: usize, route_b: usize) {
        crate::repair_count!(move_calls[movement]);
        if self.keep_nonempty && empties_route(solution, movement, route_a, route_b) {
            crate::repair_count!(occupancy_rejections);
            return;
        }
        let gain = self.candidate_gain(solution, movement, route_a, route_b);
        if self.eligible_gain(gain) {
            self.record_candidate(solution, movement, route_a, route_b, gain);
        } else {
            crate::repair_count!(rejected_gains);
        }
    }

    fn candidate_gain(
        &self,
        solution: &Solution,
        movement: Move,
        route_a: usize,
        route_b: usize,
    ) -> i64 {
        if self
            .repair_scan
            .as_ref()
            .is_some_and(|scan| scan.exact_gain)
        {
            self.opposite_move_gain(solution, movement, route_a, route_b)
        } else {
            movement.gain(solution, self.instance)
        }
    }

    fn record_candidate(
        &mut self,
        solution: &Solution,
        movement: Move,
        route_a: usize,
        route_b: usize,
        gain: i64,
    ) {
        if self
            .repair_scan
            .as_ref()
            .is_some_and(repair_scan::RepairScan::caches_arcs)
        {
            let cost = self.cached_move_cost(solution, movement);
            self.record_cost(movement, route_a, route_b, gain, cost);
        } else {
            self.record(solution, movement, route_a, route_b, gain);
        }
    }

    fn record(
        &mut self,
        solution: &Solution,
        movement: Move,
        route_a: usize,
        route_b: usize,
        gain: i64,
    ) {
        let cost = movement.cost(solution, self.instance);
        self.record_cost(movement, route_a, route_b, gain, cost);
    }

    fn record_cost(
        &mut self,
        movement: Move,
        route_a: usize,
        route_b: usize,
        gain: i64,
        cost: f64,
    ) {
        let (evaluation, rank_gain) = match self.phase {
            Phase::Local => (cost, 0),
            Phase::Repair => {
                let numerator = if cost >= 0.0 { cost + 1.0 } else { cost };
                (numerator / (gain as f64), gain)
            }
        };
        self.candidates.record(
            Candidate {
                movement,
                route_a,
                route_b,
                evaluation,
                gain: rank_gain,
            },
            self.phase,
            self.epsilon,
        );
    }
}

fn empties_route(solution: &Solution, movement: Move, route_a: usize, route_b: usize) -> bool {
    let first_a = solution.depot(route_a);
    let first_b = solution.depot(route_b);
    match movement {
        Move::Shift { .. } => solution.routes[route_a].len() == 1,
        Move::Cross { a, b } => {
            (a == first_a && solution.next(b) == first_b)
                || (solution.next(a) == first_a && b == first_b)
        }
        Move::CrossInverted { a, b } => {
            (a == first_a && b == first_b)
                || (solution.next(a) == first_a && solution.next(b) == first_b)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
