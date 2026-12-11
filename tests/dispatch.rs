use std::time::Duration;

use ails_rust::{
    checker::{check_routes, Cost, Fleet},
    dispatch::{
        project_previous, solve_dispatch, DispatchConfig, DispatchStatus, InfeasibilityProof,
        ProjectedStart, ProjectionError, WarmStartStatus,
    },
    engine::{Budget, EngineConfig},
    instance::Instance,
    selectors::Selector,
};

fn unit(capacity: i64, demand: &[i64]) -> Instance {
    let n = demand.len() + 1;
    let mut matrix = vec![vec![1; n]; n];
    for (node, row) in matrix.iter_mut().enumerate() {
        row[node] = 0;
    }
    Instance::from_matrix(
        capacity,
        std::iter::once(0).chain(demand.iter().copied()).collect(),
        matrix,
        n - 1,
    )
    .unwrap()
}

fn config(fleet: Fleet) -> DispatchConfig {
    DispatchConfig {
        engine: EngineConfig {
            budget: Budget::Iterations(0),
            ..EngineConfig::default()
        },
        fleet,
        max_restarts: 4,
    }
}

#[test]
fn at_most_can_idle_where_exactly_keeps_route_occupancy() {
    let instance = unit(10, &[1, 1, 1]);
    let previous = [vec![2], vec![3, 4]];
    let at_most = solve_dispatch(
        &instance,
        &config(Fleet::AtMost(2)),
        Some(&previous),
        |_| {},
    )
    .unwrap();
    let exactly = solve_dispatch(
        &instance,
        &config(Fleet::Exactly(2)),
        Some(&previous),
        |_| {},
    )
    .unwrap();
    assert_eq!(at_most.best.as_ref().unwrap().solution.routes.len(), 1);
    assert_eq!(at_most.best.unwrap().cost, Cost::Integer(4));
    assert_eq!(exactly.best.as_ref().unwrap().solution.routes.len(), 2);
    assert_eq!(exactly.best.unwrap().cost, Cost::Integer(5));
}

#[test]
fn identical_and_changed_days_project_stable_external_ids() {
    let previous = [vec![2, 3], vec![4, 100]];
    let before = Instance::parse(
        "DIMENSION : 5\nCAPACITY : 10\nEDGE_WEIGHT_TYPE : EUC_2D\nNODE_COORD_SECTION\n1 0 0\n2 1 1\n3 2 2\n4 3 3\n100 4 4\nDEMAND_SECTION\n1 0\n2 3\n3 3\n4 2\n100 1\nDEPOT_SECTION\n1\n-1\nEOF\n",
        true,
        4,
    ).unwrap();
    let cfg = config(Fleet::Exactly(2));
    let mut initial_routes = None;
    let result = solve_dispatch(&before, &cfg, Some(&previous), |incumbent| {
        initial_routes.get_or_insert_with(|| incumbent.solution.routes.clone());
    })
    .unwrap();
    assert_eq!(result.warm_start, WarmStartStatus::Accepted);
    assert_eq!(result.stats.repair_calls, 0);
    assert_eq!(initial_routes.unwrap(), [vec![1, 2], vec![3, 4]]);

    let after = unit(10, &[6, 6, 2, 1]);
    let expected = ProjectedStart {
        routes: vec![vec![2, 3], vec![4]],
        unassigned: vec![5],
    };
    assert_eq!(project_previous(&after, &previous), Ok(expected.clone()));
    let result = solve_dispatch(&after, &cfg, Some(&previous), |_| {}).unwrap();
    assert_eq!(result.projected_start, Some(expected));
    assert_eq!(result.warm_start, WarmStartStatus::Repaired);
    let best = result.best.unwrap();
    let checked = check_routes(&after, &best.solution.routes, cfg.fleet, Some(best.cost)).unwrap();
    assert_eq!(checked.nonempty_routes, 2);
    assert_eq!(
        project_previous(&after, &[vec![2], vec![2]]),
        Err(ProjectionError::DuplicateCustomer(2))
    );
    let rejected = solve_dispatch(&after, &cfg, Some(&[vec![1, 2]]), |_| {}).unwrap();
    assert_eq!(rejected.warm_start, WarmStartStatus::Rejected);
    assert!(rejected.best.is_some());
}

#[test]
fn restarts_recover_when_the_first_capacity_packing_stalls() {
    let instance = unit(10, &[1, 2, 2, 2, 3, 5, 6, 9]);
    let mut cfg = config(Fleet::AtMost(3));
    cfg.max_restarts = 0;
    let stalled = solve_dispatch(&instance, &cfg, None, |_| {}).unwrap();
    assert_eq!(stalled.status, DispatchStatus::NoFeasibleFound);
    assert_eq!(stalled.stats.failed_repairs, 1);

    cfg.max_restarts = 4;
    let found = solve_dispatch(&instance, &cfg, None, |_| {}).unwrap();
    assert_eq!(found.status, DispatchStatus::Feasible);
    assert_eq!(found.restarts, 3);
    assert_eq!(found.stats.failed_repairs, 3);
    let best = found.best.unwrap();
    check_routes(&instance, &best.solution.routes, cfg.fleet, Some(best.cost)).unwrap();
}

#[test]
fn distinguishes_capacity_proofs_from_search_exhaustion_and_saturation() {
    let cfg = config(Fleet::AtMost(2));
    let proof = solve_dispatch(&unit(10, &[10, 10, 1]), &cfg, None, |_| {}).unwrap();
    assert_eq!(
        proof.status,
        DispatchStatus::ProvenInfeasible(InfeasibilityProof::TotalDemand {
            demand: 21,
            fleet_capacity: 20,
        })
    );
    let overweight = solve_dispatch(&unit(10, &[11]), &cfg, None, |_| {}).unwrap();
    assert_eq!(
        overweight.status,
        DispatchStatus::ProvenInfeasible(InfeasibilityProof::CustomerDemand {
            customer: 2,
            demand: 11,
            capacity: 10,
        })
    );
    let impossible_pack = solve_dispatch(&unit(10, &[6, 6, 6]), &cfg, None, |_| {}).unwrap();
    assert_eq!(impossible_pack.status, DispatchStatus::NoFeasibleFound);
    assert_eq!(impossible_pack.restarts, cfg.max_restarts);
    assert_eq!(impossible_pack.stats.failed_repairs, 5);
    assert!(impossible_pack.best.is_none());
    let saturation = solve_dispatch(&unit(10, &[6, 6, 4, 4]), &cfg, None, |_| {}).unwrap();
    assert_eq!(saturation.status, DispatchStatus::Feasible);
    assert_eq!(saturation.best.unwrap().solution.routes.len(), 2);

    let ordinary = unit(10, &[1, 1]);
    let insufficient = solve_dispatch(&ordinary, &config(Fleet::Exactly(3)), None, |_| {}).unwrap();
    assert_eq!(
        insufficient.status,
        DispatchStatus::ProvenInfeasible(InfeasibilityProof::NotEnoughCustomers {
            customers: 2,
            required_routes: 3,
        }),
    );
    let demand_free = unit(10, &[0]);
    let no_vehicles =
        solve_dispatch(&demand_free, &config(Fleet::AtMost(0)), None, |_| {}).unwrap();
    assert_eq!(
        no_vehicles.status,
        DispatchStatus::ProvenInfeasible(InfeasibilityProof::NoVehicles { customers: 1 }),
    );
}

#[test]
fn large_demands_do_not_overflow_capacity_arithmetic() {
    let instance = unit(i64::MAX, &[i64::MAX - 2, 1, 1]);
    let cfg = config(Fleet::Exactly(2));
    let result = solve_dispatch(&instance, &cfg, None, |_| {}).unwrap();
    let best = result.best.unwrap();
    let checked =
        check_routes(&instance, &best.solution.routes, cfg.fleet, Some(best.cost)).unwrap();
    assert_eq!(checked.loads.iter().sum::<i64>(), i64::MAX);
}

#[test]
fn all_selectors_share_the_same_checked_initial_plan_and_fleet_limit() {
    let instance = Instance::read(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/vendor/ails-java/data/E-n22-k4.vrp"
        ),
        true,
        100,
    )
    .unwrap();
    let mut cfg = config(Fleet::Exactly(5));
    cfg.engine.budget = Budget::Iterations(10);
    cfg.engine.varphi = 20;
    cfg.engine.gamma = 3;
    let mut shared_first = None;
    for selector in [Selector::Seed, Selector::Pfd, Selector::Ddd, Selector::En] {
        cfg.engine.selector = Some(selector);
        let mut previous_cost = None;
        let mut first = true;
        let result = solve_dispatch(&instance, &cfg, None, |incumbent| {
            check_routes(
                &instance,
                &incumbent.solution.routes,
                cfg.fleet,
                Some(incumbent.cost),
            )
            .unwrap();
            if first {
                assert_eq!(
                    shared_first.get_or_insert_with(|| incumbent.solution.routes.clone()),
                    &incumbent.solution.routes,
                );
                first = false;
            }
            if let Some(cost) = previous_cost {
                assert!(incumbent.cost.as_f64() < cost);
            }
            previous_cost = Some(incumbent.cost.as_f64());
        })
        .unwrap();
        assert_eq!(result.status, DispatchStatus::Feasible);
        assert!(result.stats.selector_calls > 0);
        assert_eq!(result.stats.iterations, 10);
        assert_eq!(result.best.unwrap().cost.as_f64(), previous_cost.unwrap());
    }
}

#[test]
fn an_expired_dispatch_returns_the_latest_checked_incumbent() {
    let instance = unit(10, &[1, 1, 1]);
    let mut cfg = config(Fleet::AtMost(2));
    cfg.engine.budget = Budget::Time(Duration::ZERO);
    let result = solve_dispatch(&instance, &cfg, None, |_| {
        panic!("no feasible state was checked")
    })
    .unwrap();
    assert_eq!(result.status, DispatchStatus::NoFeasibleFound);

    cfg.engine.budget = Budget::Time(Duration::from_millis(100));
    let mut callbacks = 0;
    let result = solve_dispatch(&instance, &cfg, None, |_| {
        callbacks += 1;
        std::thread::sleep(Duration::from_millis(110));
    })
    .unwrap();
    assert_eq!(callbacks, 1);
    assert_eq!(result.status, DispatchStatus::Feasible);
    assert_eq!(result.best.unwrap().iteration, 0);
    assert_eq!(result.stats.iterations, 0);
    assert!(result.timings.first_checked_feasible.unwrap() < cfg_duration(&cfg));
    assert!(result.timings.end_to_end >= cfg_duration(&cfg));
}

fn cfg_duration(config: &DispatchConfig) -> Duration {
    let Budget::Time(duration) = config.engine.budget else {
        unreachable!()
    };
    duration
}
