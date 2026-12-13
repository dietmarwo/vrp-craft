use super::*;
use crate::{
    checker::{check_routes, Fleet},
    dispatch::solve_dispatch,
    engine::EngineConfig,
    instance::CoordinateStorage,
};
use std::{collections::HashSet, rc::Rc};

fn small() -> Instance {
    Instance::from_matrix(
        10,
        vec![0, 2, 2, 2],
        vec![
            vec![0, 1, 1, 1],
            vec![1, 0, 1, 1],
            vec![1, 1, 0, 1],
            vec![1, 1, 1, 0],
        ],
        3,
    )
    .unwrap()
}

fn config(fleet: Fleet, budget: Budget) -> DispatchConfig {
    DispatchConfig {
        fleet,
        engine: EngineConfig {
            seed: 41,
            budget,
            selector: Some(Selector::En),
            ..EngineConfig::default()
        },
        max_restarts: 4,
    }
}

fn example(rounded: bool) -> Instance {
    Instance::parse_with_storage(
        include_str!("../../vendor/ails-java/data/E-n22-k4.vrp"),
        rounded,
        40,
        CoordinateStorage::OnDemand,
    )
    .unwrap()
}

#[test]
fn seed_offsets_are_disjoint_including_wraparound() {
    for master in [0, 41, 1 << 48, (1 << 48) + 41, u64::MAX] {
        let seeds = worker_seeds(master);
        let mut offsets = HashSet::new();
        assert_eq!(seeds[0], master);
        assert_eq!(seeds, worker_seeds(master));
        for seed in seeds {
            for offset in 0..=4 {
                assert!(offsets.insert(seed.wrapping_add(offset) & STREAM_MASK));
            }
        }
        assert_eq!(offsets.len(), WORKER_COUNT * 5);
    }
    assert_ne!(worker_seeds(41)[1..], worker_seeds((1 << 48) + 41)[1..]);
}

#[test]
fn equal_cost_winner_uses_worker_zero_and_zero_iterations_still_initialize() {
    let instance = small();
    let config = config(Fleet::Exactly(2), Budget::Iterations(0));
    let mut emitted = 0;
    let result = solve_dispatch_parallel(
        &instance,
        &config,
        None,
        &ParallelOptions::default(),
        |_| {
            emitted += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(result.best.as_ref().unwrap().worker_id, 0);
    assert_eq!(result.termination, ParallelTermination::Completed);
    assert_eq!(result.total_iterations(), 0);
    assert_eq!(emitted, 1);
    assert!(result
        .workers
        .iter()
        .all(|worker| worker.construction_attempts == 1));
}

#[test]
fn each_independent_worker_replays_serial_cold_and_warm_for_both_cost_models() {
    for rounded in [true, false] {
        let instance = example(rounded);
        assert!(instance.uses_on_demand_distances());
        let config = config(
            if rounded {
                Fleet::Exactly(4)
            } else {
                Fleet::AtMost(4)
            },
            Budget::Iterations(8),
        );
        let original = solve_dispatch(&instance, &config, None, |_| {}).unwrap();
        let previous: Vec<Vec<_>> = original
            .best
            .unwrap()
            .solution
            .routes
            .iter()
            .map(|route| {
                route
                    .iter()
                    .map(|&node| instance.external_id(node).unwrap())
                    .collect()
            })
            .collect();
        for previous in [None, Some(previous.as_slice())] {
            let seen_on_caller = Rc::new(Cell::new(None));
            let caller = thread::current().id();
            let result = solve_dispatch_parallel(
                &instance,
                &config,
                previous,
                &ParallelOptions::default(),
                |event| {
                    assert_eq!(thread::current().id(), caller);
                    let cost = event.incumbent.cost;
                    assert!(seen_on_caller
                        .get()
                        .is_none_or(|last| strictly_better(cost, last)));
                    assert!(event.dispatched_at.unwrap() >= event.checked_at);
                    seen_on_caller.set(Some(cost));
                    Ok(())
                },
            )
            .unwrap();
            let serial: Vec<_> = worker_seeds(config.engine.seed)
                .into_iter()
                .map(|seed| {
                    let mut replay = config.clone();
                    replay.engine.seed = seed;
                    solve_dispatch(&instance, &replay, previous, |_| {}).unwrap()
                })
                .collect();

            for (worker, serial) in result.workers.iter().zip(&serial) {
                assert_eq!(worker.stats.iterations, serial.stats.iterations);
                assert_eq!(worker.stats.repair_calls, serial.stats.repair_calls);
                assert_eq!(worker.stats.failed_repairs, serial.stats.failed_repairs);
                assert_eq!(worker.stats.accepted_moves, serial.stats.accepted_moves);
                assert_eq!(worker.stats.selector_calls, serial.stats.selector_calls);
                assert_eq!(
                    worker.stats.selector_fallbacks,
                    serial.stats.selector_fallbacks
                );
                assert_eq!(worker.restarts, serial.restarts);
                assert_eq!(worker.warm_start, serial.warm_start);
                let replay = serial.best.as_ref().unwrap();
                assert_eq!(worker.best_cost, Some(replay.cost));
                assert_eq!(worker.best_iteration, Some(replay.iteration));
                assert_eq!(
                    worker.best_route_hash,
                    Some(route_hash(&instance, &replay.solution.routes))
                );
            }
            let (id, serial_winner) = serial
                .into_iter()
                .enumerate()
                .map(|(id, serial)| (id, serial.best.unwrap()))
                .min_by(|(id_a, a), (id_b, b)| cost_order(a.cost, b.cost).then(id_a.cmp(id_b)))
                .unwrap();
            let winner = result.best.unwrap();
            assert_eq!(winner.worker_id, id);
            assert_eq!(winner.incumbent.cost, serial_winner.cost);
            assert_eq!(
                winner.incumbent.solution.routes,
                serial_winner.solution.routes
            );
            check_routes(
                &instance,
                &winner.incumbent.solution.routes,
                config.fleet,
                Some(winner.incumbent.cost),
            )
            .unwrap();
        }
    }
}

fn snapshot(worker_id: usize, emission_index: u64, cost: u128) -> ParallelIncumbent {
    ParallelIncumbent {
        incumbent: Arc::new(Incumbent {
            solution: Solution::new(1, 0),
            cost: Cost::Integer(cost),
            iteration: emission_index,
        }),
        worker_id,
        emission_index,
        checked_at: Duration::from_nanos(emission_index),
        start: StartKind::Cold,
        dispatched_at: None,
    }
}

fn publisher(
    runtime: &Runtime,
    sink: impl FnMut(&ParallelIncumbent) -> io::Result<()>,
) -> Publisher<'_, impl FnMut(&ParallelIncumbent) -> io::Result<()>> {
    Publisher {
        sink,
        runtime,
        next_poll: Instant::now(),
        best_sent: None,
        last_by_worker: [None; WORKER_COUNT],
        timings: ParallelTimings::default(),
    }
}

#[test]
fn slow_sink_does_not_hold_mailbox_and_peer_keeps_first_and_latest() {
    use std::sync::mpsc;

    let runtime = Runtime::new(Instant::now(), None, false);
    let mailbox = &runtime.mailboxes[7];
    let (first_ready, wait_first) = mpsc::channel();
    let (sink_entered, wait_sink) = mpsc::channel();
    let (peer_finished, wait_peer) = mpsc::channel();
    let timeout = Duration::from_secs(2);
    let mut events = Vec::new();

    thread::scope(|scope| {
        scope.spawn(move || {
            mailbox.put(snapshot(7, 0, 10)).unwrap();
            first_ready.send(()).unwrap();
            wait_sink.recv_timeout(timeout).unwrap();
            for (index, cost) in [(1, 9), (2, 8), (3, 7)] {
                mailbox.put(snapshot(7, index, cost)).unwrap();
            }
            peer_finished.send(()).unwrap();
        });
        wait_first.recv_timeout(timeout).unwrap();

        let mut writer = publisher(&runtime, |event| {
            if event.emission_index == 0 {
                sink_entered.send(()).unwrap();
                wait_peer.recv_timeout(timeout).unwrap();
            }
            events.push(event.emission_index);
            Ok(())
        });
        assert!(writer.drain(true));
        assert!(writer.drain(true));
    });

    assert_eq!(events, [0, 3]);
    assert_eq!(mailbox.coalesced().unwrap(), 2);
    assert!(runtime.failure.lock().unwrap().is_none());
}

#[test]
fn sink_error_after_visible_incumbent_cancels_publication() {
    let runtime = Runtime::new(Instant::now(), None, false);
    let mut visible = Vec::new();
    let mut writer = publisher(&runtime, |event| {
        if event.emission_index == 1 {
            return Err(io::Error::other("writer failed"));
        }
        visible.push(event.emission_index);
        Ok(())
    });
    runtime.publish(&snapshot(0, 0, 10)).unwrap();
    assert!(writer.drain(true));
    runtime.publish(&snapshot(0, 1, 9)).unwrap();
    assert!(writer.drain(true));
    runtime.publish(&snapshot(0, 2, 8)).unwrap();
    assert!(!writer.drain(true));
    drop(writer);
    assert_eq!(visible, [0]);
    assert!(runtime.stopped());
    assert!(matches!(
        runtime.failure.lock().unwrap().as_ref(),
        Some(ParallelError::Sink(error)) if error.to_string() == "writer failed"
    ));

    let instance = small();
    let config = config(Fleet::Exactly(1), Budget::Iterations(u64::MAX));
    let result = solve_dispatch_parallel(
        &instance,
        &config,
        None,
        &ParallelOptions::default(),
        |_| Err(io::Error::other("dispatch writer failed")),
    );
    assert!(matches!(result, Err(ParallelError::Sink(_))));
}

fn shared<'a>(instance: &'a Instance, runtime: &'a Runtime) -> WorkerInputs<'a> {
    WorkerInputs {
        instance,
        runtime,
        previous_provided: false,
        projected: None,
        projection_unchanged: false,
        diverse: false,
        detailed: false,
        cooperative: false,
        hooks: WorkerTestHooks::default(),
    }
}

#[test]
fn peer_panic_and_mismatched_objective_cancel_search() {
    let instance = small();
    let config = config(Fleet::Exactly(1), Budget::Iterations(1));
    let runtime = Runtime::new(Instant::now(), None, false);
    thread::scope(|scope| {
        let peer = scope.spawn(|| {
            shared(&instance, &runtime).run_guarded(&config, 6, &|_| panic!("peer failed"))
        });
        assert!(peer.join().unwrap().is_none());
    });
    assert!(runtime.stopped());
    assert!(matches!(
        runtime.failure.into_inner().unwrap(),
        Some(ParallelError::Panic { worker_id: 6, message }) if message == "peer failed"
    ));

    let runtime = Runtime::new(Instant::now(), None, false);
    let mut incumbents = WorkerIncumbents {
        inputs: shared(&instance, &runtime),
        config: &config,
        worker_id: 2,
        best: None,
        first: None,
        check_time: Duration::ZERO,
        notify: &|_| false,
    };
    let mut solution = Solution::from_routes(instance.size(), vec![vec![1, 2, 3]], &instance);
    assert!(incumbents.check(0, StartKind::Cold, &solution));
    solution.f += 1.0;
    assert!(!incumbents.check(1, StartKind::Cold, &solution));
    assert!(runtime.stopped());
    assert_eq!(incumbents.best.unwrap().incumbent.iteration, 0);
    assert!(matches!(
        runtime.failure.lock().unwrap().as_ref(),
        Some(ParallelError::Dispatch {
            worker_id: 2,
            source: DispatchError::Checker(_)
        })
    ));
}

#[test]
fn deadline_includes_prior_loading_and_independent_proofs_stay_distinct() {
    let instance = small();
    let config = config(Fleet::Exactly(2), Budget::Time(Duration::from_millis(1)));
    let options = ParallelOptions {
        started_at: Some(Instant::now() - Duration::from_secs(1)),
        ..ParallelOptions::default()
    };
    let result = solve_dispatch_parallel(&instance, &config, None, &options, |_| {
        panic!("an expired deadline cannot dispatch")
    })
    .unwrap();
    assert_eq!(result.status, DispatchStatus::NoFeasibleFound);
    assert_eq!(result.termination, ParallelTermination::Deadline);
    assert!(result.timings.shutdown_overrun >= Duration::from_millis(999));
    assert!(result
        .workers
        .iter()
        .all(|worker| worker.construction_attempts == 0));

    let impossible = DispatchConfig {
        fleet: Fleet::Exactly(4),
        ..config
    };
    let proof = solve_dispatch_parallel(&instance, &impossible, None, &options, |_| {
        panic!("a capacity proof cannot dispatch")
    })
    .unwrap();
    assert_eq!(proof.termination, ParallelTermination::ProvenInfeasible);
    assert!(matches!(proof.status, DispatchStatus::ProvenInfeasible(_)));
}

#[test]
fn mid_launch_failure_cancels_and_joins_already_started_peers() {
    let instance = small();
    let config = config(Fleet::Exactly(1), Budget::Iterations(0));
    let configs = worker_configs(&config, ParallelStrategy::Independent, 0);
    let runtime = Runtime::new(Instant::now(), None, false);
    let mut shared = shared(&instance, &runtime);
    shared.hooks.fail_spawn = Some(3);

    let mut writer = publisher(&runtime, |_| panic!("a cancelled launch cannot publish"));
    let outcomes = run_workers(shared, &configs, &mut writer);
    assert!(runtime.stopped());
    assert!(outcomes[1..3].iter().all(Option::is_some));
    assert!(outcomes[3..].iter().all(Option::is_none));
    assert!(matches!(
        runtime.failure.lock().unwrap().as_ref(),
        Some(ParallelError::Spawn { worker_id: 3, source }) if source.to_string() == "simulated spawn failure"
    ));
}

#[test]
fn caller_detects_poisoned_mailbox_while_waiting_for_peer() {
    let instance = small();
    let config = config(Fleet::Exactly(1), Budget::Iterations(0));
    let configs = worker_configs(&config, ParallelStrategy::Independent, 0);
    let runtime = Runtime::new(Instant::now(), None, false);
    let mut inputs = shared(&instance, &runtime);
    let mailbox = &runtime.mailboxes[1];
    let poison = || {
        let injected = catch_unwind(|| {
            let _pending = mailbox.pending.lock().unwrap();
            panic!("poison mailbox after worker 0 retires");
        });
        assert!(injected.is_err());
        mailbox.dirty.store(true, AtomicOrdering::Release);
    };
    let wait_for_cancellation = |worker_id| {
        if worker_id == 1 {
            let timeout = Instant::now() + Duration::from_secs(2);
            while !runtime.stopped() && Instant::now() < timeout {
                thread::park_timeout(Duration::from_millis(1));
            }
            assert!(runtime.stopped(), "caller never cancelled the waiting peer");
        }
    };
    inputs.hooks.before_wait = Some(&poison);
    inputs.hooks.peer_start = Some(&wait_for_cancellation);

    let mut writer = publisher(&runtime, |_| Ok(()));
    let outcomes = run_workers(inputs, &configs, &mut writer);
    assert!(outcomes[0].as_ref().unwrap().best.is_some());
    assert!(outcomes[1].is_some());
    assert!(matches!(
        runtime.failure.lock().unwrap().as_ref(),
        Some(ParallelError::MailboxPoisoned { worker_id: 1 })
    ));
}
