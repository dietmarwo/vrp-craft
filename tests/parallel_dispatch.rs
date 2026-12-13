use ails_rust::{
    checker::{check_routes, Cost, Fleet},
    dispatch::{solve_dispatch, DispatchConfig, DispatchStatus, WarmStartStatus},
    engine::{Budget, EngineConfig},
    instance::Instance,
    parallel::{
        route_hash, solve_dispatch_parallel, worker_seeds, ParallelError, ParallelOptions,
        ParallelStrategy, ParallelTermination, StartKind,
    },
    selectors::Selector,
};
use std::{
    collections::HashSet,
    io, thread,
    time::{Duration, Instant},
};

fn model(rounded: bool) -> Instance {
    Instance::read(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/vendor/ails-java/data/E-n22-k4.vrp"
        ),
        rounded,
        100,
    )
    .unwrap()
}

fn config(fleet: Fleet, budget: Budget) -> DispatchConfig {
    DispatchConfig {
        engine: EngineConfig {
            selector: Some(Selector::En),
            seed: 41,
            budget,
            ..EngineConfig::default()
        },
        fleet,
        max_restarts: 8,
    }
}

#[test]
fn seed_schedule_reserves_disjoint_low_48_bit_streams() {
    let mask = (1u64 << 48) - 1;
    for master in [0, 41, 1u64 << 48, (1u64 << 48) + 41, u64::MAX] {
        let seeds = worker_seeds(master);
        assert_eq!(seeds, worker_seeds(master));
        assert_eq!(seeds[0], master);
        let offsets = seeds
            .into_iter()
            .flat_map(|seed| (0..5).map(move |offset| seed.wrapping_add(offset) & mask))
            .collect::<HashSet<_>>();
        assert_eq!(offsets.len(), 40);
    }
    assert_ne!(worker_seeds(0)[1..], worker_seeds(1u64 << 48)[1..]);
    assert_ne!(worker_seeds(41)[1..], worker_seeds((1u64 << 48) + 41)[1..]);
}

#[test]
fn fixed_work_matches_every_serial_seed_across_perturbed_scheduling() {
    for (instance, fleet, repeats) in [
        (model(true), Fleet::Exactly(4), 50),
        (model(false), Fleet::AtMost(5), 2),
    ] {
        let budget = Budget::Iterations(4);
        let cfg = config(fleet, budget);
        let serial = worker_seeds(cfg.engine.seed).map(|seed| {
            let mut local = cfg.clone();
            local.engine.seed = seed;
            solve_dispatch(&instance, &local, None, |_| {}).unwrap()
        });
        let winner_id = serial
            .iter()
            .enumerate()
            .filter_map(|(id, worker)| worker.best.as_ref().map(|best| (id, best.cost)))
            .min_by(|(id_a, a), (id_b, b)| {
                a.as_f64()
                    .total_cmp(&b.as_f64())
                    .then_with(|| id_a.cmp(id_b))
            })
            .unwrap()
            .0;
        let serial_winner = serial[winner_id].best.as_ref().unwrap();
        for replay in 0..repeats {
            let caller = thread::current().id();
            let mut prior = None;
            let out = solve_dispatch_parallel(
                &instance,
                &cfg,
                None,
                &ParallelOptions::default(),
                |event| {
                    assert_eq!(thread::current().id(), caller);
                    let inc = &event.incumbent;
                    check_routes(&instance, &inc.solution.routes, fleet, Some(inc.cost)).unwrap();
                    if let Some(cost) = prior {
                        assert!(inc.cost.as_f64() < cost);
                    }
                    prior = Some(inc.cost.as_f64());
                    if (replay + event.worker_id) % 3 == 0 {
                        thread::yield_now();
                    }
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(out.status, DispatchStatus::Feasible);
            assert_eq!(out.termination, ParallelTermination::Completed);
            assert_eq!(out.total_iterations(), 32);
            let winner = out.best.unwrap();
            assert_eq!(winner.worker_id, winner_id);
            assert_eq!(
                winner.incumbent.solution.routes,
                serial_winner.solution.routes
            );
            assert_eq!(winner.incumbent.cost, serial_winner.cost);
            assert_eq!(winner.incumbent.iteration, serial_winner.iteration);
            assert_eq!(prior, Some(winner.incumbent.cost.as_f64()));

            for (summary, expected) in out.workers.iter().zip(&serial) {
                let best = expected.best.as_ref().unwrap();
                assert_eq!(summary.best_cost, Some(best.cost));
                assert_eq!(summary.best_iteration, Some(best.iteration));
                assert_eq!(
                    summary.best_route_hash,
                    Some(route_hash(&instance, &best.solution.routes))
                );
                assert_eq!(summary.warm_start, expected.warm_start);
                assert_eq!(summary.restarts, expected.restarts);
                assert_eq!(summary.stats.iterations, expected.stats.iterations);
                assert_eq!(summary.stats.repair_calls, expected.stats.repair_calls);
                assert_eq!(summary.stats.failed_repairs, expected.stats.failed_repairs);
                assert_eq!(summary.stats.accepted_moves, expected.stats.accepted_moves);
                assert_eq!(summary.stats.selector_calls, expected.stats.selector_calls);
                assert_eq!(
                    summary.stats.selector_fallbacks,
                    expected.stats.selector_fallbacks
                );
            }
        }
    }
}

#[test]
fn warm_disposition_and_winning_start_are_independent() {
    let instance = Instance::from_matrix(
        10,
        vec![0, 3, 3, 2, 1],
        (0..5)
            .map(|from| (0..5).map(|to| u64::from(from != to)).collect())
            .collect(),
        4,
    )
    .unwrap();
    let cfg = config(Fleet::Exactly(2), Budget::Iterations(0));
    let options = ParallelOptions {
        strategy: ParallelStrategy::Diverse,
        ..Default::default()
    };
    let cases = [
        (vec![vec![2, 3], vec![4, 5]], WarmStartStatus::Accepted),
        (
            vec![vec![2, 3], vec![], vec![4, 10]],
            WarmStartStatus::Repaired,
        ),
        (vec![vec![2, 3], vec![3, 5]], WarmStartStatus::Rejected),
        (vec![vec![1, 2], vec![3, 4, 5]], WarmStartStatus::Rejected),
    ];
    for (previous, status) in cases {
        let out = solve_dispatch_parallel(&instance, &cfg, Some(&previous), &options, |_| Ok(()))
            .unwrap();
        assert_eq!(out.warm_start, status);
        assert_eq!(
            out.projected_start.is_some(),
            status != WarmStartStatus::Rejected
        );
        assert_eq!(out.total_iterations(), 0);
        let best = out.best.unwrap();
        assert_eq!(best.worker_id, 0);
        assert_eq!(best.incumbent.cost, Cost::Integer(6));
        assert_eq!(
            best.start,
            if status == WarmStartStatus::Rejected {
                StartKind::Cold
            } else {
                StartKind::Warm
            }
        );
        if status == WarmStartStatus::Repaired {
            let projected = out.projected_start.unwrap();
            assert_eq!(projected.routes, [vec![2, 3], vec![], vec![4]]);
            assert_eq!(projected.unassigned, [5]);
        }
        for summary in &out.workers[4..] {
            assert!(!summary.warm_start_attempted);
            assert_eq!(summary.start, Some(StartKind::Cold));
        }
    }
}

#[test]
fn deadline_is_shared_through_callback_and_final_reduction() {
    let instance = model(true);
    let duration = Duration::from_millis(250);
    let cfg = config(Fleet::Exactly(4), Budget::Time(duration));
    let mut calls = 0;
    let out = solve_dispatch_parallel(
        &instance,
        &cfg,
        None,
        &ParallelOptions::default(),
        |event| {
            calls += 1;
            assert!(event.checked_at < duration);
            assert!(event.dispatched_at.unwrap() < duration);
            thread::sleep(duration + Duration::from_millis(5));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(calls, 1);
    assert_eq!(out.status, DispatchStatus::Feasible);
    assert_eq!(out.termination, ParallelTermination::Deadline);
    assert!(out.timings.shutdown_overrun > Duration::ZERO);
    assert!(out.best.unwrap().checked_at < duration);

    let options = ParallelOptions {
        started_at: Instant::now().checked_sub(duration * 2),
        ..Default::default()
    };
    let out = solve_dispatch_parallel(&instance, &cfg, None, &options, |_| {
        panic!("issued a callback after setup exhausted the budget")
    })
    .unwrap();
    assert_eq!(out.status, DispatchStatus::NoFeasibleFound);
    assert_eq!(out.termination, ParallelTermination::Deadline);
    assert_eq!(out.total_iterations(), 0);
    assert!(out.workers.iter().all(|worker| worker.best_cost.is_none()));
}

#[test]
fn sink_failure_is_fatal_and_stops_publication() {
    let instance = model(true);
    let cfg = config(Fleet::Exactly(4), Budget::Iterations(100));
    let mut callbacks = 0;
    let result =
        solve_dispatch_parallel(&instance, &cfg, None, &ParallelOptions::default(), |_| {
            callbacks += 1;
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "sentinel writer failure",
            ))
        });
    assert_eq!(callbacks, 1);
    assert!(
        matches!(result, Err(ParallelError::Sink(err)) if err.kind() == io::ErrorKind::BrokenPipe)
    );
}

#[test]
fn fixed_work_rejects_cooperation_and_selector_overrides() {
    let instance = model(true);
    let cfg = config(Fleet::Exactly(4), Budget::Iterations(0));
    for strategy in [ParallelStrategy::Portfolio, ParallelStrategy::Cooperative] {
        let result = solve_dispatch_parallel(
            &instance,
            &cfg,
            None,
            &ParallelOptions {
                strategy,
                ..Default::default()
            },
            |_| panic!("invalid configuration started a search"),
        );
        assert!(matches!(result, Err(ParallelError::InvalidOptions(_))));
    }
}
