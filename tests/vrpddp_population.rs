use ails_rust::vrpddp::{solve_traced, Instance, Options, Strategy};
use std::collections::HashSet;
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
fn population_replays_and_preserves_the_separate_trajectory() {
    let inst = data(16);
    let options = Options {
        workers: 2,
        iterations: 50,
        time_limit: None,
        seed: 530,
        pool_limit: 7,
        ..Options::default()
    };
    let (_, reference) = solve_traced(&inst, &options, None, Strategy::Dual).unwrap();
    for name in ["population_inherit", "population_relink", "population"] {
        let strategy = name.parse().unwrap();
        let (first, workers) = solve_traced(&inst, &options, None, strategy).unwrap();
        let (again, replay) = solve_traced(&inst, &options, None, strategy).unwrap();
        assert_eq!(first.iterations, 100);
        assert_eq!(first.best, again.best);
        assert_eq!(first.pool, again.pool);
        assert_eq!(inst.evaluate(&first.best.routes).unwrap(), first.best);
        assert_eq!(workers[1].cost, reference[1].cost);
        assert_eq!(
            workers[1].trace.attempted_moves,
            reference[1].trace.attempted_moves
        );
        assert_eq!(workers[0].trace.population, replay[0].trace.population);
        let counts = workers[0].trace.population.as_ref().unwrap();
        assert!(counts["inheritances"] > 0 && counts["decodes"] > 0);
        assert_eq!(counts.contains_key("relinks"), name != "population_inherit");
        assert_eq!(counts.contains_key("repair_proofs"), name == "population");
        assert!(counts["members"] <= 12);
        assert!(first.pool.starts_with(&first.best.routes));
        assert!(first.pool.len() <= 7 + first.best.routes.len());
        assert_eq!(
            first.pool.len(),
            first.pool.iter().collect::<HashSet<_>>().len()
        );
        assert!(first.pool.iter().all(|r| inst.route_cost(r).is_some()));
    }
}
#[test]
fn interrupted_worker_keeps_verified_warm_solution() {
    let inst = data(20);
    let mut options = Options {
        workers: 2,
        iterations: 60,
        time_limit: None,
        ..Options::default()
    };
    let (start, _) = solve_traced(&inst, &options, None, Strategy::Dual).unwrap();
    for dt in [
        Duration::ZERO,
        Duration::from_micros(1),
        Duration::from_millis(5),
    ] {
        options.time_limit = Some(dt);
        let (out, _) =
            solve_traced(&inst, &options, Some(&start.best), Strategy::Population).unwrap();
        assert!(out.best.cost <= start.best.cost);
        assert_eq!(inst.evaluate(&out.best.routes).unwrap(), out.best);
    }
    let mut bad = start.best;
    bad.cost += 1;
    assert!(solve_traced(&inst, &options, Some(&bad), Strategy::Population).is_err());
    options.workers = 1;
    assert!(solve_traced(&inst, &options, None, Strategy::Population).is_err());
}

#[test]
fn population_joint_keeps_the_joint_worker_and_all_operators() {
    let inst = data(16);
    let opts = Options {
        workers: 2,
        seed: 530,
        time_limit: None,
        iterations: 35,
        ..Options::default()
    };
    let (_, dual) = solve_traced(&inst, &opts, None, Strategy::Dual).unwrap();
    let (answer, traces) =
        solve_traced(&inst, &opts, None, "population_joint".parse().unwrap()).unwrap();
    assert_eq!(
        traces[1].trace.attempted_moves,
        dual[0].trace.attempted_moves
    );
    assert_eq!(traces[1].cost, dual[0].cost);
    assert!(answer.best.cost <= dual[0].cost);
    assert_eq!(inst.evaluate(&answer.best.routes).unwrap(), answer.best);
    let c = traces[0].trace.population.as_ref().unwrap();
    for metric in [
        "inheritances",
        "relinks",
        "guide_steps",
        "repair_proofs",
        "decodes",
    ] {
        assert!(c[metric] > 0, "{metric}");
    }
}
