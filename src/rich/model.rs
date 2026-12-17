use std::collections::HashSet;
use std::fmt;

/// A point service or an oriented traversal, from entry to exit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mode {
    pub entry: usize,
    pub exit: usize,
    pub cost: i64,
    pub duration: i64,
}

/// A mandatory service, with an inclusive window on its start time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub modes: Vec<Mode>,
    pub demand: i64,
    pub open: i64,
    pub close: i64,
    /// Eligible vehicle indices. An empty list permits every vehicle.
    pub eligible: Vec<usize>,
}

/// One available vehicle. An active trip pays `fixed` plus `rate` times travel and service cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vehicle {
    pub depot: usize,
    pub capacity: i64,
    pub fixed: i64,
    pub rate: i64,
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Uncertainty {
    Nominal,
    /// Protect against the largest `gamma` deviations on each route.
    Budgeted {
        gamma: usize,
        deviations: Vec<i64>,
    },
    /// Each scenario contains the full load of each task. Nominal demand is also enforced.
    Scenarios(Vec<Vec<i64>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Deadhead costs, with `-1` for unreachable transitions.
    pub cost: Vec<Vec<i64>>,
    /// Deadhead travel times for the same directed transitions as `cost`.
    pub time: Vec<Vec<i64>>,
    pub tasks: Vec<Task>,
    pub vehicles: Vec<Vehicle>,
    pub uncertainty: Uncertainty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Visit {
    pub task: usize,
    pub mode: usize,
}

pub type Route = Vec<Visit>;
/// Routes are indexed by vehicle, with an empty route for each idle vehicle.
pub type Plan = Vec<Route>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub arrival: i64,
    pub start: i64,
    pub departure: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteInfo {
    pub cost: i64,
    pub nominal: i64,
    /// The largest load the route must carry under the selected uncertainty model.
    pub load: i64,
    pub finish: i64,
    pub stops: Vec<Stop>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audit {
    pub cost: i64,
    pub routes: Vec<RouteInfo>,
}

/// Validate the instance data without requiring that any feasible plan exists.
pub fn validate(p: &Problem) -> Result<(), String> {
    let vertices = p.cost.len();
    if p.time.len() != vertices
        || p.cost.iter().any(|row| row.len() != vertices)
        || p.time.iter().any(|row| row.len() != vertices)
    {
        return Err("cost and time must be square matrices of equal size".into());
    }
    for (from, (costs, times)) in p.cost.iter().zip(&p.time).enumerate() {
        for (to, (&cost, &time)) in costs.iter().zip(times).enumerate() {
            if from == to && (cost != 0 || time != 0) {
                return Err(format!("cost and time must be zero on diagonal {from}"));
            }
            if cost < -1 || time < -1 || (cost == -1) != (time == -1) {
                return Err(format!(
                    "invalid cost and time for transition {from} to {to}"
                ));
            }
        }
    }
    for (i, v) in p.vehicles.iter().enumerate() {
        if v.depot >= vertices {
            return Err(format!("vehicle {i} depot is out of range"));
        }
        if v.capacity < 0 || v.fixed < 0 || v.rate < 0 || v.start < 0 || v.end < v.start {
            return Err(format!("invalid capacity, cost or shift for vehicle {i}"));
        }
    }
    for (i, task) in p.tasks.iter().enumerate() {
        if task.demand < 0 || task.open < 0 || task.close < task.open {
            return Err(format!("invalid demand or time window for task {i}"));
        }
        if task.modes.is_empty() {
            return Err(format!("task {i} must have at least one mode"));
        }
        for (j, mode) in task.modes.iter().enumerate() {
            if mode.entry >= vertices || mode.exit >= vertices {
                return Err(format!("task {i} mode {j} vertex is out of range"));
            }
            if mode.cost < 0 || mode.duration < 0 {
                return Err(format!("task {i} mode {j} has negative cost or duration"));
            }
        }
        let mut eligible = HashSet::with_capacity(task.eligible.len());
        for &v in &task.eligible {
            if v >= p.vehicles.len() {
                return Err(format!("task {i} eligible vehicle {v} is out of range"));
            }
            if !eligible.insert(v) {
                return Err(format!("task {i} repeats eligible vehicle {v}"));
            }
        }
    }

    let valid_loads = |loads: &[i64]| loads.len() == p.tasks.len() && loads.iter().all(|&x| x >= 0);
    match &p.uncertainty {
        Uncertainty::Nominal => {}
        Uncertainty::Budgeted { deviations, .. } => {
            if !valid_loads(deviations) {
                return Err("budgeted uncertainty needs one nonnegative deviation per task".into());
            }
        }
        Uncertainty::Scenarios(scenarios) => {
            for (i, loads) in scenarios.iter().enumerate() {
                if !valid_loads(loads) {
                    return Err(format!("scenario {i} needs one nonnegative load per task"));
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug)]
enum RouteError {
    Vehicle(usize),
    Task(usize),
    Mode(usize, usize),
    Eligibility(usize, usize),
    Unreachable(usize, usize),
    Window(usize),
    Shift,
    Capacity,
    TimeOverflow,
    LoadOverflow,
    CostOverflow,
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Vehicle(v) => write!(f, "vehicle {v} is out of range"),
            Self::Task(task) => write!(f, "task {task} is out of range"),
            Self::Mode(task, mode) => write!(f, "mode {mode} is out of range for task {task}"),
            Self::Eligibility(task, vehicle) => {
                write!(f, "vehicle {vehicle} is not eligible for task {task}")
            }
            Self::Unreachable(from, to) => write!(f, "transition {from} to {to} is unreachable"),
            Self::Window(task) => write!(f, "task {task} cannot start within its time window"),
            Self::Shift => f.write_str("trip exceeds the vehicle shift"),
            Self::Capacity => f.write_str("route load exceeds vehicle capacity"),
            Self::TimeOverflow => f.write_str("route time overflow"),
            Self::LoadOverflow => f.write_str("route load overflow"),
            Self::CostOverflow => f.write_str("route cost overflow"),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ScenarioDelta<'a> {
    pub totals: &'a [i64],
    pub removed: Option<usize>,
    pub added: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) enum LoadDelta<'a> {
    Scenarios(ScenarioDelta<'a>),
    Budgeted { protected_deviation: i128 },
}

fn route_load(
    p: &Problem,
    route: &[Visit],
    nominal: i64,
    delta: Option<LoadDelta<'_>>,
) -> Result<i64, RouteError> {
    let add = |total: i64, quantity| total.checked_add(quantity).ok_or(RouteError::LoadOverflow);
    match &p.uncertainty {
        Uncertainty::Nominal | Uncertainty::Budgeted { gamma: 0, .. } => Ok(nominal),
        Uncertainty::Budgeted { .. } if matches!(delta, Some(LoadDelta::Budgeted { .. })) => {
            let Some(LoadDelta::Budgeted {
                protected_deviation,
            }) = delta
            else {
                unreachable!()
            };
            i64::try_from(i128::from(nominal) + protected_deviation)
                .map_err(|_| RouteError::LoadOverflow)
        }
        Uncertainty::Budgeted { gamma, deviations } if *gamma >= route.len() => route
            .iter()
            .try_fold(nominal, |total, visit| add(total, deviations[visit.task])),
        Uncertainty::Budgeted {
            gamma: 1,
            deviations,
        } => {
            let largest = route.iter().map(|visit| deviations[visit.task]).max();
            add(nominal, largest.unwrap_or(0))
        }
        Uncertainty::Budgeted { gamma, deviations } => {
            let mut loads: Vec<_> = route.iter().map(|visit| deviations[visit.task]).collect();
            loads.select_nth_unstable_by(*gamma, |a, b| b.cmp(a));
            loads[..*gamma].iter().copied().try_fold(nominal, add)
        }
        Uncertainty::Scenarios(scenarios) => {
            let mut load = nominal;
            for (index, scenario) in scenarios.iter().enumerate() {
                let total = if let Some(LoadDelta::Scenarios(delta)) = delta {
                    let old = delta.totals[index];
                    let removed = delta.removed.map_or(0, |task| scenario[task]);
                    let added = delta.added.map_or(0, |task| scenario[task]);
                    add(old - removed, added)?
                } else {
                    route
                        .iter()
                        .try_fold(0, |total, visit| add(total, scenario[visit.task]))?
                };
                load = load.max(total);
            }
            Ok(load)
        }
    }
}

fn evaluate<const STOPS: bool>(
    p: &Problem,
    v: usize,
    route: &[Visit],
    delta: Option<LoadDelta<'_>>,
) -> Result<RouteInfo, RouteError> {
    let vehicle = p.vehicles.get(v).ok_or(RouteError::Vehicle(v))?;
    let mut info = RouteInfo {
        cost: 0,
        nominal: 0,
        load: 0,
        finish: vehicle.start,
        stops: if STOPS {
            Vec::with_capacity(route.len())
        } else {
            Vec::new()
        },
    };
    if route.is_empty() {
        return Ok(info);
    }

    let mut vertex = vehicle.depot;
    let mut unscaled_cost = Some(0_i64);
    for &Visit { task: i, mode: j } in route {
        let task = p.tasks.get(i).ok_or(RouteError::Task(i))?;
        let mode = task.modes.get(j).ok_or(RouteError::Mode(i, j))?;
        if !task.eligible.is_empty() && !task.eligible.contains(&v) {
            return Err(RouteError::Eligibility(i, v));
        }
        let travel = p.time[vertex][mode.entry];
        if travel == -1 {
            return Err(RouteError::Unreachable(vertex, mode.entry));
        }
        let arrival = info
            .finish
            .checked_add(travel)
            .ok_or(RouteError::TimeOverflow)?;
        let start = arrival.max(task.open);
        if start > task.close {
            return Err(RouteError::Window(i));
        }
        let departure = start
            .checked_add(mode.duration)
            .ok_or(RouteError::TimeOverflow)?;
        if departure > vehicle.end {
            return Err(RouteError::Shift);
        }
        if STOPS {
            info.stops.push(Stop {
                arrival,
                start,
                departure,
            });
        }
        info.finish = departure;
        info.nominal = info
            .nominal
            .checked_add(task.demand)
            .ok_or(RouteError::LoadOverflow)?;
        if info.nominal > vehicle.capacity {
            return Err(RouteError::Capacity);
        }
        if vehicle.rate != 0 {
            unscaled_cost = unscaled_cost
                .and_then(|cost| cost.checked_add(p.cost[vertex][mode.entry]))
                .and_then(|cost| cost.checked_add(mode.cost));
        }
        vertex = mode.exit;
    }

    let travel = p.time[vertex][vehicle.depot];
    if travel == -1 {
        return Err(RouteError::Unreachable(vertex, vehicle.depot));
    }
    info.finish = info
        .finish
        .checked_add(travel)
        .ok_or(RouteError::TimeOverflow)?;
    if info.finish > vehicle.end {
        return Err(RouteError::Shift);
    }
    info.load = route_load(p, route, info.nominal, delta)?;
    if info.load > vehicle.capacity {
        return Err(RouteError::Capacity);
    }

    // Classify objective overflow only after checking feasibility.
    info.cost = if vehicle.rate == 0 {
        vehicle.fixed
    } else {
        unscaled_cost
            .and_then(|cost| cost.checked_add(p.cost[vertex][vehicle.depot]))
            .and_then(|cost| cost.checked_mul(vehicle.rate))
            .and_then(|cost| cost.checked_add(vehicle.fixed))
            .ok_or(RouteError::CostOverflow)?
    };
    Ok(info)
}

/// Evaluate one vehicle's closed trip, including an audit of service starts and departures.
pub fn evaluate_route(p: &Problem, v: usize, route: &[Visit]) -> Result<RouteInfo, String> {
    validate(p)?;
    let mut seen = HashSet::with_capacity(route.len().min(p.tasks.len()));
    for visit in route {
        if visit.task >= p.tasks.len() {
            return Err(RouteError::Task(visit.task).to_string());
        }
        if !seen.insert(visit.task) {
            return Err(format!("task {} is visited more than once", visit.task));
        }
    }
    evaluate::<true>(p, v, route, None).map_err(|err| err.to_string())
}

/// Evaluate an internal candidate from a validated instance with unique task visits.
pub(super) fn route_cost_with_delta(
    p: &Problem,
    v: usize,
    route: &[Visit],
    delta: Option<LoadDelta<'_>>,
) -> Option<i64> {
    evaluate::<false>(p, v, route, delta)
        .ok()
        .map(|info| info.cost)
}

/// Protected load of an exact-search prefix whose nominal load was checked.
pub(super) fn protected_load(p: &Problem, route: &[Visit], nominal: i64) -> Option<i64> {
    route_load(p, route, nominal, None).ok()
}

/// Check a full plan for exact task coverage, feasible routes and total cost.
pub fn check(p: &Problem, plan: &[Route]) -> Result<Audit, String> {
    validate(p)?;
    check_validated(p, plan)
}

/// Audit coverage and routes after instance validation.
pub(super) fn check_validated(p: &Problem, plan: &[Route]) -> Result<Audit, String> {
    if plan.len() != p.vehicles.len() {
        return Err(format!(
            "plan needs one route per vehicle (expected {})",
            p.vehicles.len()
        ));
    }
    let mut seen = vec![false; p.tasks.len()];
    let mut routes = Vec::with_capacity(plan.len());
    let mut cost = 0_i64;
    for (v, route) in plan.iter().enumerate() {
        for visit in route {
            let covered = seen
                .get_mut(visit.task)
                .ok_or_else(|| RouteError::Task(visit.task).to_string())?;
            if *covered {
                return Err(format!("task {} is visited more than once", visit.task));
            }
            *covered = true;
        }
        let info =
            evaluate::<true>(p, v, route, None).map_err(|err| format!("vehicle {v}: {err}"))?;
        cost = cost.checked_add(info.cost).ok_or("plan cost overflow")?;
        routes.push(info);
    }
    if let Some(missing) = seen.iter().position(|covered| !covered) {
        return Err(format!("task {missing} is missing from the plan"));
    }
    Ok(Audit { cost, routes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem() -> Problem {
        let task = Task {
            modes: vec![Mode {
                entry: 1,
                exit: 2,
                cost: 5,
                duration: 3,
            }],
            demand: 2,
            open: 7,
            close: 7,
            eligible: vec![0],
        };
        let vehicle = Vehicle {
            depot: 0,
            capacity: 2,
            fixed: 11,
            rate: 2,
            start: 2,
            end: 14,
        };
        Problem {
            cost: vec![vec![0, 2, 80], vec![10, 0, 0], vec![3, 40, 0]],
            time: vec![vec![0, 3, 80], vec![10, 0, 0], vec![4, 40, 0]],
            tasks: vec![task],
            vehicles: vec![vehicle.clone(), vehicle],
            uncertainty: Uncertainty::Nominal,
        }
    }

    fn visit(task: usize) -> Visit {
        Visit { task, mode: 0 }
    }

    #[test]
    fn check_uses_service_exit_waiting_and_inclusive_bounds() {
        let p = problem();
        let plan = vec![vec![visit(0)], vec![]];
        let audit = check(&p, &plan).unwrap();
        assert_eq!(audit.cost, 31);
        assert_eq!(
            audit.routes[0],
            RouteInfo {
                cost: 31,
                nominal: 2,
                load: 2,
                finish: 14,
                stops: vec![Stop {
                    arrival: 5,
                    start: 7,
                    departure: 10
                }],
            }
        );
        assert_eq!(
            audit.routes[1],
            RouteInfo {
                cost: 0,
                nominal: 0,
                load: 0,
                finish: 2,
                stops: vec![],
            }
        );
        assert_eq!(
            route_cost_with_delta(&p, 0, &plan[0], None),
            Some(audit.cost)
        );
        assert!(evaluate_route(&p, 1, &plan[0]).is_err());
        assert!(check(&p, &[vec![visit(0)]]).is_err());
        assert!(check(&p, &[vec![], vec![]]).is_err());
        assert!(check(&p, &[vec![visit(0)], vec![visit(0)]])
            .unwrap_err()
            .contains("more than once"));
        assert!(evaluate_route(&p, 0, &[visit(0), visit(0)])
            .unwrap_err()
            .contains("more than once"));
        assert!(evaluate_route(&p, 0, &[visit(1)]).is_err());
        assert!(evaluate_route(&p, 0, &[Visit { task: 0, mode: 1 }]).is_err());
    }

    #[test]
    fn check_rejects_late_and_unreachable_returns() {
        let mut p = problem();
        p.vehicles[0].end = 13;
        assert!(evaluate_route(&p, 0, &[visit(0)])
            .unwrap_err()
            .contains("shift"));
        p.vehicles[0].end = 14;
        p.cost[2][0] = -1;
        p.time[2][0] = -1;
        assert!(evaluate_route(&p, 0, &[visit(0)])
            .unwrap_err()
            .contains("unreachable"));
        p.time[2][0] = 4;
        assert!(validate(&p).is_err());
        p.cost[2][0] = 3;
        p.time[2].pop();
        assert!(evaluate_route(&p, 0, &[visit(0)]).is_err());
    }

    #[test]
    fn check_protects_against_highest_deviations_and_full_scenarios() {
        let mut p = problem();
        p.tasks[0].modes[0].entry = 0;
        p.tasks[0].modes[0].exit = 0;
        p.tasks[0].modes[0].duration = 0;
        p.tasks = vec![p.tasks[0].clone(); 4];
        p.vehicles[0].capacity = 18;
        let route = vec![visit(0), visit(1), visit(3)];

        for (gamma, load) in [(0, 6), (1, 13), (2, 17), (3, 18), (usize::MAX, 18)] {
            p.uncertainty = Uncertainty::Budgeted {
                gamma,
                deviations: vec![4, 1, 20, 7],
            };
            let info = evaluate_route(&p, 0, &route).unwrap();
            assert_eq!(info.nominal, 6);
            assert_eq!(info.load, load);
        }
        p.vehicles[0].capacity = 17;
        assert_eq!(route_cost_with_delta(&p, 0, &route, None), None);

        p.uncertainty = Uncertainty::Scenarios(vec![vec![0, 3, 90, 0], vec![2, 10, 90, 5]]);
        assert_eq!(evaluate_route(&p, 0, &route).unwrap().load, 17);
        p.uncertainty = Uncertainty::Scenarios(vec![vec![0, 0, 0, 0]]);
        assert_eq!(evaluate_route(&p, 0, &route).unwrap().load, 6);
        p.uncertainty = Uncertainty::Scenarios(vec![vec![0, 0, -1, 0]]);
        assert!(validate(&p).is_err());
        p.uncertainty = Uncertainty::Budgeted {
            gamma: 0,
            deviations: vec![],
        };
        assert!(validate(&p).is_err());
    }

    #[test]
    fn scenario_delta_preserves_the_nominal_floor_and_load_overflow() {
        let mut p = problem();
        p.tasks = vec![p.tasks[0].clone(); 3];
        p.uncertainty = Uncertainty::Scenarios(vec![vec![i64::MAX, 1, 0]; 32]);
        let totals = [i64::MAX; 32];
        let addition = ScenarioDelta {
            totals: &totals,
            removed: None,
            added: Some(1),
        };
        let both = [visit(0), visit(1)];
        assert!(matches!(
            route_load(&p, &both, 2, Some(LoadDelta::Scenarios(addition))),
            Err(RouteError::LoadOverflow)
        ));
        assert!(matches!(
            route_load(&p, &both, 2, None),
            Err(RouteError::LoadOverflow)
        ));

        let replacement = ScenarioDelta {
            totals: &totals,
            removed: Some(0),
            added: Some(2),
        };
        assert_eq!(
            route_load(&p, &[visit(2)], 2, Some(LoadDelta::Scenarios(replacement))).unwrap(),
            2
        );
        assert_eq!(route_load(&p, &[visit(2)], 2, None).unwrap(), 2);
    }

    #[test]
    fn check_rejects_overflow_and_preserves_zero_rate() {
        let mut p = problem();
        let route = [visit(0)];
        p.tasks[0].modes[0].cost = i64::MAX;
        assert!(evaluate_route(&p, 0, &route)
            .unwrap_err()
            .contains("cost overflow"));
        assert!(matches!(
            evaluate::<false>(&p, 0, &route, None),
            Err(RouteError::CostOverflow)
        ));
        p.vehicles[0].capacity = 1;
        assert!(matches!(
            evaluate::<false>(&p, 0, &route, None),
            Err(RouteError::Capacity)
        ));
        p.vehicles[0].capacity = 2;
        p.vehicles[0].rate = 0;
        assert_eq!(evaluate_route(&p, 0, &route).unwrap().cost, 11);
        p.tasks[0].modes[0].duration = i64::MAX;
        assert!(evaluate_route(&p, 0, &route)
            .unwrap_err()
            .contains("time overflow"));
        p.tasks[0].modes[0].duration = 3;
        p.uncertainty = Uncertainty::Budgeted {
            gamma: 1,
            deviations: vec![i64::MAX],
        };
        assert!(evaluate_route(&p, 0, &route)
            .unwrap_err()
            .contains("load overflow"));

        p.uncertainty = Uncertainty::Nominal;
        p.tasks[0].eligible.clear();
        p.tasks.push(p.tasks[0].clone());
        p.vehicles[0].fixed = i64::MAX;
        p.vehicles[1].rate = 0;
        assert_eq!(evaluate_route(&p, 0, &route).unwrap().cost, i64::MAX);
        assert_eq!(
            check(&p, &[vec![visit(0)], vec![visit(1)]]).unwrap_err(),
            "plan cost overflow"
        );
    }

    #[test]
    fn validate_rejects_duplicate_eligibility_and_bad_indices() {
        let mut p = problem();
        p.tasks[0].eligible = vec![0, 0];
        assert!(validate(&p)
            .unwrap_err()
            .contains("repeats eligible vehicle"));
        p.tasks[0].eligible = vec![2];
        assert!(validate(&p).is_err());
        p.tasks[0].eligible.clear();
        p.tasks[0].modes[0].entry = 3;
        assert!(validate(&p).is_err());
        p.tasks[0].modes.clear();
        assert!(validate(&p).is_err());
    }
}
