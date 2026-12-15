use super::model::route_cost;
use super::*;

const ATTEMPTS: usize = 24;
const FEASIBILITY_ATTEMPTS: usize = 256;
const REGRET_CANDIDATES: usize = 6;
const REVERSAL_LENGTH: usize = 5;
const REPAIR_EVALUATIONS: u64 = 12_000;

pub(super) fn heuristic(
    p: &Problem,
    seed: u64,
    until_limit: bool,
    budget: &mut Budget,
    best: &mut Best,
) {
    if budget.stopped() || p.tasks.is_empty() {
        return;
    }
    let mut random = Random(seed);
    let mut order: Vec<_> = (0..p.tasks.len()).collect();
    order.sort_unstable_by_key(|&id| {
        let task = &p.tasks[id];
        let eligible = if task.eligible.is_empty() {
            p.vehicles.len()
        } else {
            task.eligible.len()
        };
        (eligible, task.close, task.modes.len(), -task.demand, id)
    });

    if let Some(plan) = best.plan.clone() {
        let work = (budget.remaining_work() / 2).max(1);
        let mut scan = Scan::new(p, budget, best, work);
        if let Ok(mut state) = State::load(plan, &mut scan) {
            improve(&mut state, &mut scan);
        }
    }

    // Small models have a separate route pool and open-prefix fallback. On
    // larger models spend spare work on first feasibility before giving up.
    // With `until_limit` the same schedule simply continues until the budget
    // is spent, so its first attempts match a run without it.
    let mut spent = budget.used();
    for attempt in 0.. {
        let scheduled = attempt < FEASIBILITY_ATTEMPTS
            && (attempt < ATTEMPTS || (best.plan.is_none() && !small(p)));
        if !until_limit && !scheduled {
            break;
        }
        if budget.stopped() || best.cost == Some(0) {
            break;
        }
        // An attempt evaluates at least one insertion unless no vehicle exists.
        if attempt > 0 && budget.used() == spent {
            break;
        }
        spent = budget.used();
        let mut pending = order.clone();
        let mut state = State::empty(p.vehicles.len());
        let work = budget.remaining_work();
        let mut scan = Scan::new(p, budget, best, work);
        if attempt % 3 == 0 {
            if let Some(plan) = scan.best.plan.clone() {
                random.shuffle(&mut pending);
                let remove = (pending.len() / 5).max(2).min(pending.len());
                pending.truncate(remove);
                match State::remove(plan, &mut pending, &mut scan) {
                    Ok(reduced) => state = reduced,
                    Err(Halt) => break,
                }
            } else if attempt > 0 {
                random.shuffle(&mut pending);
            }
        } else if attempt > 1 {
            random.shuffle(&mut pending);
        }
        if !construct(&mut state, pending, attempt % 3 != 0, &mut scan) {
            continue;
        }
        scan.best.consider(p, &state.plan);
        let work = (budget.remaining_work() / 2).max(1);
        let mut scan = Scan::new(p, budget, best, work);
        improve(&mut state, &mut scan);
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

    fn shuffle(&mut self, order: &mut [usize]) {
        for i in (1..order.len()).rev() {
            order.swap(i, (self.next() % (i as u64 + 1)) as usize);
        }
    }
}

struct Halt;

struct Scan<'a> {
    problem: &'a Problem,
    budget: &'a mut Budget,
    best: &'a mut Best,
    end: u64,
}

impl<'a> Scan<'a> {
    fn new(problem: &'a Problem, budget: &'a mut Budget, best: &'a mut Best, work: u64) -> Self {
        let end = budget.used().saturating_add(work);
        Self {
            problem,
            budget,
            best,
            end,
        }
    }

    fn evaluate(&mut self, vehicle: usize, route: &[Visit]) -> Result<Option<i64>, Halt> {
        if self.budget.used() >= self.end || !self.budget.tick() {
            return Err(Halt);
        }
        let cost = route_cost(self.problem, vehicle, route);
        if let Some(cost) = cost {
            self.best.remember(vehicle, route, cost);
        }
        Ok(cost)
    }

    fn available(&self) -> Result<(), Halt> {
        if self.budget.used() >= self.end || self.budget.stopped() {
            return Err(Halt);
        }
        Ok(())
    }
}

struct State {
    plan: Plan,
    costs: Vec<i64>,
}

impl State {
    fn empty(vehicles: usize) -> Self {
        Self {
            plan: vec![Vec::new(); vehicles],
            costs: vec![0; vehicles],
        }
    }

    fn load(plan: Plan, scan: &mut Scan<'_>) -> Result<Self, Halt> {
        let mut costs = vec![0; plan.len()];
        for (vehicle, route) in plan
            .iter()
            .enumerate()
            .filter(|(_, route)| !route.is_empty())
        {
            costs[vehicle] = scan.evaluate(vehicle, route)?.ok_or(Halt)?;
        }
        Ok(Self { plan, costs })
    }

    fn insert(&mut self, task: usize, insertion: Insertion) {
        self.plan[insertion.vehicle].insert(
            insertion.position,
            Visit {
                task,
                mode: insertion.mode,
            },
        );
        self.costs[insertion.vehicle] = insertion.cost;
    }

    fn remove(mut plan: Plan, pending: &mut Vec<usize>, scan: &mut Scan<'_>) -> Result<Self, Halt> {
        let mut removed = vec![false; scan.problem.tasks.len()];
        for &id in pending.iter() {
            removed[id] = true;
        }
        let mut costs = vec![0; plan.len()];
        for (vehicle, route) in plan.iter_mut().enumerate() {
            route.retain(|visit| !removed[visit.task]);
            if route.is_empty() {
                continue;
            }
            match scan.evaluate(vehicle, route)? {
                Some(cost) => costs[vehicle] = cost,
                None => pending.extend(route.drain(..).map(|visit| visit.task)),
            }
        }
        Ok(Self { plan, costs })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Insertion {
    delta: i128,
    vehicle: usize,
    position: usize,
    mode: usize,
    cost: i64,
}

#[derive(Default)]
struct Choices {
    first: Option<Insertion>,
    second: Option<Insertion>,
}

impl Choices {
    fn add(&mut self, insertion: Insertion) {
        match self.first {
            None => self.first = Some(insertion),
            Some(first) if insertion < first => {
                if insertion.vehicle != first.vehicle {
                    self.second = Some(first);
                }
                self.first = Some(insertion);
            }
            Some(first)
                if insertion.vehicle != first.vehicle
                    && self.second.is_none_or(|second| insertion < second) =>
            {
                self.second = Some(insertion);
            }
            _ => {}
        }
    }

    fn regret(&self) -> i128 {
        match (self.first, self.second) {
            (Some(first), Some(second)) => second.delta - first.delta,
            (Some(_), None) => i128::MAX,
            (None, _) => 0,
        }
    }
}

fn insertions(
    state: &State,
    task: usize,
    scan: &mut Scan<'_>,
    choices: &mut Choices,
) -> Result<(), Halt> {
    let data = &scan.problem.tasks[task];
    let count = if data.eligible.is_empty() {
        state.plan.len()
    } else {
        data.eligible.len()
    };
    for index in 0..count {
        let vehicle = data.eligible.get(index).copied().unwrap_or(index);
        let mut route = state.plan[vehicle].clone();
        for position in 0..=route.len() {
            route.insert(position, Visit { task, mode: 0 });
            for mode in 0..data.modes.len() {
                route[position].mode = mode;
                if let Some(cost) = scan.evaluate(vehicle, &route)? {
                    choices.add(Insertion {
                        delta: i128::from(cost) - i128::from(state.costs[vehicle]),
                        vehicle,
                        position,
                        mode,
                        cost,
                    });
                }
            }
            route.remove(position);
        }
    }
    Ok(())
}

fn construct(
    state: &mut State,
    mut pending: Vec<usize>,
    regret: bool,
    scan: &mut Scan<'_>,
) -> bool {
    let sample = if regret { REGRET_CANDIDATES } else { 1 };
    while !pending.is_empty() {
        let mut selected = None;
        let mut interrupted = false;
        for (index, &task) in pending.iter().enumerate() {
            if index >= sample && selected.is_some() {
                break;
            }
            let mut choices = Choices::default();
            interrupted = insertions(state, task, scan, &mut choices).is_err();
            if let Some(insertion) = choices.first {
                let priority = choices.regret();
                if selected.is_none_or(|(_, current, _)| priority > current) {
                    selected = Some((index, priority, insertion));
                }
            }
            if interrupted {
                break;
            }
        }
        if let Some((index, _, insertion)) = selected {
            state.insert(pending.remove(index), insertion);
        } else if !interrupted {
            // Limit this repair so later constructions can still try a different order.
            let end = scan.end;
            scan.end = end.min(scan.budget.used().saturating_add(REPAIR_EVALUATIONS));
            let repaired = eject_and_insert(state, &pending, scan);
            scan.end = end;
            let Ok(Some(index)) = repaired else {
                return false;
            };
            pending.remove(index);
        }
        if interrupted && !pending.is_empty() {
            return false;
        }
    }
    true
}

fn eject_and_insert(
    state: &mut State,
    pending: &[usize],
    scan: &mut Scan<'_>,
) -> Result<Option<usize>, Halt> {
    let p = scan.problem;
    for (index, &task) in pending.iter().enumerate() {
        let visit = Visit { task, mode: 0 };
        for vehicle in 0..state.plan.len() {
            if !can_serve(p, vehicle, visit) {
                continue;
            }
            for remove in 0..state.plan[vehicle].len() {
                let mut route = state.plan[vehicle].clone();
                let evicted = route.remove(remove).task;
                for position in 0..=route.len() {
                    route.insert(position, visit);
                    for mode in 0..p.tasks[task].modes.len() {
                        route[position].mode = mode;
                        let Some(cost) = scan.evaluate(vehicle, &route)? else {
                            continue;
                        };
                        let original = std::mem::replace(&mut state.plan[vehicle], route);
                        let old_cost = std::mem::replace(&mut state.costs[vehicle], cost);
                        let mut choices = Choices::default();
                        let reinsertion = insertions(state, evicted, scan, &mut choices);
                        if let Some(insertion) = choices.first {
                            state.insert(evicted, insertion);
                            return Ok(Some(index));
                        }
                        route = std::mem::replace(&mut state.plan[vehicle], original);
                        state.costs[vehicle] = old_cost;
                        reinsertion?;
                    }
                    route.remove(position);
                }
            }
        }
    }
    Ok(None)
}

struct UpdatedRoute {
    vehicle: usize,
    route: Route,
    cost: i64,
}

impl UpdatedRoute {
    fn apply(self, state: &mut State) {
        state.plan[self.vehicle] = self.route;
        state.costs[self.vehicle] = self.cost;
    }
}

#[derive(Default)]
struct Improvement {
    delta: i128,
    routes: Option<(UpdatedRoute, Option<UpdatedRoute>)>,
}

impl Improvement {
    fn consider(
        &mut self,
        state: &State,
        scan: &mut Scan<'_>,
        vehicle: usize,
        route: &[Visit],
        second: Option<(usize, &[Visit])>,
    ) -> Result<(), Halt> {
        let Some(cost) = scan.evaluate(vehicle, route)? else {
            return Ok(());
        };
        let mut delta = i128::from(cost) - i128::from(state.costs[vehicle]);
        let mut second_cost = 0;
        if let Some((other, other_route)) = second {
            let Some(cost) = scan.evaluate(other, other_route)? else {
                return Ok(());
            };
            second_cost = cost;
            delta += i128::from(cost) - i128::from(state.costs[other]);
        }
        if delta < self.delta {
            self.delta = delta;
            self.routes = Some((
                UpdatedRoute {
                    vehicle,
                    route: route.to_vec(),
                    cost,
                },
                second.map(|(vehicle, route)| UpdatedRoute {
                    vehicle,
                    route: route.to_vec(),
                    cost: second_cost,
                }),
            ));
        }
        Ok(())
    }
}

fn improve(state: &mut State, scan: &mut Scan<'_>) {
    while scan.budget.used() < scan.end && !scan.budget.stopped() {
        let mut best = Improvement::default();
        let completed = neighbors(state, scan, &mut best).is_ok();
        let Some((first, second)) = best.routes else {
            return;
        };
        first.apply(state);
        if let Some(second) = second {
            second.apply(state);
        }
        scan.best.consider(scan.problem, &state.plan);
        if !completed {
            return;
        }
    }
}

fn neighbors(state: &State, scan: &mut Scan<'_>, best: &mut Improvement) -> Result<(), Halt> {
    directions_and_reversals(state, scan, best)?;
    relocations(state, scan, best)?;
    exchanges(state, scan, best)
}

fn directions_and_reversals(
    state: &State,
    scan: &mut Scan<'_>,
    best: &mut Improvement,
) -> Result<(), Halt> {
    let p = scan.problem;
    for (vehicle, original) in state.plan.iter().enumerate() {
        let mut route = original.clone();
        for (index, visit) in original.iter().enumerate() {
            for mode in 0..p.tasks[visit.task].modes.len() {
                if mode != visit.mode {
                    route[index].mode = mode;
                    best.consider(state, scan, vehicle, &route, None)?;
                }
            }
            route[index].mode = visit.mode;
        }
        for start in 0..route.len() {
            let limit = route.len().min(start + REVERSAL_LENGTH);
            for end in start + 2..=limit {
                route[start..end].reverse();
                best.consider(state, scan, vehicle, &route, None)?;
                let mut changed = false;
                for visit in &mut route[start..end] {
                    let modes = &p.tasks[visit.task].modes;
                    let mode = &modes[visit.mode];
                    if mode.entry != mode.exit {
                        if let Some(reverse) = modes.iter().position(|candidate| {
                            candidate.entry == mode.exit && candidate.exit == mode.entry
                        }) {
                            visit.mode = reverse;
                            changed = true;
                        }
                    }
                }
                if changed {
                    best.consider(state, scan, vehicle, &route, None)?;
                }
                route[start..end].copy_from_slice(&original[start..end]);
            }
        }
    }
    Ok(())
}

fn can_serve(p: &Problem, vehicle: usize, visit: Visit) -> bool {
    let eligible = &p.tasks[visit.task].eligible;
    eligible.is_empty() || eligible.contains(&vehicle)
}

fn relocations(state: &State, scan: &mut Scan<'_>, best: &mut Improvement) -> Result<(), Halt> {
    let p = scan.problem;
    for (source, route) in state.plan.iter().enumerate() {
        for (index, &visit) in route.iter().enumerate() {
            scan.available()?;
            let mut reduced = route.clone();
            reduced.remove(index);
            for (target, target_route) in state.plan.iter().enumerate() {
                if !can_serve(p, target, visit) {
                    continue;
                }
                let mut candidate = if source == target {
                    reduced.clone()
                } else {
                    target_route.clone()
                };
                for position in 0..=candidate.len() {
                    if source == target && position == index {
                        continue;
                    }
                    candidate.insert(position, visit);
                    for mode in 0..p.tasks[visit.task].modes.len() {
                        candidate[position].mode = mode;
                        let second = (source != target).then_some((source, reduced.as_slice()));
                        best.consider(state, scan, target, &candidate, second)?;
                    }
                    candidate.remove(position);
                }
            }
        }
    }
    Ok(())
}

fn exchanges(state: &State, scan: &mut Scan<'_>, best: &mut Improvement) -> Result<(), Halt> {
    let p = scan.problem;
    let active: Vec<_> = state
        .plan
        .iter()
        .enumerate()
        .filter(|(_, route)| !route.is_empty())
        .collect();
    for (offset, &(first, route)) in active.iter().enumerate() {
        for &(second, other) in &active[offset..] {
            scan.available()?;
            let mut candidate = route.clone();
            let mut other_candidate = other.clone();
            for (i, &a) in route.iter().enumerate() {
                let start = if first == second { i + 1 } else { 0 };
                for (j, &b) in other.iter().enumerate().skip(start) {
                    if !can_serve(p, first, b) || !can_serve(p, second, a) {
                        continue;
                    }
                    candidate[i] = b;
                    for b_mode in 0..p.tasks[b.task].modes.len() {
                        candidate[i].mode = b_mode;
                        for a_mode in 0..p.tasks[a.task].modes.len() {
                            let moved = Visit {
                                task: a.task,
                                mode: a_mode,
                            };
                            if first == second {
                                candidate[j] = moved;
                                best.consider(state, scan, first, &candidate, None)?;
                            } else {
                                other_candidate[j] = moved;
                                best.consider(
                                    state,
                                    scan,
                                    first,
                                    &candidate,
                                    Some((second, &other_candidate)),
                                )?;
                            }
                        }
                    }
                    if first == second {
                        candidate[j] = b;
                    } else {
                        other_candidate[j] = b;
                    }
                    candidate[i] = a;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(vertex: usize) -> Task {
        Task {
            modes: vec![Mode {
                entry: vertex,
                exit: vertex,
                cost: 0,
                duration: 1,
            }],
            demand: 2,
            open: 0,
            close: 100,
            eligible: Vec::new(),
        }
    }

    fn vehicle(depot: usize, fixed: i64, rate: i64) -> Vehicle {
        Vehicle {
            depot,
            capacity: 3,
            fixed,
            rate,
            start: 0,
            end: 100,
        }
    }

    fn run(problem: &Problem, warm: Option<&[Route]>, work: u64) -> (Best, u64) {
        let options = Options {
            seed: 42,
            max_work: work,
            ..Options::default()
        };
        let mut budget = Budget::new(&options);
        let mut best = Best::new(problem);
        if let Some(warm) = warm {
            assert!(best.consider(problem, warm));
        }
        heuristic(problem, options.seed, false, &mut budget, &mut best);
        (best, budget.used())
    }

    #[test]
    fn changes_arc_direction_from_a_checked_warm_start() {
        let matrix = vec![vec![0, 10, 1], vec![1, 0, 1], vec![10, 1, 0]];
        let mut task = point(1);
        task.open = 5;
        task.modes = vec![
            Mode {
                entry: 1,
                exit: 2,
                cost: 2,
                duration: 1,
            },
            Mode {
                entry: 2,
                exit: 1,
                cost: 2,
                duration: 1,
            },
        ];
        let problem = Problem {
            cost: matrix.clone(),
            time: matrix,
            tasks: vec![task],
            vehicles: vec![vehicle(0, 0, 1)],
            uncertainty: Uncertainty::Nominal,
        };
        let warm = vec![vec![Visit { task: 0, mode: 0 }]];
        let (initial, work) = run(&problem, Some(&warm), 0);
        assert_eq!(work, 0);
        assert_eq!(initial.plan.as_ref(), Some(&warm));
        let (best, _) = run(&problem, Some(&warm), 10);
        assert_eq!(best.cost, Some(4));
        let result = best.plan.unwrap();
        assert_eq!(result[0][0].mode, 1);
        assert_eq!(
            check(&problem, &result).unwrap().routes[0].stops[0].start,
            5
        );
    }

    #[test]
    fn exchanges_between_saturated_vehicle_types_and_replays_work() {
        let matrix = vec![vec![0, 10], vec![10, 0]];
        let problem = Problem {
            cost: matrix.clone(),
            time: matrix,
            tasks: vec![point(0), point(1)],
            vehicles: vec![vehicle(0, 1, 1), vehicle(1, 2, 2)],
            uncertainty: Uncertainty::Budgeted {
                gamma: 1,
                deviations: vec![1, 1],
            },
        };
        let warm = vec![
            vec![Visit { task: 1, mode: 0 }],
            vec![Visit { task: 0, mode: 0 }],
        ];
        let (best, spent) = run(&problem, Some(&warm), 18);
        let (replay, replay_spent) = run(&problem, Some(&warm), 18);
        assert_eq!((best.cost, spent), (replay.cost, replay_spent));
        assert_eq!(best.plan, replay.plan);
        assert!(spent <= 18);
        assert_eq!(best.cost, Some(3));
        assert_eq!(check(&problem, &best.plan.unwrap()).unwrap().cost, 3);
    }

    #[test]
    fn construction_ejects_a_blocker_to_fit_the_last_task() {
        let mut tasks = vec![point(0), point(0), point(0)];
        tasks[0].demand = 1;
        tasks[1].eligible = vec![1];
        tasks[2].demand = 3;
        tasks[2].eligible = vec![0];
        let problem = Problem {
            cost: vec![vec![0]],
            time: vec![vec![0]],
            tasks,
            vehicles: vec![vehicle(0, 1, 1), vehicle(0, 2, 1)],
            uncertainty: Uncertainty::Nominal,
        };
        let options = Options {
            max_work: 30,
            ..Options::default()
        };
        let mut budget = Budget::new(&options);
        let mut best = Best::new(&problem);
        let mut scan = Scan::new(&problem, &mut budget, &mut best, 30);
        let mut state = State::empty(2);
        assert!(construct(&mut state, vec![0, 1, 2], false, &mut scan));
        assert_eq!(state.plan[0], vec![Visit { task: 2, mode: 0 }]);
        assert_eq!(check(&problem, &state.plan).unwrap().cost, 3);
    }
}
