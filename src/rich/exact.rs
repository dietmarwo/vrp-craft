use super::model::protected_load;
use super::*;

pub(super) const MAX_TASKS: usize = 12;
pub(super) const MAX_VEHICLES: usize = 64;
const COST_OVERFLOW: u64 = i64::MAX as u64 + 1;

#[derive(Clone, Copy)]
struct Prefix {
    mask: u64,
    vertex: usize,
    clock: i64,
    nominal: i64,
    protected: Option<i64>,
    travel_cost: Option<i64>,
}

impl Prefix {
    fn extend(self, p: &Problem, task: &Task, mode: &Mode, shift_end: i64) -> Option<i64> {
        let travel = p.time[self.vertex][mode.entry];
        if travel < 0 {
            return None;
        }
        let start = self.clock.checked_add(travel)?.max(task.open);
        if start > task.close {
            return None;
        }
        let departure = start.checked_add(mode.duration)?;
        (departure <= shift_end).then_some(departure)
    }
}

struct Enumeration<'a> {
    problem: &'a Problem,
    vehicle_index: usize,
    eligible: u64,
    budget: &'a mut Budget,
    columns: &'a mut Columns,
    loads: &'a mut [Option<Option<i64>>],
    prune_protected_load: bool,
}

impl Enumeration<'_> {
    fn run(&mut self, prefix: Prefix, route: &mut Route) -> bool {
        let p = self.problem;
        let vehicle = &p.vehicles[self.vehicle_index];
        let mut unvisited = self.eligible & !prefix.mask;
        while unvisited != 0 {
            let task_index = unvisited.trailing_zeros() as usize;
            unvisited &= unvisited - 1;
            let bit = 1 << task_index;
            let task = &p.tasks[task_index];
            let Some(nominal) = prefix.nominal.checked_add(task.demand) else {
                continue;
            };
            if nominal > vehicle.capacity {
                continue;
            }
            for (mode_index, mode) in task.modes.iter().enumerate() {
                if !self.budget.tick() {
                    return false;
                }
                let Some(clock) = prefix.extend(p, task, mode, vehicle.end) else {
                    continue;
                };
                let mut next = Prefix {
                    mask: prefix.mask | bit,
                    vertex: mode.exit,
                    clock,
                    nominal,
                    protected: Some(nominal),
                    travel_cost: if vehicle.rate == 0 {
                        Some(0)
                    } else {
                        prefix
                            .travel_cost
                            .and_then(|cost| cost.checked_add(p.cost[prefix.vertex][mode.entry]))
                            .and_then(|cost| cost.checked_add(mode.cost))
                    },
                };
                route.push(Visit {
                    task: task_index,
                    mode: mode_index,
                });
                if let Some(cached) = self.loads.get_mut(next.mask as usize) {
                    next.protected =
                        *cached.get_or_insert_with(|| protected_load(p, route, nominal));
                }
                self.record(next, route);
                // A nonmetric return leg can become reachable or shorter after more service.
                // Validated demands, deviations and scenario loads are nonnegative.
                // Neither an overloaded protected load nor its overflow can recover.
                let complete = (self.prune_protected_load
                    && next.protected.is_none_or(|load| load > vehicle.capacity))
                    || self.run(next, route);
                route.pop();
                if !complete {
                    return false;
                }
            }
        }
        true
    }

    fn record(&mut self, prefix: Prefix, route: &[Visit]) {
        let p = self.problem;
        let vehicle = &p.vehicles[self.vehicle_index];
        let travel = p.time[prefix.vertex][vehicle.depot];
        if travel < 0 || travel > vehicle.end - prefix.clock {
            return;
        }
        if prefix.protected.is_none_or(|load| load > vehicle.capacity) {
            return;
        }
        let cost = if vehicle.rate == 0 {
            vehicle.fixed as u64
        } else {
            prefix
                .travel_cost
                .and_then(|cost| cost.checked_add(p.cost[prefix.vertex][vehicle.depot]))
                .and_then(|cost| cost.checked_mul(vehicle.rate))
                .and_then(|cost| cost.checked_add(vehicle.fixed))
                .map_or(COST_OVERFLOW, |cost| cost as u64)
        };
        if self
            .columns
            .get(&prefix.mask)
            .is_none_or(|old| cost < old.0)
        {
            self.columns.insert(prefix.mask, (cost, route.to_vec()));
        }
    }
}

#[derive(Clone, Copy)]
struct State {
    cost: u64,
    route_mask: usize,
}

struct Master {
    layers: Vec<Vec<Option<State>>>,
    full: usize,
}

impl Master {
    fn new(task_count: usize) -> Self {
        let mut initial = vec![None; 1 << task_count];
        initial[0] = Some(State {
            cost: 0,
            route_mask: 0,
        });
        Self {
            full: initial.len() - 1,
            layers: vec![initial],
        }
    }

    fn advance(&mut self, columns: &Columns, budget: &mut Budget) -> bool {
        let previous = self.layers.last().unwrap();
        let mut next = vec![None; previous.len()];
        let complete = self.fill_layer(previous, &mut next, columns, budget);
        self.layers.push(next);
        complete
    }

    fn fill_layer(
        &self,
        previous: &[Option<State>],
        next: &mut [Option<State>],
        columns: &Columns,
        budget: &mut Budget,
    ) -> bool {
        for (covered, state) in previous.iter().enumerate() {
            let Some(state) = state else {
                continue;
            };
            if !budget.tick() {
                return false;
            }
            Self::relax(next, covered, state.cost, 0, 0);
            let available = self.full ^ covered;
            if columns.len() < (1usize << available.count_ones()) {
                for (&mask, (cost, _)) in columns {
                    if !budget.tick() {
                        return false;
                    }
                    let subset = mask as usize;
                    if subset & available == subset {
                        Self::relax(next, covered, state.cost, subset, *cost);
                    }
                }
            } else {
                // The switch bounds work when many route columns overlap the covered set.
                let mut subset = available;
                while subset != 0 {
                    if !budget.tick() {
                        return false;
                    }
                    if let Some((cost, _)) = columns.get(&(subset as u64)) {
                        Self::relax(next, covered, state.cost, subset, *cost);
                    }
                    subset = (subset - 1) & available;
                }
            }
        }
        true
    }

    fn relax(
        next: &mut [Option<State>],
        covered: usize,
        prev_cost: u64,
        route_mask: usize,
        route_cost: u64,
    ) {
        // Keep overflow-only coverage distinct from unreachable coverage.
        let cost = prev_cost.saturating_add(route_cost).min(COST_OVERFLOW);
        let slot = &mut next[covered | route_mask];
        if slot.is_none_or(|old| cost < old.cost) {
            *slot = Some(State { cost, route_mask });
        }
    }

    fn candidate(&self) -> Option<State> {
        self.layers.last().unwrap()[self.full]
    }

    fn consider(&self, p: &Problem, best: &mut Best) -> Result<(), String> {
        let Some(cost) = self
            .candidate()
            .and_then(|candidate| i64::try_from(candidate.cost).ok())
        else {
            return Ok(());
        };
        if best.cost.is_some_and(|old| old <= cost) {
            return Ok(());
        }
        let mut plan = vec![Route::new(); p.vehicles.len()];
        let mut covered = self.full;
        for (v, layer) in self.layers.iter().skip(1).enumerate().rev() {
            let chosen = layer[covered].unwrap().route_mask;
            if chosen != 0 {
                plan[v] = best.pool[v][&(chosen as u64)].1.clone();
                covered ^= chosen;
            }
        }
        best.consider(p, &plan);
        if best.cost != Some(cost) {
            return Err("rich route pool plan failed verification".to_owned());
        }
        Ok(())
    }
}

pub(super) fn exact(
    p: &Problem,
    budget: &mut Budget,
    best: &mut Best,
    prove: bool,
) -> Result<bool, String> {
    if p.tasks.len() > MAX_TASKS || p.vehicles.len() > MAX_VEHICLES {
        return Err("rich exact solver supports up to 12 tasks and 64 vehicles".to_owned());
    }
    let mut master = Master::new(p.tasks.len());
    // Protected load depends only on the served task set, so all vehicles
    // and orientations can share the subset results.
    let mut loads = match p.uncertainty {
        Uncertainty::Nominal | Uncertainty::Budgeted { gamma: 0, .. } => Vec::new(),
        _ => vec![None; 1 << p.tasks.len()],
    };
    // Keep the bounded heuristic's established work order.
    let prune_protected_load = prove && !loads.is_empty();
    for (v, vehicle) in p.vehicles.iter().enumerate() {
        let mut routes = Enumeration {
            problem: p,
            vehicle_index: v,
            eligible: {
                p.tasks.iter().enumerate().fold(0, |mask, (index, task)| {
                    if task.eligible.is_empty() || task.eligible.contains(&v) {
                        mask | (1 << index)
                    } else {
                        mask
                    }
                })
            },
            budget,
            columns: &mut best.pool[v],
            loads: &mut loads,
            prune_protected_load,
        };
        let prefix = Prefix {
            mask: 0,
            vertex: vehicle.depot,
            clock: vehicle.start,
            nominal: 0,
            protected: Some(0),
            travel_cost: Some(0),
        };
        if !routes.run(prefix, &mut Route::with_capacity(p.tasks.len())) {
            if let Some((cost, route)) = best.pool[v].get(&(master.full as u64)) {
                if i64::try_from(*cost).is_ok_and(|cost| best.cost.is_none_or(|old| cost < old)) {
                    let mut plan = vec![Route::new(); p.vehicles.len()];
                    plan[v] = route.clone();
                    best.consider(p, &plan);
                }
            }
            return Ok(false);
        }
        let complete = master.advance(&best.pool[v], budget);
        master.consider(p, best)?;
        if !complete {
            return Ok(false);
        }
    }
    if master
        .candidate()
        .is_some_and(|state| state.cost == COST_OVERFLOW)
    {
        return Err("rich exact plan cost overflow".to_owned());
    }
    Ok(true)
}

pub(super) fn recombine(p: &Problem, budget: &mut Budget, best: &mut Best) {
    if best.pool.is_empty() || p.tasks.len() > MAX_TASKS || p.vehicles.len() > MAX_VEHICLES {
        return;
    }
    let mut master = Master::new(p.tasks.len());
    for v in 0..p.vehicles.len() {
        let complete = master.advance(&best.pool[v], budget);
        if master.consider(p, best).is_err() || !complete {
            return;
        }
    }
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
                duration: 0,
            }],
            demand: 1,
            open: 0,
            close: 10,
            eligible: vec![],
        }
    }

    fn vehicle(depot: usize, capacity: i64, fixed: i64) -> Vehicle {
        Vehicle {
            depot,
            capacity,
            fixed,
            rate: 1,
            start: 0,
            end: 10,
        }
    }

    fn visit(task: usize) -> Visit {
        Visit { task, mode: 0 }
    }

    #[test]
    fn prefixes_with_bad_returns_can_extend_to_feasible_routes() {
        for return_leg in [-1, 20] {
            let matrix = vec![vec![0, 1, -1], vec![return_leg, 0, 1], vec![1, -1, 0]];
            let p = Problem {
                cost: matrix.clone(),
                time: matrix,
                tasks: vec![point(1), point(2)],
                vehicles: vec![vehicle(0, 2, 0)],
                uncertainty: Uncertainty::Nominal,
            };
            validate(&p).unwrap();
            let mut budget = Budget::new(&Options::default());
            let mut best = Best::new(&p);

            assert!(exact(&p, &mut budget, &mut best, true).unwrap());
            assert_eq!(best.plan, Some(vec![vec![visit(0), visit(1)]]));
            assert_eq!(best.cost, Some(3));
        }
    }

    #[test]
    fn robust_prefix_pruning_preserves_the_proof_and_reduces_work() {
        let p = Problem {
            cost: vec![vec![0]],
            time: vec![vec![0]],
            tasks: vec![point(0); 4],
            vehicles: vec![vehicle(0, 5, 1), vehicle(0, 6, 1)],
            uncertainty: Uncertainty::Scenarios(vec![vec![2, 3, 2, 3], vec![2, 2, 3, 3]]),
        };
        validate(&p).unwrap();
        let mut exhaustive_budget = Budget::new(&Options::default());
        let mut exhaustive = Best::new(&p);
        assert!(exact(&p, &mut exhaustive_budget, &mut exhaustive, false).unwrap());
        let mut pruned_budget = Budget::new(&Options::default());
        let mut pruned = Best::new(&p);
        assert!(exact(&p, &mut pruned_budget, &mut pruned, true).unwrap());
        assert_eq!(pruned.cost, Some(2));
        assert_eq!(pruned.plan, exhaustive.plan);
        assert!(pruned_budget.used() < exhaustive_budget.used());
    }

    #[test]
    fn master_uses_each_vehicle_and_task_at_most_once() {
        let matrix = vec![vec![0, 1, 1], vec![1, 0, 1], vec![1, 1, 0]];
        let p = Problem {
            cost: matrix.clone(),
            time: matrix,
            tasks: vec![point(1), point(2)],
            vehicles: vec![vehicle(0, 1, 10), vehicle(1, 1, 0), vehicle(1, 1, 0)],
            uncertainty: Uncertainty::Nominal,
        };
        validate(&p).unwrap();
        let mut budget = Budget::new(&Options::default());
        let mut best = Best::new(&p);
        assert!(best.consider(&p, &[vec![visit(0)], vec![visit(1)], vec![]]));
        best.remember(1, &[visit(0)], 0);
        best.remember(2, &[visit(0)], 0);

        recombine(&p, &mut budget, &mut best);
        assert_eq!(
            best.plan,
            Some(vec![vec![], vec![visit(1)], vec![visit(0)]])
        );
        assert_eq!(best.cost, Some(2));
    }

    #[test]
    fn last_unit_of_work_can_complete_a_proof() {
        let p = Problem {
            cost: vec![vec![0]],
            time: vec![vec![0]],
            tasks: vec![point(0)],
            vehicles: vec![vehicle(0, 1, 5)],
            uncertainty: Uncertainty::Nominal,
        };
        let warm = vec![vec![visit(0)]];
        let mut options = Options::default();
        let mut budget = Budget::new(&options);
        let mut best = Best::new(&p);
        assert!(exact(&p, &mut budget, &mut best, true).unwrap());
        let work = budget.used();

        for (max_work, complete) in [(work - 1, false), (work, true)] {
            options.max_work = max_work;
            let mut budget = Budget::new(&options);
            let mut best = Best::new(&p);
            assert!(best.consider(&p, &warm));
            assert_eq!(exact(&p, &mut budget, &mut best, true).unwrap(), complete);
            assert_eq!(best.plan.as_ref(), Some(&warm));
            assert_eq!(budget.used(), max_work);
        }
    }

    #[test]
    fn overflowing_columns_do_not_hide_representable_optima() {
        let mut task = point(0);
        let ordinary = task.modes[0].clone();
        task.modes[0].cost = i64::MAX;
        task.modes.push(ordinary);
        let p = Problem {
            cost: vec![vec![0]],
            time: vec![vec![0]],
            tasks: vec![task],
            vehicles: vec![vehicle(0, 1, 1)],
            uncertainty: Uncertainty::Nominal,
        };
        validate(&p).unwrap();
        let mut budget = Budget::new(&Options::default());
        let mut best = Best::new(&p);

        assert!(exact(&p, &mut budget, &mut best, true).unwrap());
        assert_eq!(best.cost, Some(1));
        assert_eq!(best.plan.unwrap()[0][0].mode, 1);
    }

    #[test]
    fn overflowing_optimum_is_distinct_from_infeasibility() {
        let mut p = Problem {
            cost: vec![vec![0]],
            time: vec![vec![0]],
            tasks: vec![point(0), point(0)],
            vehicles: vec![vehicle(0, 1, i64::MAX), vehicle(0, 1, i64::MAX)],
            uncertainty: Uncertainty::Nominal,
        };
        validate(&p).unwrap();
        let mut budget = Budget::new(&Options::default());
        let mut best = Best::new(&p);
        assert!(exact(&p, &mut budget, &mut best, true)
            .unwrap_err()
            .contains("overflow"));

        p.vehicles[1].fixed = 0;
        let mut budget = Budget::new(&Options::default());
        let mut best = Best::new(&p);
        assert!(exact(&p, &mut budget, &mut best, true).unwrap());
        assert_eq!(best.cost, Some(i64::MAX));
    }
}
