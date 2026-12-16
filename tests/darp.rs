use std::time::Duration;

use ails_rust::darp::{evaluate, solve, solve_with_fragments, DarpOptions, DarpProblem};

fn problem(requests: usize, vehicles: usize) -> DarpProblem {
    let size = 2 * requests + 2;
    let mut travel = vec![vec![1.0; size]; size];
    for (node, row) in travel.iter_mut().enumerate() {
        row[node] = 0.0;
    }
    DarpProblem {
        requests,
        vehicles,
        capacity: 2,
        travel,
        windows: vec![(0.0, 100.0); size],
        service: vec![0.0; size],
        demands: vec![1; requests],
        max_ride: vec![100.0; requests],
        max_duration: 100.0,
    }
}

#[test]
fn schedule_moves_pickup_and_depot_to_meet_ride_and_duration() {
    let mut data = problem(1, 1);
    data.windows[2].0 = 10.25;
    data.travel[0][1] = 1.25;
    data.travel[1][2] = 2.0;
    data.travel[2][3] = 1.25;
    data.service[1] = 0.5;
    data.max_ride[0] = 2.0;
    data.max_duration = 5.0;
    let solution = evaluate(&data, &[vec![1, 2]]).unwrap();
    assert_eq!(solution.routes[0].starts, [6.5, 7.75, 10.25, 11.5]);
    assert_eq!(solution.cost, 4.5);

    data.windows[0].1 = 6.0;
    assert!(evaluate(&data, &[vec![1, 2]]).is_err());

    data.windows[0].1 = 100.0;
    data.max_duration = 4.75;
    assert!(evaluate(&data, &[vec![1, 2]]).is_err());
}

#[test]
fn direct_travel_bounds_ride_even_on_a_nonmetric_matrix() {
    let mut data = problem(2, 1);
    data.travel[1][3] = 8.0;
    data.max_ride[0] = 8.0;
    let nodes = vec![1, 2, 3, 4];
    let solution = evaluate(&data, std::slice::from_ref(&nodes)).unwrap();
    assert_eq!(solution.routes[0].starts, [0.0, 1.0, 2.0, 9.0, 10.0, 11.0]);
    data.max_ride[0] = 7.0;
    assert!(evaluate(&data, &[nodes]).is_err());
    assert!(solve(&data, &DarpOptions::default())
        .unwrap()
        .best
        .is_none());
}

#[test]
fn rejects_invalid_pairing_capacity_and_vehicle_count() {
    let mut data = problem(2, 2);
    data.capacity = 1;
    let options = [vec![1, 2, 3, 4]];
    assert!(evaluate(&data, &options).is_err());
    assert!(evaluate(&data, &[vec![3, 1, 2, 4]]).is_err());
    assert!(evaluate(&data, &[vec![1, 4], vec![2, 3]]).is_err());
    assert!(evaluate(&data, &[vec![1, 3], vec![2]]).is_err());
    assert!(evaluate(&data, &[vec![1, 3], vec![1, 3]]).is_err());
    assert!(evaluate(&data, &[vec![0, 1, 3], vec![2, 4]]).is_err());
    assert!(evaluate(&data, &[vec![1, 3], vec![2, 5]]).is_err());
    assert!(evaluate(&data, &[vec![1, 3], vec![2, 4], vec![]]).is_ok());

    data.vehicles = 1;
    assert!(evaluate(&data, &[vec![1, 3], vec![2, 4]]).is_err());
    assert!(evaluate(&data, &[vec![1, 3, 2, 4]]).is_ok());
}

#[test]
fn validates_dimensions_and_input_values_for_both_entry_points() {
    let mut data = problem(1, 1);
    data.travel[0].pop();
    assert!(evaluate(&data, &[vec![1, 2]]).is_err());
    assert!(solve(&data, &DarpOptions::default()).is_err());

    data = problem(1, 1);
    data.windows[0] = (0.0, f64::INFINITY);
    data.max_ride[0] = f64::INFINITY;
    data.max_duration = f64::INFINITY;
    assert!(evaluate(&data, &[vec![1, 2]]).is_ok());
    data.service[1] = f64::NAN;
    assert!(evaluate(&data, &[vec![1, 2]]).is_err());
    assert!(solve(&data, &DarpOptions::default()).is_err());
}

#[test]
fn exact_search_finds_a_route_when_neither_singleton_route_is_feasible() {
    let mut data = problem(2, 1);
    for row in &mut data.travel {
        row.fill(1000.0);
    }
    for from in 0..5 {
        data.travel[from][from + 1] = 1.0;
    }
    data.travel[1][3] = 1.0;
    data.travel[2][4] = 1.0;
    let options = DarpOptions {
        iterations: 0,
        ..DarpOptions::default()
    };
    let result = solve(&data, &options).unwrap();
    let best = result.best.unwrap();
    assert_eq!(best.routes[0].nodes, [1, 2, 3, 4]);
    assert_eq!(best.cost, 5.0);
    assert!(result.stats.exact_nodes > 0);
}

#[test]
fn deadline_preserves_a_checked_warm_start_and_limits_search() {
    let data = problem(2, 2);
    let routes = vec![vec![1, 3], vec![2, 4]];
    let warm = evaluate(&data, &routes).unwrap();
    let options = DarpOptions {
        warm_start: Some(routes),
        time_limit: Some(Duration::ZERO),
        pool_size: 0,
        ..DarpOptions::default()
    };
    let result = solve(&data, &options).unwrap();
    assert_eq!(result.best.as_ref(), Some(&warm));
    assert!(result.pool.is_empty());
    assert_eq!(result.stats.iterations, 0);
    assert_eq!(result.stats.insertion_trials, 0);

    let options = DarpOptions {
        warm_start: Some(vec![vec![1, 4]]),
        ..options
    };
    assert!(solve(&data, &options)
        .unwrap_err()
        .starts_with("invalid warm start"));
}

#[test]
fn seeded_search_returns_a_repeatable_feasible_deduplicated_pool() {
    let data = problem(8, 3);
    let options = DarpOptions {
        seed: 1234,
        iterations: 40,
        pool_size: 6,
        dual_prices: Some(vec![0.5, 2.0, 0.0, -1.0, 2.5, -0.1, 1.0, 0.3]),
        ..DarpOptions::default()
    };
    let first = solve(&data, &options).unwrap();
    let second = solve(&data, &options).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.best.as_ref(), first.pool.first());
    assert_eq!(first.stats.iterations, 40);
    assert!(first.stats.relocations > 0);
    assert!(first.stats.swaps > 0);
    assert!(first.stats.chains > 0);
    assert!(first.stats.destroy_repairs > 0);
    assert!(first.stats.insertion_trials > 0);
    assert!(first.pool.len() > 1);
    let mut members = Vec::new();
    for solution in first.pool {
        let routes: Vec<_> = solution
            .routes
            .iter()
            .map(|route| route.nodes.clone())
            .collect();
        assert_eq!(evaluate(&data, &routes).unwrap(), solution);
        let mut canonical = routes;
        canonical.sort();
        assert!(!members.contains(&canonical));
        members.push(canonical);
    }
}

#[test]
fn feasible_empty_problem_uses_no_vehicle_or_depot_travel() {
    let data = problem(0, 0);
    let result = solve(&data, &DarpOptions::default()).unwrap();
    let solution = result.best.unwrap();
    assert_eq!(solution.cost, 0.0);
    assert!(solution.routes.is_empty());
    assert_eq!(evaluate(&data, &[]).unwrap(), solution);
}

fn overlapping_problem() -> (DarpProblem, Vec<Vec<usize>>) {
    let count = 12;
    let mut data = problem(count, 2);
    let mut routes = vec![Vec::new(), Vec::new()];
    for wave in 0..3 {
        for (lane, route) in routes.iter_mut().enumerate() {
            // Pair IDs are interleaved across the two routes.
            let pickup = 4 * wave + lane + 1;
            let delivery = pickup + count;
            let stops = [pickup, pickup + 2, delivery, delivery + 2];
            let time = (wave * 10) as f64;
            for (node, start) in stops.into_iter().zip([2.0, 3.0, 5.0, 6.0]) {
                data.windows[node] = (time + start, time + start);
                data.max_ride[(node - 1) % count] = 3.0;
            }
            data.travel[pickup][delivery] = 2.0;
            data.travel[pickup + 2][delivery + 2] = 2.0;
            route.extend_from_slice(&stops);
        }
    }
    for &a in &routes[0] {
        for &b in &routes[1] {
            data.travel[a][b] = 100.0;
            data.travel[b][a] = 100.0;
        }
    }
    data.max_duration = 26.0;
    (data, routes)
}

#[test]
fn fragment_construction_links_overlapping_groups_and_checks_the_complete_schedule() {
    let (mut data, routes) = overlapping_problem();
    let expected = evaluate(&data, &routes).unwrap();
    let options = DarpOptions {
        iterations: 0,
        ..DarpOptions::default()
    };
    let result = solve_with_fragments(&data, &options).unwrap();
    assert_eq!(result, solve_with_fragments(&data, &options).unwrap());
    assert_eq!(result.best, Some(expected));
    assert_eq!(result.stats.fragment_attempts, 1);
    assert_eq!(result.stats.fragment_merges, 6);
    assert_eq!(result.stats.fragment_links, 4);
    assert_eq!(result.stats.insertion_trials, 0);

    // Each adjacent fragment pair fits the duration limit, but a complete
    // two-vehicle cover cannot meet the new limit.
    data.max_duration = 20.0;
    let result = solve_with_fragments(&data, &options).unwrap();
    assert!(result.best.is_none());
    assert!(result.pool.is_empty());
    assert!(result.stats.fragment_links >= 4);
    assert!(result.stats.insertion_trials > 0);
}

#[test]
fn fragment_option_preserves_the_warm_search_and_observes_zero_time() {
    let (data, warm) = overlapping_problem();
    let options = DarpOptions {
        iterations: 8,
        warm_start: Some(warm),
        ..DarpOptions::default()
    };
    let result = solve_with_fragments(&data, &options).unwrap();
    assert_eq!(result, solve(&data, &options).unwrap());
    assert_eq!(result.stats.fragment_attempts, 0);

    let options = DarpOptions {
        time_limit: Some(Duration::ZERO),
        warm_start: None,
        ..options
    };
    let result = solve_with_fragments(&data, &options).unwrap();
    assert!(result.best.is_none());
    assert_eq!(result.stats.fragment_attempts, 0);
    assert_eq!(result.stats.insertion_trials, 0);
}
