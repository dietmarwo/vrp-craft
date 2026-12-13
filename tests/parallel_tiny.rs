use std::time::Duration;

use ails_rust::{
    checker::{check_routes, exhaustive_optimum, Cost, Fleet, COST_ABS_TOLERANCE},
    dispatch::{DispatchConfig, DispatchStatus, InfeasibilityProof, WarmStartStatus},
    engine::{Budget, EngineConfig, SolveError},
    instance::Instance,
    parallel::{
        solve_dispatch_parallel, ParallelError, ParallelOptions, ParallelStrategy,
        ParallelTermination, WORKER_COUNT,
    },
    selectors::Selector,
};

fn config(fleet: Fleet, iterations: u64) -> DispatchConfig {
    DispatchConfig {
        engine: EngineConfig {
            selector: Some(Selector::En),
            seed: 123,
            budget: Budget::Iterations(iterations),
            ..EngineConfig::default()
        },
        fleet,
        max_restarts: 4,
    }
}

#[test]
fn static_strategies_return_checked_plans_against_tiny_oracles() {
    let fixtures = [
        (
            Instance::from_matrix(
                3,
                vec![0, 1, 1, 1, 1],
                vec![
                    vec![0, 1, 2, 2, 1],
                    vec![1, 0, 1, 2, 1],
                    vec![2, 1, 0, 3, 2],
                    vec![2, 2, 3, 0, 1],
                    vec![1, 1, 2, 1, 0],
                ],
                4,
            )
            .unwrap(),
            2,
        ),
        (
            Instance::from_euclidean(
                5,
                vec![0, 2, 2, 1, 1, 1],
                vec![(0., 0.), (5., 1.), (4., 2.), (-3., 4.), (-4., 3.), (2., 0.)],
                false,
                5,
            )
            .unwrap(),
            2,
        ),
        (
            Instance::from_euclidean(
                4,
                vec![0, 0, 2, 2, 1, 1],
                vec![(0., 0.), (1., 0.), (2., 0.), (3., 0.), (-2., 0.), (-3., 0.)],
                true,
                5,
            )
            .unwrap(),
            3,
        ),
    ];
    for (instance, limit) in fixtures {
        for fleet in [Fleet::AtMost(limit), Fleet::Exactly(limit)] {
            let optimum = exhaustive_optimum(&instance, fleet).unwrap().unwrap();
            for strategy in [
                ParallelStrategy::Independent,
                ParallelStrategy::Diverse,
                ParallelStrategy::Portfolio,
            ] {
                let mut cfg = config(fleet, 40);
                if strategy == ParallelStrategy::Portfolio {
                    cfg.engine.selector = None;
                }
                let mut events = 0;
                let out = solve_dispatch_parallel(
                    &instance,
                    &cfg,
                    None,
                    &ParallelOptions {
                        strategy,
                        ..ParallelOptions::default()
                    },
                    |event| {
                        let inc = &event.incumbent;
                        check_routes(&instance, &inc.solution.routes, fleet, Some(inc.cost))
                            .unwrap();
                        events += 1;
                        Ok(())
                    },
                )
                .unwrap();
                assert_eq!(out.status, DispatchStatus::Feasible);
                assert!(events > 0);
                assert_eq!(out.workers.len(), WORKER_COUNT);
                let best = out.best.unwrap().incumbent;
                check_routes(&instance, &best.solution.routes, fleet, Some(best.cost)).unwrap();
                match (optimum.cost, best.cost) {
                    (Cost::Floating(expected), Cost::Floating(actual)) => {
                        assert!(
                            actual + COST_ABS_TOLERANCE >= expected,
                            "{strategy:?} {fleet:?}: {actual} below certified optimum {expected}"
                        );
                    }
                    (expected, actual) => assert_eq!(expected, actual, "{strategy:?} {fleet:?}"),
                }
            }
        }
    }
}

#[test]
fn empty_and_singleton_fleets_return_checked_iteration_zero_plans() {
    let empty = Instance::from_matrix(1, vec![0], vec![vec![0]], 0).unwrap();
    let singleton = Instance::from_matrix(1, vec![0, 1], vec![vec![0, 7], vec![7, 0]], 1).unwrap();
    for (instance, limit, expected) in [(&empty, 0, 0), (&singleton, 1, 14)] {
        for fleet in [Fleet::AtMost(limit), Fleet::Exactly(limit)] {
            let mut events = Vec::new();
            let out = solve_dispatch_parallel(
                instance,
                &config(fleet, 0),
                None,
                &ParallelOptions::default(),
                |event| {
                    let inc = &event.incumbent;
                    check_routes(instance, &inc.solution.routes, fleet, Some(inc.cost)).unwrap();
                    events.push(inc.cost);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(out.status, DispatchStatus::Feasible);
            assert_eq!(events, [Cost::Integer(expected)]);
            assert_eq!(out.total_iterations(), 0);
            let winner = out.best.unwrap();
            assert_eq!(winner.worker_id, 0);
            assert_eq!(winner.incumbent.iteration, 0);
            assert_eq!(winner.incumbent.cost, Cost::Integer(expected));
        }
    }
}

#[test]
fn direct_proofs_and_search_exhaustion_agree_with_the_oracle() {
    let instance = Instance::from_matrix(3, vec![0, 2, 2, 2], vec![vec![0; 4]; 4], 3).unwrap();
    for (fleet, proof) in [
        (
            Fleet::AtMost(0),
            Some(InfeasibilityProof::NoVehicles { customers: 3 }),
        ),
        (
            Fleet::Exactly(4),
            Some(InfeasibilityProof::NotEnoughCustomers {
                customers: 3,
                required_routes: 4,
            }),
        ),
        (
            Fleet::AtMost(1),
            Some(InfeasibilityProof::TotalDemand {
                demand: 6,
                fleet_capacity: 3,
            }),
        ),
        (Fleet::AtMost(2), None),
        (Fleet::Exactly(2), None),
    ] {
        assert!(exhaustive_optimum(&instance, fleet).unwrap().is_none());
        let out = solve_dispatch_parallel(
            &instance,
            &config(fleet, 0),
            None,
            &ParallelOptions::default(),
            |_| panic!("infeasible result produced an incumbent"),
        )
        .unwrap();
        let direct_proof = proof.is_some();
        assert_eq!(
            out.status,
            proof.map_or(
                DispatchStatus::NoFeasibleFound,
                DispatchStatus::ProvenInfeasible
            )
        );
        assert!(out.best.is_none());
        if direct_proof {
            assert!(out
                .workers
                .iter()
                .all(|worker| worker.stats.repair_calls == 0));
        } else {
            assert!(out
                .workers
                .iter()
                .all(|worker| worker.stats.repair_calls == 5));
        }
    }

    let excess = Instance::from_matrix(3, vec![0, 4], vec![vec![0; 2]; 2], 1).unwrap();
    let fleet = Fleet::AtMost(2);
    assert!(exhaustive_optimum(&excess, fleet).unwrap().is_none());
    let out = solve_dispatch_parallel(
        &excess,
        &config(fleet, 0),
        None,
        &ParallelOptions::default(),
        |_| panic!("oversized customer produced an incumbent"),
    )
    .unwrap();
    assert_eq!(
        out.status,
        DispatchStatus::ProvenInfeasible(InfeasibilityProof::CustomerDemand {
            customer: 2,
            demand: 4,
            capacity: 3
        })
    );
    assert!(out.best.is_none());
}

#[test]
fn invalid_engine_and_unsupported_costs_are_execution_errors() {
    let symmetric = Instance::from_matrix(1, vec![0, 1], vec![vec![0, 1], vec![1, 0]], 1).unwrap();
    let asymmetric = Instance::from_matrix(1, vec![0, 1], vec![vec![0, 1], vec![2, 0]], 1).unwrap();
    let mut cfg = config(Fleet::Exactly(1), 0);
    assert!(matches!(
        solve_dispatch_parallel(
            &asymmetric,
            &cfg,
            None,
            &ParallelOptions::default(),
            |_| Ok(())
        ),
        Err(ParallelError::Setup(SolveError::UnsupportedCosts))
    ));
    cfg.engine.gamma = 0;
    assert!(matches!(
        solve_dispatch_parallel(&symmetric, &cfg, None, &ParallelOptions::default(), |_| Ok(
            ()
        )),
        Err(ParallelError::Setup(SolveError::InvalidConfig))
    ));
}

#[test]
fn setup_exhaustion_starts_no_search_and_produces_no_plan() {
    let instance = Instance::from_matrix(1, vec![0, 1], vec![vec![0, 1], vec![1, 0]], 1).unwrap();
    let mut cfg = config(Fleet::Exactly(1), 0);
    cfg.engine.budget = Budget::Time(Duration::ZERO);
    let out = solve_dispatch_parallel(&instance, &cfg, None, &ParallelOptions::default(), |_| {
        panic!("expired dispatch produced an incumbent")
    })
    .unwrap();
    assert_eq!(out.status, DispatchStatus::NoFeasibleFound);
    assert_eq!(out.termination, ParallelTermination::Deadline);
    assert!(out.best.is_none());
    assert!(out.timings.first_checked_feasible.is_none());
    assert!(out
        .workers
        .iter()
        .all(|worker| worker.stats.repair_calls == 0));
}

#[test]
fn fixed_work_accepts_large_on_demand_warm_instance() {
    const CUSTOMERS: usize = 2048;
    const ROUTES: usize = 8;
    const CAPACITY: usize = CUSTOMERS / ROUTES;
    let instance = Instance::from_euclidean(
        CAPACITY as i64,
        std::iter::once(0)
            .chain(std::iter::repeat_n(1, CUSTOMERS))
            .collect(),
        (0..=CUSTOMERS).map(|node| (node as f64, 0.)).collect(),
        true,
        2,
    )
    .unwrap();
    assert!(instance.uses_on_demand_distances());
    let customer_ids: Vec<_> = (1..instance.size())
        .map(|node| instance.external_id(node).unwrap())
        .collect();
    let previous: Vec<_> = customer_ids
        .chunks_exact(CAPACITY)
        .map(<[i64]>::to_vec)
        .collect();
    let fleet = Fleet::Exactly(ROUTES);
    let mut cfg = config(fleet, 1);
    cfg.engine.varphi = 2;
    cfg.engine.d_min = 1.0;
    cfg.engine.d_max = 2.0;
    let out = solve_dispatch_parallel(
        &instance,
        &cfg,
        Some(&previous),
        &ParallelOptions::default(),
        |event| {
            let inc = &event.incumbent;
            check_routes(&instance, &inc.solution.routes, fleet, Some(inc.cost)).unwrap();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(out.status, DispatchStatus::Feasible);
    assert_eq!(out.warm_start, WarmStartStatus::Accepted);
    assert_eq!(out.projected_start.as_ref().unwrap().routes, previous);
    assert_eq!(out.total_iterations(), WORKER_COUNT as u64);
    assert!(out
        .workers
        .iter()
        .all(|worker| worker.warm_start == WarmStartStatus::Accepted));
    let best = out.best.unwrap().incumbent;
    assert_eq!(
        check_routes(&instance, &best.solution.routes, fleet, Some(best.cost))
            .unwrap()
            .nonempty_routes,
        ROUTES
    );
}
