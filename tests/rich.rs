//! Cross-feature regressions using only the public Rust API.
use ails_rust::rich::*;
use std::time::Duration;

fn example() -> Problem {
    let cost = vec![vec![0, 2, 4], vec![2, 0, 2], vec![4, 2, 0]];
    let mut time = cost.clone();
    time[2][0] = 1;
    Problem {
        cost,
        time,
        tasks: vec![
            Task {
                modes: vec![Mode {
                    entry: 1,
                    exit: 1,
                    cost: 1,
                    duration: 2,
                }],
                demand: 3,
                open: 4,
                close: 4,
                eligible: vec![0],
            },
            Task {
                modes: vec![
                    Mode {
                        entry: 1,
                        exit: 2,
                        cost: 3,
                        duration: 3,
                    },
                    Mode {
                        entry: 2,
                        exit: 1,
                        cost: 3,
                        duration: 3,
                    },
                ],
                demand: 2,
                open: 6,
                close: 7,
                eligible: vec![],
            },
        ],
        vehicles: vec![
            Vehicle {
                depot: 0,
                capacity: 7,
                fixed: 5,
                rate: 2,
                start: 1,
                end: 10,
            },
            Vehicle {
                depot: 0,
                capacity: 4,
                fixed: 12,
                rate: 1,
                start: 0,
                end: 15,
            },
        ],
        uncertainty: Uncertainty::Budgeted {
            gamma: 1,
            deviations: vec![2, 2],
        },
    }
}

fn exact(p: &Problem) -> Outcome {
    solve(
        p,
        &Options {
            exact: true,
            ..Default::default()
        },
        None,
    )
    .unwrap()
}

#[test]
fn shared_vehicle_and_assignment_change_under_uncertainty() {
    let mut p = example();
    let r = exact(&p);
    assert_eq!((r.status, r.cost), ("optimal", Some(25)));
    let plan = r.plan.unwrap();
    let a = check(&p, &plan).unwrap();
    let details = &a.routes[0];
    assert_eq!(
        details.stops[0],
        Stop {
            arrival: 3,
            start: 4,
            departure: 6
        }
    );
    assert_eq!(
        details.stops[1],
        Stop {
            arrival: 6,
            start: 6,
            departure: 9
        }
    );
    assert_eq!((details.finish, details.nominal, details.load), (10, 5, 7));
    assert_eq!(a.routes[1].cost, 0);
    p.uncertainty = Uncertainty::Budgeted {
        gamma: 2,
        deviations: vec![2, 2],
    };
    assert!(check(&p, &plan).is_err());
    // Both vehicles are now needed. The first point costs 5+2*(2+1+2).
    // Either arc direction costs 12+(2+3+4).
    assert_eq!(exact(&p).cost, Some(36));
    p.uncertainty = Uncertainty::Scenarios(vec![vec![5, 2], vec![3, 4]]);
    assert_eq!(exact(&p).cost, Some(25));
    p.uncertainty = Uncertainty::Scenarios(vec![vec![5, 4]]);
    assert_eq!(exact(&p).cost, Some(36));
    p.vehicles[1].capacity = 3;
    assert_eq!(exact(&p).status, "infeasible");
}

#[test]
fn incumbent_and_stop_contract() {
    let p = example();
    let plan = exact(&p).plan.unwrap();
    for exact in [false, true] {
        for options in [
            Options {
                max_work: 0,
                exact,
                ..Default::default()
            },
            Options {
                time_limit: Some(Duration::ZERO),
                exact,
                ..Default::default()
            },
        ] {
            let out = solve(&p, &options, Some(&plan)).unwrap();
            assert_eq!((out.work, out.cost, out.status), (0, Some(25), "feasible"));
            assert_eq!(out.plan.as_ref(), Some(&plan));
            assert!(solve(&p, &options, Some(&[])).is_err());
            let cold = solve(&p, &options, None).unwrap();
            assert_eq!((cold.status, cold.cost), ("no_incumbent", None));
        }
    }
}

#[test]
fn a_missing_return_can_be_repaired_by_adding_service() {
    let mut p = example();
    p.cost[1][0] = -1;
    p.time[1][0] = -1;
    assert!(evaluate_route(&p, 0, &[Visit { task: 0, mode: 0 }]).is_err());
    assert_eq!(exact(&p).cost, Some(25));
    let rescued = solve(&p, &Options::default(), None).unwrap();
    assert_eq!((rescued.status, rescued.cost), ("feasible", Some(25)));
    p.vehicles[0].end = 9;
    assert_eq!(exact(&p).status, "infeasible");
}

#[test]
fn no_false_proof_at_any_small_cutoff() {
    let p = example();
    let opt = exact(&p);
    assert_eq!(opt.status, "optimal");
    for work in 0..=opt.work {
        let out = solve(
            &p,
            &Options {
                exact: true,
                max_work: work,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert!(out.work <= work);
        assert_ne!(out.status, "infeasible");
        if out.status == "optimal" {
            assert_eq!(out.cost, Some(25));
        }
        if let Some(plan) = out.plan {
            assert_eq!(Some(check(&p, &plan).unwrap().cost), out.cost)
        }
    }
}

#[test]
fn identical_physical_vehicles_have_distinct_identities() {
    let mut p = example();
    p.vehicles[1] = p.vehicles[0].clone();
    p.tasks[1].eligible = vec![1];
    p.vehicles[1].end = 16;
    let r = exact(&p);
    let mut plan = r.plan.unwrap();
    assert!(plan.iter().all(|route| route.len() == 1));
    plan.swap(0, 1);
    assert!(check(&p, &plan).is_err());
}

#[test]
fn size_guard_and_empty_problem() {
    let mut p = example();
    p.tasks = vec![p.tasks[0].clone(); 13];
    p.uncertainty = Uncertainty::Nominal;
    let options = Options {
        exact: true,
        ..Default::default()
    };
    assert!(solve(&p, &options, None).is_err());
    p.tasks.clear();
    p.uncertainty = Uncertainty::Nominal;
    let empty = solve(&p, &options, None).unwrap();
    assert_eq!((empty.status, empty.cost), ("optimal", Some(0)));
    assert_eq!(empty.plan.unwrap(), vec![vec![], vec![]]);
    p.vehicles = vec![p.vehicles[0].clone(); 65];
    assert!(solve(&p, &options, None).is_err());
    p.tasks = example().tasks;
    p.tasks[0].eligible.clear();
    p.vehicles.clear();
    assert_eq!(solve(&p, &options, None).unwrap().status, "infeasible");
}

/// Twenty point tasks on a deterministic asymmetric matrix, four mixed vehicles.
fn twenty_tasks() -> Problem {
    let vertices = 21;
    let mut state = 12_345_u64;
    let mut next = |bound: i64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) % bound as u64) as i64
    };
    let matrix: Vec<Vec<i64>> = (0..vertices)
        .map(|a| {
            (0..vertices)
                .map(|b| if a == b { 0 } else { 1 + next(30) })
                .collect()
        })
        .collect();
    let tasks = (1..vertices)
        .map(|vertex| Task {
            modes: vec![Mode {
                entry: vertex,
                exit: vertex,
                cost: 0,
                duration: 1,
            }],
            demand: 1 + next(4),
            open: 0,
            close: 400,
            eligible: vec![],
        })
        .collect();
    let vehicle = |capacity, fixed| Vehicle {
        depot: 0,
        capacity,
        fixed,
        rate: 1,
        start: 0,
        end: 500,
    };
    Problem {
        cost: matrix.clone(),
        time: matrix,
        tasks,
        vehicles: vec![
            vehicle(20, 10),
            vehicle(20, 10),
            vehicle(12, 0),
            vehicle(12, 0),
        ],
        uncertainty: Uncertainty::Nominal,
    }
}

#[test]
fn until_limit_spends_the_budget_and_never_loses_to_the_schedule() {
    let p = twenty_tasks();
    for seed in [0, 7, 41] {
        let options = Options {
            seed,
            max_work: 400_000,
            ..Default::default()
        };
        let scheduled = solve(&p, &options, None).unwrap();
        assert_eq!(scheduled.stop, "search_exhausted");
        assert!(scheduled.work < options.max_work);
        let until = Options {
            until_limit: true,
            ..options.clone()
        };
        let full = solve(&p, &until, None).unwrap();
        assert_eq!((full.status, full.stop), ("feasible", "work_limit"));
        assert_eq!(full.work, until.max_work);
        assert!(full.cost.unwrap() <= scheduled.cost.unwrap());
        assert_eq!(
            check(&p, full.plan.as_ref().unwrap()).unwrap().cost,
            full.cost.unwrap()
        );
        let replay = solve(&p, &until, None).unwrap();
        assert_eq!((replay.plan, replay.cost), (full.plan, full.cost));
    }

    let timed = Options {
        max_work: u64::MAX,
        time_limit: Some(Duration::from_millis(50)),
        until_limit: true,
        ..Default::default()
    };
    let start = std::time::Instant::now();
    let out = solve(&p, &timed, None).unwrap();
    assert_eq!((out.status, out.stop), ("feasible", "time_limit"));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn until_limit_terminates_without_vehicles_and_leaves_exact_mode_alone() {
    let mut p = example();
    p.tasks[0].eligible.clear();
    let exact_plain = exact(&p);
    let exact_until = solve(
        &p,
        &Options {
            exact: true,
            until_limit: true,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(
        (exact_until.plan, exact_until.cost, exact_until.work),
        (exact_plain.plan, exact_plain.cost, exact_plain.work)
    );

    p.vehicles.clear();
    let unlimited = Options {
        max_work: u64::MAX,
        until_limit: true,
        ..Default::default()
    };
    let small = solve(&p, &unlimited, None).unwrap();
    assert_eq!(small.status, "no_incumbent");
    p.tasks = vec![p.tasks[0].clone(); 13];
    p.uncertainty = Uncertainty::Nominal;
    let large = solve(&p, &unlimited, None).unwrap();
    assert_eq!((large.status, large.work), ("no_incumbent", 0));
}
