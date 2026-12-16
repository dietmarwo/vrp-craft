use ails_rust::vrpddp::{solve_traced, Instance, Options, Strategy};
use std::time::Duration;

fn data(n: usize) -> Instance {
    Instance::new(
        10,
        (1..=n).map(|i| (i * 7 % 10) as i64).collect(),
        (1..=n).map(|i| (i * 3 % 8) as i64).collect(),
        (0..=n)
            .map(|i| {
                (0..=n)
                    .map(|j| ((i + j + 5 * i.abs_diff(j)) % 13) as i64 + 1)
                    .collect()
            })
            .collect(),
    )
    .unwrap()
}

#[test]
fn checked_seeds_replay_at_fixed_work() {
    let inst = data(16);
    let opts = Options {
        workers: 2,
        time_limit: None,
        iterations: 24,
        seed: 530,
        pool_limit: 5,
        ..Options::default()
    };
    for name in [
        "warm_nn",
        "warm_tour",
        "warm_diverse",
        "warm_split",
        "warm_regret",
        "warm_restart",
        "warm_trim",
        "warm_fast",
    ] {
        let strategy: Strategy = name.parse().unwrap();
        let (answer, traces) = solve_traced(&inst, &opts, None, strategy).unwrap();
        let (replayed, again) = solve_traced(&inst, &opts, None, strategy).unwrap();
        assert_eq!(answer.best, replayed.best);
        assert_eq!(answer.pool, replayed.pool);
        assert!(answer.pool.starts_with(&answer.best.routes));
        assert!(answer.pool.len() <= answer.best.routes.len() + 5);
        assert_eq!(inst.evaluate(&answer.best.routes).unwrap(), answer.best);
        assert_eq!(traces.len(), 2);
        for (i, worker) in traces.iter().enumerate() {
            assert!(worker.trace.warm_started);
            assert_eq!(worker.trace.warm, again[i].trace.warm);
            let counts = worker.trace.warm.as_ref().unwrap();
            assert_eq!(counts["tours"], 1);
            assert!(worker.cost as u64 <= counts["start_cost"]);
            assert_eq!(
                counts.contains_key("split_calls"),
                i == 1 && !matches!(name, "warm_nn" | "warm_tour" | "warm_diverse")
            );
            assert_eq!(
                counts.contains_key("regret_calls"),
                i == 1
                    && matches!(
                        name,
                        "warm_regret" | "warm_restart" | "warm_trim" | "warm_fast"
                    )
            );
        }
        if matches!(name, "warm_nn" | "warm_tour") {
            assert_eq!(
                traces[0].trace.warm.as_ref().unwrap()["start_hash"],
                traces[1].trace.warm.as_ref().unwrap()["start_hash"]
            );
        }
    }
}

#[test]
fn constant_objective_triggers_reconstruction_but_preserves_incumbent() {
    let n = 5;
    let inst = Instance::new(10, vec![1; n], vec![1; n], vec![vec![1; n + 1]; n + 1]).unwrap();
    let opts = Options {
        workers: 2,
        iterations: 1250,
        time_limit: None,
        ..Options::default()
    };
    let (plan, traces) = solve_traced(&inst, &opts, None, Strategy::WarmRestart).unwrap();
    assert_eq!(plan.best.cost, 11);
    for w in traces {
        assert_eq!(w.trace.restarts, 1);
        assert_eq!(w.trace.warm.unwrap()["rebuilt"], 1);
        assert_eq!(w.cost, 11);
    }
}

#[test]
fn warm_validation_and_expiry() {
    let inst = data(19);
    let mut opts = Options {
        workers: 2,
        iterations: 60,
        time_limit: None,
        ..Options::default()
    };
    let (good, _) = solve_traced(&inst, &opts, None, Strategy::WarmFast).unwrap();
    for seconds in [
        Duration::ZERO,
        Duration::from_micros(1),
        Duration::from_millis(1),
    ] {
        opts.time_limit = Some(seconds);
        let (out, _) = solve_traced(&inst, &opts, Some(&good.best), Strategy::WarmTrim).unwrap();
        assert!(out.best.cost <= good.best.cost);
        assert_eq!(inst.evaluate(&out.best.routes).unwrap(), out.best);
    }
    let mut invalid = good.best;
    invalid.cost += 1;
    assert!(solve_traced(&inst, &opts, Some(&invalid), Strategy::WarmTrim).is_err());
    opts.workers = 1;
    assert!(solve_traced(&inst, &opts, None, Strategy::WarmTrim).is_err());
}
