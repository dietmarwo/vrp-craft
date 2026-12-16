use std::collections::HashSet;
use std::time::Duration;

use ails_rust::vrpddp::{solve_traced, IlsMode, Instance, Options, Outcome, Solution, Strategy};

fn exchange_fixture() -> Instance {
    Instance::new(
        7,
        vec![3, 0, 1, 1, 0, 1],
        vec![1, 1, 2, 3, 1, 0],
        vec![
            vec![0, 17, 3, 5, 2, 15, 7],
            vec![17, 0, 25, 23, 6, 19, 5],
            vec![3, 25, 0, 3, 20, 21, 5],
            vec![5, 23, 3, 0, 26, 29, 10],
            vec![2, 6, 20, 26, 0, 14, 14],
            vec![15, 19, 21, 29, 14, 0, 20],
            vec![7, 5, 5, 10, 14, 20, 0],
        ],
    )
    .unwrap()
}

fn warm_fixture() -> Instance {
    Instance::new(
        3,
        vec![2, 2],
        vec![2, 2],
        vec![vec![0, 4, 5], vec![4, 10, 1], vec![5, 1, 10]],
    )
    .unwrap()
}

fn options() -> Options {
    Options {
        seed: 17,
        workers: 2,
        iterations: 16,
        time_limit: None,
        pool_limit: 5,
        ..Options::default()
    }
}

fn assert_checked(inst: &Instance, opts: &Options, result: &Outcome) {
    assert_eq!(inst.evaluate(&result.best.routes).unwrap(), result.best);
    assert!(result.pool.starts_with(&result.best.routes));
    assert!(result.pool.len() <= result.best.routes.len() + opts.pool_limit);
    assert_eq!(
        result.pool.len(),
        result.pool.iter().collect::<HashSet<_>>().len()
    );
    for route in &result.pool {
        assert!(inst.route_cost(route).is_some());
        assert_eq!(route.len(), route.iter().collect::<HashSet<_>>().len());
    }
}

#[test]
fn workers_adopt_peer_covers_and_replay_fixed_work() {
    let inst = exchange_fixture();
    let opts = options();
    let strategy: Strategy = "dual_elite".parse().unwrap();
    assert_eq!(strategy, Strategy::DualElite);
    let (first, workers) = solve_traced(&inst, &opts, None, strategy).unwrap();
    let (second, repeat) = solve_traced(&inst, &opts, None, strategy).unwrap();

    assert_checked(&inst, &opts, &first);
    assert_eq!(first.best, second.best);
    assert_eq!(first.pool, second.pool);
    assert_eq!(first.iterations, 2 * opts.iterations);
    assert_eq!(first.iterations, second.iterations);
    assert_eq!(first.accepted, second.accepted);
    assert_eq!(first.improvements, second.improvements);
    assert_eq!(workers.len(), 2);
    assert_eq!(workers[0].mode, IlsMode::Joint);
    assert_eq!(workers[1].mode, IlsMode::Separate);
    for (worker, again) in workers.iter().zip(repeat.iter()) {
        assert_eq!(worker.mode, again.mode);
        assert_eq!(worker.cost, again.cost);
        assert_eq!(worker.iterations, opts.iterations);
        assert!(worker.trace.elite_adoptions > 0);
        assert!(worker.trace.elite_received >= worker.trace.elite_adoptions);
        assert_eq!(worker.trace.elite_adoptions, again.trace.elite_adoptions);
        assert_eq!(worker.trace.elite_received, again.trace.elite_received);
        assert_eq!(worker.trace.elite_offers, again.trace.elite_offers);
        assert_eq!(worker.trace.attempted_moves, again.trace.attempted_moves);
    }
}

#[test]
fn checked_warm_covers_resume_only_compatible_workers() {
    let inst = warm_fixture();
    let opts = options();
    let cases = [
        (inst.fallback(), [true, true]),
        (
            inst.evaluate(&[vec![1, 4], vec![2, 3]]).unwrap(),
            [false, true],
        ),
        (
            inst.evaluate(&[vec![1], vec![2], vec![3], vec![4]])
                .unwrap(),
            [false, false],
        ),
    ];

    for (warm, seeds) in cases {
        let (result, workers) =
            solve_traced(&inst, &opts, Some(&warm), Strategy::DualElite).unwrap();
        assert!(result.best.cost <= warm.cost);
        assert_checked(&inst, &opts, &result);
        assert_eq!(
            [workers[0].trace.warm_started, workers[1].trace.warm_started],
            seeds
        );
    }

    let warm = inst.evaluate(&[vec![1, 4], vec![2, 3]]).unwrap();
    let (_, independent) = solve_traced(&inst, &opts, Some(&warm), Strategy::Dual).unwrap();
    for worker in independent {
        assert!(!worker.trace.warm_started);
        assert_eq!(worker.trace.elite_offers, 0);
        assert_eq!(worker.trace.elite_received, 0);
        assert_eq!(worker.trace.elite_adoptions, 0);
    }
}

#[test]
fn deadline_and_iteration_limits_retain_the_checked_warm_best() {
    let inst = warm_fixture();
    let warm = inst
        .evaluate(&[vec![1], vec![2], vec![3], vec![4]])
        .unwrap();
    let opts = options();
    for stopped in [
        Options {
            iterations: 0,
            ..opts.clone()
        },
        Options {
            time_limit: Some(Duration::ZERO),
            ..opts.clone()
        },
    ] {
        let (result, workers) =
            solve_traced(&inst, &stopped, Some(&warm), Strategy::DualElite).unwrap();
        assert_eq!(result.best, warm);
        assert_eq!(result.iterations, 0);
        assert!(workers.is_empty());
    }

    let timed = Options {
        time_limit: Some(Duration::from_millis(5)),
        ..opts
    };
    let (result, workers) = solve_traced(&inst, &timed, Some(&warm), Strategy::DualElite).unwrap();
    assert_checked(&inst, &timed, &result);
    assert!(result.best.cost <= warm.cost);
    assert!(result.iterations <= 2 * timed.iterations);
    assert!(workers
        .iter()
        .all(|worker| worker.iterations <= timed.iterations));

    let deadline_only = Options {
        iterations: u64::MAX,
        ..timed
    };
    let (result, _) =
        solve_traced(&inst, &deadline_only, Some(&warm), Strategy::DualElite).unwrap();
    assert_checked(&inst, &deadline_only, &result);
    assert!(result.best.cost <= warm.cost);
}

#[test]
fn rejects_inconsistent_warm_covers_and_single_worker() {
    let inst = warm_fixture();
    let opts = options();
    let warm = Solution {
        cost: 1,
        ..inst.fallback()
    };
    assert!(solve_traced(&inst, &opts, Some(&warm), Strategy::DualElite).is_err());
    let single = Options { workers: 1, ..opts };
    assert!(solve_traced(&inst, &single, None, Strategy::DualElite).is_err());
}
