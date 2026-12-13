#![cfg(feature = "repair-profile")]

use ails_rust::{
    checker::Fleet,
    improvement::{make_feasible_until, RepairOutcome},
    instance::{CoordinateStorage, Instance},
    repair_flags::set_mask,
    repair_profile::{fingerprint, replay, validate_state, Capture, Site, Snapshot},
    solution::Solution,
};

struct Generator(u64);

impl Generator {
    fn draw(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut word = self.0;
        word = (word ^ (word >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        word = (word ^ (word >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((word ^ (word >> 31)) % bound as u64) as usize
    }
}

fn generate(seed: u64) -> (Instance, Capture) {
    let mut rng = Generator(0x1ad513e2fdf2430e ^ seed);
    let fleet_size = 2 + rng.draw(8);
    let customers = if seed % 127 == 0 {
        40 + rng.draw(12)
    } else {
        5 + rng.draw(16)
    };
    let limit = [0, 1, 3, 6, 10, 17][(seed / 7) as usize % 6];
    let capacity = 18 + rng.draw(19) as i64;
    let mut demands = vec![0];
    for node in 1..=customers {
        let demand = match seed % 9 {
            0 => (node % 4) as i64,
            1 if node % 3 == 0 => capacity,
            2 if node % 11 == 0 => capacity + 1,
            3 if node % 4 == 0 => 0,
            4 if node % 4 == 0 => capacity / 2 + 1,
            _ => rng.draw(13) as i64,
        };
        demands.push(demand);
    }
    let distinct_coords = if seed % 11 == 0 { 3 } else { 100 };
    let points: Vec<_> = (0..=customers)
        .map(|_| {
            (
                rng.draw(distinct_coords) as f64 / 7.0,
                rng.draw(distinct_coords) as f64 / 11.0,
            )
        })
        .collect();
    let instance = match seed % 4 {
        0 => Instance::from_euclidean(capacity, demands, points, true, limit).unwrap(),
        1 => Instance::from_euclidean(capacity, demands, points, false, limit).unwrap(),
        2 => {
            let mut matrix = vec![vec![0; customers + 1]; customers + 1];
            for left in 0..=customers {
                for right in 0..left {
                    let weight = rng.draw(50) as u64;
                    matrix[left][right] = weight;
                    matrix[right][left] = weight;
                }
            }
            Instance::from_matrix(capacity, demands, matrix, limit).unwrap()
        }
        _ => {
            use std::fmt::Write;
            let mut text = format!("NAME: generated\nTYPE: CVRP\nDIMENSION: {}\nCAPACITY: {capacity}\nEDGE_WEIGHT_TYPE: EUC_2D\nNODE_COORD_SECTION\n", customers + 1);
            for (node, (x, y)) in points.into_iter().enumerate() {
                writeln!(text, "{} {x} {y}", node + 1).unwrap();
            }
            text.push_str("DEMAND_SECTION\n");
            for (node, demand) in demands.into_iter().enumerate() {
                writeln!(text, "{} {demand}", node + 1).unwrap();
            }
            text.push_str("DEPOT_SECTION\n1\n-1\nEOF\n");
            Instance::parse_with_storage(&text, seed % 8 == 3, limit, CoordinateStorage::OnDemand)
                .unwrap()
        }
    };
    let route_count = 1 + rng.draw(fleet_size);
    let mut routes = vec![Vec::new(); route_count];
    for node in 1..=customers {
        let route = if seed % 9 == 0 {
            node % route_count
        } else {
            rng.draw(route_count)
        };
        routes[route].push(node);
    }
    for route in &mut routes {
        for last in (1..route.len()).rev() {
            route.swap(last, rng.draw(last + 1));
        }
    }
    let mut solution = Solution::from_routes(instance.size(), routes, &instance);
    let predecessor = solution.prev(1);
    // Exercise incremental floating point costs even before the repair boundary.
    solution.remove(1, &instance);
    solution.insert_after(1, predecessor, &instance);
    for modified in solution
        .modified
        .iter_mut()
        .chain(solution.node_modified.iter_mut())
    {
        *modified = seed % 5 == 0 || rng.draw(7) > 1;
    }
    let fleet = if seed / 4 % 2 == 0 {
        Fleet::AtMost(fleet_size)
    } else {
        Fleet::Exactly(fleet_size)
    };
    let state = Snapshot::from_solution(&solution, &instance);
    assert_eq!(
        fingerprint(&solution),
        fingerprint(&state.restore(&instance).unwrap())
    );
    let record = Capture {
        worker_id: 0,
        seed,
        site: Site::Cold(0),
        limit_adj: limit,
        fleet,
        epsilon: 1e-6,
        state,
        outcome: RepairOutcome::Interrupted,
        moves: 0,
        post: 0,
        trace: Vec::new(),
        stratum: 0,
        start_excess: 0,
    };
    (instance, record)
}

fn mask() -> u32 {
    std::env::var("REPAIR_TEST_MASK")
        .map_or(15, |value| value.parse().expect("decimal REPAIR_TEST_MASK"))
}

#[test]
fn generated_states_match_control_moves_and_post_state() {
    let compare_mask = mask();
    let mut feasible = 0;
    let mut stalled = 0;
    let mut moving = 0;
    for seed in 0..10_000 {
        let (instance, record) = generate(seed);
        set_mask(0);
        let (control, expected, expected_trace) = replay(&record, &instance)
            .unwrap_or_else(|error| panic!("control seed {seed}: {error}"));
        set_mask(compare_mask);
        let (candidate, actual, actual_trace) = replay(&record, &instance)
            .unwrap_or_else(|error| panic!("mask {compare_mask} seed {seed}: {error}"));
        assert_eq!(
            (candidate.outcome, candidate.moves),
            (control.outcome, control.moves),
            "mask {compare_mask} seed {seed}"
        );
        assert_eq!(
            actual_trace, expected_trace,
            "mask {compare_mask} seed {seed}"
        );
        assert_eq!(
            actual_trace.len() as u64,
            candidate.moves,
            "mask {compare_mask} seed {seed}"
        );
        assert_eq!(
            Snapshot::from_solution(&actual, &instance),
            Snapshot::from_solution(&expected, &instance),
            "mask {compare_mask} seed {seed}"
        );
        assert_eq!(
            fingerprint(&actual),
            fingerprint(&expected),
            "mask {compare_mask} seed {seed}"
        );
        match candidate.outcome {
            RepairOutcome::Feasible => feasible += 1,
            RepairOutcome::Stalled => stalled += 1,
            RepairOutcome::Interrupted => panic!("untimed replay interrupted on seed {seed}"),
        }
        moving += usize::from(candidate.moves > 0);
    }
    assert!(
        feasible > 1000 && stalled > 500 && moving > 1000,
        "insufficient repair coverage"
    );
}

#[test]
fn immediate_and_scan_cancellation_leave_a_consistent_state() {
    for mask in [0, mask()] {
        set_mask(mask);
        for seed in 31..90 {
            let (instance, record) = generate(seed);
            for stop_after in [1, 5, 20] {
                let mut state = record.state.restore(&instance).unwrap();
                let mut polls = 0;
                let report = make_feasible_until(
                    &mut state,
                    &instance,
                    record.limit_adj,
                    record.fleet,
                    record.epsilon,
                    &mut || {
                        polls += 1;
                        polls >= stop_after
                    },
                );
                if stop_after == 1 {
                    assert_eq!(
                        report.outcome,
                        RepairOutcome::Interrupted,
                        "mask {mask} seed {seed}"
                    );
                }
                validate_state(
                    &state,
                    &instance,
                    (report.outcome == RepairOutcome::Feasible).then_some(record.fleet),
                )
                .unwrap();
            }
        }
    }
}
