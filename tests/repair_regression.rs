#![cfg(feature = "repair-profile")]

use std::{env, io, process::Command, thread, time::Duration};

use ails_rust::{
    checker::{check_routes, Cost, Fleet},
    dispatch::{solve_dispatch, DispatchConfig, DispatchStatus, WarmStartStatus},
    engine::{Budget, EngineConfig},
    improvement::{make_feasible_until, RepairOutcome},
    instance::{CoordinateStorage, Instance},
    parallel::{
        route_hash, solve_dispatch_parallel, worker_seeds, ParallelError, ParallelOptions,
        ParallelResult, ParallelTermination, StartKind, WORKER_COUNT,
    },
    repair_flags::{in_repair, set_mask},
    repair_profile::{
        configure, fingerprint, read_corpus, validate_state, write_corpus, ProfileMode, Site,
    },
    selectors::Selector,
    solution::Solution,
};

const SHARE_COLD: u32 = 1 << 18;
const REPAIR_OPTIMIZATIONS: u32 = SHARE_COLD - 1;
const EPSILON: f64 = 0.001;

fn unit(capacity: i64, demand: &[i64]) -> Instance {
    let dimension = demand.len() + 1;
    let costs = (0..dimension)
        .map(|from| (0..dimension).map(|to| u64::from(from != to)).collect())
        .collect();
    Instance::from_matrix(
        capacity,
        std::iter::once(0).chain(demand.iter().copied()).collect(),
        costs,
        dimension - 1,
    )
    .unwrap()
}

fn dirty(instance: &Instance, routes: Vec<Vec<usize>>) -> Solution {
    let mut solution = Solution::from_routes(instance.size(), routes, instance);
    solution.node_modified.fill(true);
    solution
}

fn assert_consistent(solution: &Solution, instance: &Instance, feasible: Option<Fleet>) {
    validate_state(solution, instance, feasible).unwrap();
    assert_eq!(
        solution.routes.iter().map(Vec::len).sum::<usize>(),
        instance.size() - 1
    );
}

#[test]
fn interrupt_at_the_same_move_boundary_and_reuse_scratch() {
    let instance = unit(10, &[6; 4]);
    let initial = dirty(&instance, vec![vec![1, 2], vec![3, 4]]);
    let fleet = Fleet::AtMost(4);
    let mut expected = None;

    for mask in [0, 1 << 6, (1 << 6) | (1 << 7), REPAIR_OPTIMIZATIONS] {
        set_mask(mask);
        let mut interrupted = [None; 2];
        let mut completed = None;
        for stop_after in 1..=512 {
            let mut candidate = initial.clone();
            let mut polls = 0;
            let report =
                make_feasible_until(&mut candidate, &instance, 4, fleet, EPSILON, &mut || {
                    polls += 1;
                    polls >= stop_after
                });
            match report.outcome {
                RepairOutcome::Interrupted => {
                    assert_consistent(&candidate, &instance, None);
                    assert!(candidate
                        .routes
                        .iter()
                        .enumerate()
                        .any(|(route, _)| { candidate.load(route) > instance.capacity }));
                    interrupted[report.moves as usize]
                        .get_or_insert_with(|| fingerprint(&candidate));
                }
                RepairOutcome::Feasible => {
                    assert_eq!(report.moves, 2);
                    assert_consistent(&candidate, &instance, Some(fleet));
                    completed = Some(fingerprint(&candidate));
                    break;
                }
                RepairOutcome::Stalled => panic!("two empty slots can accommodate the excess"),
            }
        }
        let actual = (
            interrupted[0].expect("stop before the first move"),
            interrupted[1].unwrap_or_else(|| panic!("mask {mask}: stop between the two moves")),
            completed.expect("repair finishes after enough polling opportunities"),
        );
        assert_eq!(actual.0, fingerprint(&initial));
        assert_eq!(&actual, expected.get_or_insert(actual), "mask {mask}");
        assert!(!in_repair());
    }
}

#[test]
fn interrupt_long_cached_scan_after_reentrant_repair() {
    set_mask(REPAIR_OPTIMIZATIONS);
    let mut demand = vec![0; 148];
    demand[..4].fill(6);
    let instance = unit(10, &demand);
    let initial = dirty(
        &instance,
        vec![(1..=2).chain(5..=148).collect(), vec![3, 4]],
    );
    let fleet = Fleet::AtMost(4);
    let short = unit(10, &[1, 1, 1, 1]);
    let short_initial = dirty(&short, vec![vec![1, 2, 3], vec![4], vec![]]);
    let mut candidate = initial.clone();
    let mut polls = 0;
    let report = make_feasible_until(&mut candidate, &instance, 148, fleet, EPSILON, &mut || {
        polls += 1;
        if polls < 16 {
            return false;
        }
        assert!(!in_repair());
        let mut inner = short_initial.clone();
        let exact = Fleet::Exactly(3);
        let nested = make_feasible_until(&mut inner, &short, 4, exact, EPSILON, &mut || false);
        assert_eq!(nested.outcome, RepairOutcome::Feasible);
        assert_eq!(nested.moves, 1);
        assert_consistent(&inner, &short, Some(exact));
        assert!(!in_repair());
        true
    });
    assert_eq!(report.outcome, RepairOutcome::Interrupted);
    assert_eq!(report.moves, 0);
    assert_eq!(fingerprint(&candidate), fingerprint(&initial));

    let mut baseline = initial;
    set_mask(0);
    let expected =
        make_feasible_until(&mut baseline, &instance, 148, fleet, EPSILON, &mut || false);
    set_mask(REPAIR_OPTIMIZATIONS);
    let actual = make_feasible_until(&mut candidate, &instance, 148, fleet, EPSILON, &mut || {
        false
    });
    assert_eq!(actual.outcome, RepairOutcome::Feasible);
    assert_eq!(actual.outcome, expected.outcome);
    assert_eq!(actual.moves, expected.moves);
    assert_eq!(fingerprint(&candidate), fingerprint(&baseline));
    assert_consistent(&candidate, &instance, Some(fleet));
}

fn dispatch_config(
    fleet: Fleet,
    seed: u64,
    iterations: u64,
    max_restarts: usize,
) -> DispatchConfig {
    DispatchConfig {
        fleet,
        engine: EngineConfig {
            budget: Budget::Iterations(iterations),
            selector: Some(Selector::En),
            seed,
            ..EngineConfig::default()
        },
        max_restarts,
    }
}

fn assert_dispatch_matches_serial(
    instance: &Instance,
    config: &DispatchConfig,
    mask: u32,
    previous: Option<&[Vec<i64>]>,
    repeats: usize,
) -> ParallelResult {
    set_mask(0);
    let seeds = worker_seeds(config.engine.seed);
    let oracle = seeds.map(|seed| {
        let mut serial_config = config.clone();
        serial_config.engine.seed = seed;
        let mut first = None;
        let mut emissions = 0_u64;
        let expected = solve_dispatch(instance, &serial_config, previous, |event| {
            first.get_or_insert(event.cost);
            emissions += 1;
        })
        .unwrap();
        (expected, first, emissions.checked_sub(1))
    });
    set_mask(mask);

    let mut last_run = None;
    for replay in 0..repeats {
        let caller = thread::current().id();
        let mut last_cost = None::<Cost>;
        let result = solve_dispatch_parallel(
            instance,
            config,
            previous,
            &ParallelOptions::default(),
            |event| {
                assert!(!in_repair());
                assert_eq!(thread::current().id(), caller);
                let incumbent = &event.incumbent;
                check_routes(
                    instance,
                    &incumbent.solution.routes,
                    config.fleet,
                    Some(incumbent.cost),
                )
                .unwrap();
                assert!(last_cost.is_none_or(|cost| incumbent.cost.as_f64() < cost.as_f64()));
                last_cost = Some(incumbent.cost);
                if (replay + event.worker_id) % 3 == 0 {
                    thread::yield_now();
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(result.termination, ParallelTermination::Completed);
        for (id, (worker, (serial, first, emission))) in
            result.workers.iter().zip(&oracle).enumerate()
        {
            assert_eq!(worker.worker_id, id);
            assert_eq!(worker.seed, seeds[id]);
            assert_eq!(worker.warm_start, serial.warm_start);
            assert_eq!(worker.restarts, serial.restarts);
            let expected_attempts = match serial.warm_start {
                WarmStartStatus::Accepted | WarmStartStatus::Repaired => 0,
                WarmStartStatus::NotProvided | WarmStartStatus::Rejected => serial.restarts + 1,
            };
            assert_eq!(worker.construction_attempts, expected_attempts);
            assert_eq!(worker.first_checked_cost, *first);
            assert_eq!(worker.best_emission_index, *emission);
            assert_eq!(worker.best_cost, serial.best.as_ref().map(|best| best.cost));
            assert_eq!(
                worker.best_iteration,
                serial.best.as_ref().map(|best| best.iteration)
            );
            assert_eq!(
                worker.best_route_hash,
                serial
                    .best
                    .as_ref()
                    .map(|best| { route_hash(instance, &best.solution.routes) })
            );
            assert_eq!(worker.stats.iterations, serial.stats.iterations);
            assert_eq!(worker.stats.repair_calls, serial.stats.repair_calls);
            assert_eq!(worker.stats.failed_repairs, serial.stats.failed_repairs);
            assert_eq!(worker.stats.accepted_moves, serial.stats.accepted_moves);
            assert_eq!(worker.stats.selector_calls, serial.stats.selector_calls);
            assert_eq!(
                worker.stats.selector_fallbacks,
                serial.stats.selector_fallbacks
            );
        }
        let expected_winner = oracle
            .iter()
            .enumerate()
            .filter_map(|(id, (serial, _, _))| serial.best.as_ref().map(|best| (id, best)))
            .min_by(|(id_a, a), (id_b, b)| {
                a.cost
                    .as_f64()
                    .total_cmp(&b.cost.as_f64())
                    .then(id_a.cmp(id_b))
            });
        if let Some((worker_id, expected)) = expected_winner {
            assert_eq!(result.status, DispatchStatus::Feasible);
            let winner = result.best.as_ref().unwrap();
            assert_eq!(winner.worker_id, worker_id);
            assert_eq!(winner.incumbent.cost, expected.cost);
            assert_eq!(winner.incumbent.solution.routes, expected.solution.routes);
            assert_eq!(
                winner.incumbent.solution.f.to_bits(),
                expected.solution.f.to_bits()
            );
            assert_eq!(last_cost, Some(expected.cost));
        } else {
            assert_eq!(result.status, DispatchStatus::NoFeasibleFound);
            assert!(result.best.is_none());
            assert!(last_cost.is_none());
        }
        last_run = Some(result);
    }
    last_run.unwrap()
}

fn assert_physical_cold_attempts(result: &ParallelResult, attempt: u64, expected: usize) {
    let mut bytes = Vec::new();
    write_corpus(
        &mut bytes,
        result
            .workers
            .iter()
            .map(|worker| worker.repair_profile.as_ref().unwrap()),
        &"0".repeat(64),
        true,
        40,
    )
    .unwrap();
    let corpus = read_corpus(bytes.as_slice()).unwrap();
    assert_eq!(
        corpus
            .states
            .iter()
            .filter(|record| record.site == Site::Cold(attempt))
            .count(),
        expected
    );
}

fn check_reentrant_publisher_and_cancellation(instance: &Instance, config: &DispatchConfig) {
    let nested_instance = unit(10, &[6, 4, 6, 4]);
    let nested_config = dispatch_config(Fleet::Exactly(2), 7, 1, 0);
    let options = ParallelOptions::default();
    let mut callbacks = 0;
    let result = solve_dispatch_parallel(instance, config, None, &options, |event| {
        callbacks += 1;
        assert!(!in_repair());
        check_routes(
            instance,
            &event.incumbent.solution.routes,
            config.fleet,
            Some(event.incumbent.cost),
        )
        .unwrap();
        let nested =
            solve_dispatch_parallel(&nested_instance, &nested_config, None, &options, |event| {
                assert!(!in_repair());
                check_routes(
                    &nested_instance,
                    &event.incumbent.solution.routes,
                    nested_config.fleet,
                    Some(event.incumbent.cost),
                )
                .unwrap();
                Ok(())
            })
            .unwrap();
        assert_eq!(nested.status, DispatchStatus::Feasible);
        assert!(nested
            .workers
            .iter()
            .all(|worker| worker.repair_profile.is_some()));
        Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "stop the outer dispatch",
        ))
    });
    assert_eq!(callbacks, 1);
    assert!(
        matches!(result, Err(ParallelError::Sink(error)) if error.kind() == io::ErrorKind::BrokenPipe)
    );
    assert!(!in_repair());
}

#[test]
fn parallel_cold_sharing_keeps_fixed_work_and_retries() {
    // Give the caller and all scoped worker threads the same mask without altering the
    // parent test process's environment or depending on an inherited thread-local value.
    const CHILD: &str = "REPAIR_REGRESSION_DISPATCH_CHILD";
    let Ok(mask) = env::var(CHILD) else {
        for mask in [REPAIR_OPTIMIZATIONS, REPAIR_OPTIMIZATIONS | SHARE_COLD] {
            let output = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "parallel_cold_sharing_keeps_fixed_work_and_retries",
                    "--nocapture",
                ])
                .env(CHILD, mask.to_string())
                .env("REPAIR_MASK", mask.to_string())
                .env("REPAIR_CAPTURE_BUDGET", "4096")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "mask {mask}\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    };
    let mask = mask.parse::<u32>().unwrap();
    let physical_first_attempts = if mask & SHARE_COLD == 0 {
        WORKER_COUNT
    } else {
        1
    };
    configure(ProfileMode::Capture, 1).unwrap();

    let toy = Instance::parse_with_storage(
        include_str!("../vendor/ails-java/data/E-n22-k4.vrp"),
        true,
        40,
        CoordinateStorage::OnDemand,
    )
    .unwrap();
    let config = dispatch_config(Fleet::Exactly(4), 41, 4, 4);
    let feasible = assert_dispatch_matches_serial(&toy, &config, mask, None, 50);
    assert!(feasible.workers.iter().all(|worker| worker.restarts == 0));
    assert_physical_cold_attempts(&feasible, 0, physical_first_attempts);

    let stalled = unit(10, &[1, 2, 2, 2, 3, 5, 6, 9]);
    let mut retry = dispatch_config(Fleet::AtMost(3), 0, 1, 0);
    let failed = assert_dispatch_matches_serial(&stalled, &retry, mask, None, 1);
    assert!(failed
        .workers
        .iter()
        .all(|worker| worker.stats.failed_repairs == 1));
    assert_physical_cold_attempts(&failed, 0, physical_first_attempts);

    retry.max_restarts = 4;
    let recovered = assert_dispatch_matches_serial(&stalled, &retry, mask, None, 1);
    assert_eq!(recovered.workers[0].restarts, 3);
    assert_eq!(recovered.status, DispatchStatus::Feasible);
    assert_physical_cold_attempts(&recovered, 0, physical_first_attempts);
    assert_physical_cold_attempts(&recovered, 1, WORKER_COUNT);

    let previous: Vec<Vec<_>> = feasible
        .best
        .unwrap()
        .incumbent
        .solution
        .routes
        .iter()
        .map(|route| {
            route
                .iter()
                .map(|&node| toy.external_id(node).unwrap())
                .collect()
        })
        .collect();
    let warm = assert_dispatch_matches_serial(&toy, &config, mask, Some(&previous), 1);
    assert_eq!(warm.warm_start, WarmStartStatus::Accepted);
    assert!(warm
        .workers
        .iter()
        .all(|worker| worker.start == Some(StartKind::Warm)));
    assert_physical_cold_attempts(&warm, 0, 0);

    check_reentrant_publisher_and_cancellation(&toy, &config);
    let mut expired = config.clone();
    expired.engine.budget = Budget::Time(Duration::ZERO);
    let deadline =
        solve_dispatch_parallel(&toy, &expired, None, &ParallelOptions::default(), |_| {
            panic!("published an incumbent after the deadline")
        })
        .unwrap();
    assert_eq!(deadline.termination, ParallelTermination::Deadline);
    assert!(deadline.best.is_none());
    let clean = assert_dispatch_matches_serial(&toy, &config, mask, None, 1);
    assert_physical_cold_attempts(&clean, 0, physical_first_attempts);
}
