use std::time::Duration;

use ails_rust::{
    checker::{check_routes, Fleet},
    dispatch::{
        solve_dispatch, solve_dispatch_experimental, DispatchConfig, DispatchExperiments,
        DispatchStatus, WarmStartStatus,
    },
    engine::{Budget, EngineConfig},
    instance::Instance,
    parallel::{
        route_hash, solve_dispatch_parallel, solve_dispatch_parallel_experimental, worker_seeds,
        ParallelError, ParallelOptions, ParallelStrategy, ParallelTermination,
    },
};

fn unit(demands: &[i64]) -> Instance {
    let size = demands.len() + 1;
    let matrix = (0..size)
        .map(|from| (0..size).map(|to| u64::from(from != to)).collect())
        .collect();
    Instance::from_matrix(
        10,
        std::iter::once(0).chain(demands.iter().copied()).collect(),
        matrix,
        size - 1,
    )
    .unwrap()
}

fn stalled_prefix() -> Instance {
    unit(&[1, 2, 2, 2, 3, 5, 6, 9])
}

fn config(fleet: Fleet) -> DispatchConfig {
    DispatchConfig {
        engine: EngineConfig {
            budget: Budget::Iterations(0),
            ..EngineConfig::default()
        },
        fleet,
        max_restarts: 0,
    }
}

fn fallback() -> DispatchExperiments {
    DispatchExperiments {
        packing_fallback: true,
        ..DispatchExperiments::default()
    }
}

#[test]
fn serial_fallback_publishes_a_checked_iteration_zero_after_the_cold_stall() {
    let instance = stalled_prefix();
    for fleet in [Fleet::AtMost(3), Fleet::Exactly(3)] {
        let cfg = config(fleet);
        let baseline = solve_dispatch(&instance, &cfg, None, |_| panic!("ordinary start")).unwrap();
        assert_eq!(baseline.status, DispatchStatus::NoFeasibleFound);
        assert_eq!(baseline.stats.failed_repairs, 1);

        let mut events = Vec::new();
        let (result, packing) =
            solve_dispatch_experimental(&instance, &cfg, None, fallback(), |event| {
                check_routes(&instance, &event.solution.routes, fleet, Some(event.cost)).unwrap();
                events.push((event.iteration, event.cost));
            })
            .unwrap();
        assert_eq!(result.status, DispatchStatus::Feasible);
        assert_eq!(result.restarts, baseline.restarts);
        assert_eq!(result.stats.failed_repairs, baseline.stats.failed_repairs);
        assert_eq!(result.stats.iterations, 0);
        assert_eq!(packing.outcome, "success");
        assert_eq!(packing.passes, 1);
        assert!(packing.transitions > 0);
        assert_eq!(events, [(0, result.best.unwrap().cost)]);
    }
}

#[test]
fn ordinary_restarts_and_retained_warm_plans_take_precedence() {
    let instance = stalled_prefix();
    let mut cfg = config(Fleet::AtMost(3));
    cfg.max_restarts = 4;
    let baseline = solve_dispatch(&instance, &cfg, None, |_| {}).unwrap();
    let (enabled, packing) =
        solve_dispatch_experimental(&instance, &cfg, None, fallback(), |_| {}).unwrap();
    assert_eq!(baseline.restarts, 3);
    assert_eq!(enabled.restarts, baseline.restarts);
    assert_eq!(enabled.stats.failed_repairs, baseline.stats.failed_repairs);
    assert_eq!(
        enabled.best.unwrap().solution.routes,
        baseline.best.unwrap().solution.routes,
    );
    assert_eq!(packing.passes, 0);
    assert_eq!(packing.outcome, "not_attempted");

    cfg.max_restarts = 0;
    for (previous, expected) in [
        (
            [vec![9, 2], vec![8, 5, 3], vec![7, 6, 4]],
            WarmStartStatus::Accepted,
        ),
        (
            [vec![9, 2], vec![8, 5], vec![7, 6, 4]],
            WarmStartStatus::Repaired,
        ),
        (
            [vec![9, 2], vec![9, 5], vec![7, 6, 4]],
            WarmStartStatus::Rejected,
        ),
    ] {
        let (result, packing) =
            solve_dispatch_experimental(&instance, &cfg, Some(&previous), fallback(), |_| {})
                .unwrap();
        assert_eq!(result.status, DispatchStatus::Feasible);
        assert_eq!(result.warm_start, expected);
        assert_eq!(
            packing.passes,
            usize::from(expected == WarmStartStatus::Rejected)
        );

        let (parallel, packing) = solve_dispatch_parallel_experimental(
            &instance,
            &cfg,
            Some(&previous),
            &ParallelOptions::default(),
            fallback(),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(parallel.status, DispatchStatus::Feasible);
        assert_eq!(parallel.warm_start, expected);
        assert!(parallel
            .workers
            .iter()
            .all(|worker| worker.warm_start == expected));
        assert!(packing
            .iter()
            .all(|stats| stats.passes == usize::from(expected == WarmStartStatus::Rejected)));
    }
}

#[test]
fn packing_miss_proof_and_deadline_remain_distinct() {
    let impossible = unit(&[6, 6, 6]);
    let mut cfg = config(Fleet::AtMost(2));
    let (miss, packing) = solve_dispatch_experimental(&impossible, &cfg, None, fallback(), |_| {
        panic!("impossible packing yielded a plan")
    })
    .unwrap();
    assert_eq!(miss.status, DispatchStatus::NoFeasibleFound);
    assert!(miss.best.is_none());
    assert_eq!(miss.stats.failed_repairs, 1);
    assert_eq!(packing.passes, 2);
    assert_eq!(packing.outcome, "miss");

    for (instance, fleet) in [
        (unit(&[11]), Fleet::AtMost(2)),
        (unit(&[7, 7, 7]), Fleet::AtMost(2)),
        (unit(&[4, 3]), Fleet::Exactly(3)),
        (unit(&[0]), Fleet::AtMost(0)),
    ] {
        let (result, packing) =
            solve_dispatch_experimental(&instance, &config(fleet), None, fallback(), |_| {
                panic!("proved-infeasible dispatch yielded a plan")
            })
            .unwrap();
        assert!(matches!(result.status, DispatchStatus::ProvenInfeasible(_)));
        assert_eq!(result.stats.repair_calls, 0);
        assert_eq!(packing.passes, 0);
        assert_eq!(packing.outcome, "not_attempted");
    }

    cfg.engine.budget = Budget::Time(Duration::ZERO);
    let (stopped, packing) =
        solve_dispatch_experimental(&impossible, &cfg, None, fallback(), |_| {
            panic!("expired dispatch yielded a plan")
        })
        .unwrap();
    assert_eq!(stopped.status, DispatchStatus::NoFeasibleFound);
    assert_eq!(stopped.stats.repair_calls, 0);
    assert_eq!(packing.passes, 0);
    assert_eq!(packing.outcome, "not_attempted");

    let (stopped, packing) = solve_dispatch_parallel_experimental(
        &impossible,
        &cfg,
        None,
        &ParallelOptions::default(),
        fallback(),
        |_| panic!("expired worker yielded a plan"),
    )
    .unwrap();
    assert_eq!(stopped.status, DispatchStatus::NoFeasibleFound);
    assert_eq!(stopped.termination, ParallelTermination::Deadline);
    assert!(stopped
        .workers
        .iter()
        .all(|worker| worker.construction_attempts == 0));
    assert!(packing.iter().all(|stats| stats.passes == 0));
}

#[test]
fn independent_workers_replay_packing_at_their_ordinary_seeds() {
    let instance = stalled_prefix();
    let mut cfg = config(Fleet::AtMost(3));
    cfg.engine.budget = Budget::Iterations(3);
    let options = ParallelOptions::default();
    let baseline = solve_dispatch_parallel(&instance, &cfg, None, &options, |_| {
        panic!("ordinary start")
    })
    .unwrap();
    assert_eq!(baseline.status, DispatchStatus::NoFeasibleFound);

    let seeds = worker_seeds(cfg.engine.seed);
    let serial = seeds.map(|seed| {
        let mut local = cfg.clone();
        local.engine.seed = seed;
        solve_dispatch_experimental(&instance, &local, None, fallback(), |_| {}).unwrap()
    });
    let mut checked = Vec::new();
    let (parallel, packing) = solve_dispatch_parallel_experimental(
        &instance,
        &cfg,
        None,
        &options,
        fallback(),
        |event| {
            let event = event.incumbent.as_ref();
            check_routes(
                &instance,
                &event.solution.routes,
                cfg.fleet,
                Some(event.cost),
            )
            .unwrap();
            checked.push((event.iteration, event.cost));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(parallel.status, DispatchStatus::Feasible);
    assert_eq!(parallel.termination, ParallelTermination::Completed);
    for (worker_id, (serial, serial_packing)) in serial.iter().enumerate() {
        let worker = &parallel.workers[worker_id];
        let best = serial.best.as_ref().unwrap();
        assert_eq!(worker.seed, seeds[worker_id]);
        assert_eq!(worker.restarts, baseline.workers[worker_id].restarts);
        assert_eq!(worker.construction_attempts, 1);
        assert_eq!(baseline.workers[worker_id].stats.failed_repairs, 1);
        assert_eq!(worker.stats.failed_repairs, serial.stats.failed_repairs);
        assert_eq!(worker.stats.iterations, serial.stats.iterations);
        assert_eq!(worker.best_cost, Some(best.cost));
        assert_eq!(worker.best_iteration, Some(best.iteration));
        assert_eq!(
            worker.best_route_hash,
            Some(route_hash(&instance, &best.solution.routes))
        );
        assert_eq!(packing[worker_id].passes, serial_packing.passes);
        assert_eq!(packing[worker_id].transitions, serial_packing.transitions);
    }
    let winner = parallel.best.unwrap();
    assert_eq!(winner.worker_id, 0);
    assert_eq!(checked, [(0, winner.incumbent.cost)]);
}

#[test]
fn packing_requires_independent_workers() {
    let options = ParallelOptions {
        strategy: ParallelStrategy::Diverse,
        ..ParallelOptions::default()
    };
    let error = solve_dispatch_parallel_experimental(
        &stalled_prefix(),
        &config(Fleet::AtMost(3)),
        None,
        &options,
        fallback(),
        |_| panic!("unsupported strategy yielded a plan"),
    );
    assert!(matches!(error, Err(ParallelError::InvalidOptions(_))));
}
