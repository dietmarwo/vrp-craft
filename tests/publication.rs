use ails_rust::{
    checker::{check_routes, Cost, Fleet},
    dispatch::{
        solve_dispatch, solve_dispatch_experimental, DispatchConfig, DispatchExperiments,
        DispatchResult, Incumbent, WarmStartStatus,
    },
    engine::{Budget, EngineConfig, Publication},
    instance::Instance,
    parallel::{solve_dispatch_parallel_experimental, ParallelOptions},
};

fn config(fleet: Fleet, iterations: u64) -> DispatchConfig {
    DispatchConfig {
        engine: EngineConfig {
            seed: 31001,
            budget: Budget::Iterations(iterations),
            ..EngineConfig::default()
        },
        fleet,
        max_restarts: 8,
    }
}

fn run(
    instance: &Instance,
    config: &DispatchConfig,
    previous: &[Vec<i64>],
    publication: Publication,
) -> (DispatchResult, Vec<Cost>) {
    let mut costs = Vec::new();
    let (result, _) = solve_dispatch_experimental(
        instance,
        config,
        Some(previous),
        DispatchExperiments {
            packing_fallback: false,
            publication,
        },
        |incumbent| {
            check_snapshot(instance, config.fleet, incumbent);
            costs.push(incumbent.cost);
        },
    )
    .unwrap();
    assert_eq!(result.warm_start, WarmStartStatus::Accepted);
    (result, costs)
}

fn check_snapshot(instance: &Instance, fleet: Fleet, incumbent: &Incumbent) {
    let solution = &incumbent.solution;
    check_routes(instance, &solution.routes, fleet, Some(incumbent.cost)).unwrap();
    for (route, customers) in solution.routes.iter().enumerate() {
        assert!(!customers.is_empty());
        let depot = solution.depot(route);
        assert_eq!(solution.next(depot), customers[0]);
        assert_eq!(solution.prev(depot), *customers.last().unwrap());
        for &customer in customers {
            assert_eq!(solution.route_of(customer), route);
        }
    }
}

fn clustered(groups: &[usize]) -> Instance {
    let size = groups.len() + 1;
    let mut matrix = vec![vec![0; size]; size];
    for a in 0..size {
        for b in a + 1..size {
            let cost = if a == 0 {
                10
            } else if groups[a - 1] == groups[b - 1] {
                (b - a) as u64
            } else {
                100
            };
            matrix[a][b] = cost;
            matrix[b][a] = cost;
        }
    }
    let mut demands = vec![1; size];
    demands[0] = 0;
    Instance::from_matrix(4, demands, matrix, size - 1).unwrap()
}

#[test]
fn sweep_offers_intra_improvement_before_inter_improvement() {
    let instance = clustered(&[0, 0, 0, 0, 1, 1]);
    let previous = [vec![2, 4, 3, 5], vec![6], vec![7]];
    let config = config(Fleet::AtMost(3), 0);
    let (_, baseline) = run(&instance, &config, &previous, Publication::Off);
    let (_, sweep) = run(&instance, &config, &previous, Publication::Sweep);
    assert_eq!(baseline, [Cost::Integer(65), Cost::Integer(44)]);
    assert_eq!(
        sweep,
        [Cost::Integer(65), Cost::Integer(63), Cost::Integer(44)]
    );
}

#[test]
fn inter_checkpoints_offer_first_then_sixteenth_further_move_with_normalized_routes() {
    let mut demands = vec![1; 21];
    demands[0] = 0;
    let mut matrix = vec![vec![1; 21]; 21];
    for (node, row) in matrix.iter_mut().enumerate() {
        row[node] = 0;
    }
    let instance = Instance::from_matrix(20, demands, matrix, 20).unwrap();
    let previous: Vec<_> = (2..=21).map(|customer| vec![customer]).collect();
    let config = config(Fleet::AtMost(20), 0);
    let (_, baseline) = run(&instance, &config, &previous, Publication::Off);
    let (_, moves) = run(&instance, &config, &previous, Publication::Moves);
    assert_eq!(baseline, [40, 21].map(Cost::Integer));
    assert_eq!(moves, [40, 39, 23, 21].map(Cost::Integer));
}

#[test]
fn route_diagnostic_keeps_exact_fleet_and_all_policies_preserve_fixed_work() {
    let groups: Vec<_> = (0..9).flat_map(|group| [group; 4]).collect();
    let instance = clustered(&groups);
    let previous: Vec<_> = (0..9)
        .map(|group| {
            let first = 4 * group + 2;
            vec![first, first + 2, first + 1, first + 3]
        })
        .collect();
    let config = config(Fleet::Exactly(9), 16);
    let mut baseline_costs = Vec::new();
    let baseline = solve_dispatch(&instance, &config, Some(&previous), |incumbent| {
        check_snapshot(&instance, config.fleet, incumbent);
        baseline_costs.push(incumbent.cost);
    })
    .unwrap();

    for publication in [
        Publication::Off,
        Publication::Sweep,
        Publication::Moves,
        Publication::Routes,
    ] {
        let (result, costs) = run(&instance, &config, &previous, publication);
        if publication == Publication::Routes {
            let expected = [225, 217, 209, 207].map(Cost::Integer);
            assert_eq!(costs, expected);
        } else {
            assert_eq!(costs, baseline_costs);
        }
        let initial = baseline.best.as_ref().unwrap();
        let final_best = result.best.unwrap();
        assert_eq!(final_best.cost, initial.cost);
        assert_eq!(final_best.solution.routes, initial.solution.routes);
        assert_eq!(result.stats.iterations, baseline.stats.iterations);
        assert_eq!(result.stats.accepted_moves, baseline.stats.accepted_moves);
        assert_eq!(result.stats.repair_calls, baseline.stats.repair_calls);
        assert_eq!(result.stats.failed_repairs, baseline.stats.failed_repairs);
    }
}

#[test]
fn profiled_workers_keep_their_fixed_work_results_with_early_publication() {
    let instance = clustered(&[0, 0, 0, 0, 1, 1]);
    let previous = [vec![2, 4, 3, 5], vec![6], vec![7]];
    let config = config(Fleet::AtMost(3), 4);
    let options = ParallelOptions {
        profile: true,
        ..ParallelOptions::default()
    };
    let solve = |publication| {
        solve_dispatch_parallel_experimental(
            &instance,
            &config,
            Some(&previous),
            &options,
            DispatchExperiments {
                packing_fallback: false,
                publication,
            },
            |event| {
                check_snapshot(&instance, config.fleet, &event.incumbent);
                Ok(())
            },
        )
        .unwrap()
        .0
    };
    let baseline = solve(Publication::Off);
    let early = solve(Publication::Moves);
    for (actual, expected) in early.workers.iter().zip(baseline.workers.iter()) {
        assert_eq!(actual.best_cost, expected.best_cost);
        assert_eq!(actual.best_route_hash, expected.best_route_hash);
        assert_eq!(actual.initial_local_edges, expected.initial_local_edges);
        assert_eq!(actual.profile.completed_iterations, 4);
        assert_eq!(actual.stats.accepted_moves, expected.stats.accepted_moves);
        assert_eq!(actual.stats.repair_calls, expected.stats.repair_calls);
    }
}
