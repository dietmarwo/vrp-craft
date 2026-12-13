use super::*;
use crate::{
    checker::{check_routes, Fleet},
    improvement::make_feasible_until,
    instance::Instance,
    moves::Move,
    repair_flags::set_mask,
    solution::Solution,
};

fn mask(experiments: &[u32]) -> u32 {
    experiments
        .iter()
        .fold(0, |mask, experiment| mask | 1 << (experiment - 1))
}

fn candidate(route_a: usize, route_b: usize, evaluation: f64, gain: i64) -> Candidate {
    Candidate {
        route_a,
        route_b,
        evaluation,
        gain,
        movement: Move::Shift {
            a: route_a + 1,
            b: route_b + 1,
        },
    }
}

fn offer(store: &mut Candidates, route_a: usize, route_b: usize, evaluation: f64, gain: i64) {
    store.record(
        candidate(route_a, route_b, evaluation, gain),
        Phase::Repair,
        0.01,
    );
}

fn order(store: &Candidates) -> Vec<((usize, usize), u64, i64)> {
    let signature = |candidate: Candidate| {
        (
            candidate.pair(),
            candidate.evaluation.to_bits(),
            candidate.gain,
        )
    };
    match &store.storage {
        Storage::Legacy(legacy) => legacy
            .order
            .iter()
            .map(|pair| signature(legacy.candidates[pair]))
            .collect(),
        Storage::Slots(slots) => slots
            .order
            .iter()
            .map(|&slot| signature(slots.candidates[slot].candidate))
            .collect(),
    }
}

const LAYOUTS: &[&[u32]] = &[
    &[],
    &[7],
    &[8],
    &[8, 9],
    &[8, 10],
    &[8, 11],
    &[12],
    &[7, 8, 9, 10, 11, 12],
];

fn ranking_sequence(experiments: &[u32]) -> Vec<Vec<((usize, usize), u64, i64)>> {
    set_mask(mask(experiments));
    let mut storage = Candidates::default();
    storage.configure(Options::repair());
    storage.ensure_routes(12);
    offer(&mut storage, 0, 1, 1.0, 3);
    offer(&mut storage, 2, 3, 3.0, 2);
    offer(&mut storage, 4, 5, 2.0, 2);
    offer(&mut storage, 6, 7, 2.0, 2);
    offer(&mut storage, 7, 6, 2.0, 9);
    offer(&mut storage, 10, 11, f64::from(i32::MAX), 1);
    let first = storage.rank_best(&mut || false).unwrap();
    assert_eq!(first.pair(), (0, 1));
    let first_order = order(&storage);

    assert!(storage.invalidate(0, 1, &mut || false));
    offer(&mut storage, 2, 3, 2.0, 2);
    offer(&mut storage, 8, 9, 2.0, 2);
    let winner = storage.rank_best(&mut || false).unwrap();
    assert_eq!(winner.pair(), (4, 5));
    let merged = order(&storage);
    assert_eq!(
        merged
            .iter()
            .map(|candidate| candidate.0)
            .collect::<Vec<_>>(),
        [(4, 5), (6, 7), (2, 3), (8, 9)]
    );

    offer(&mut storage, 0, 1, 2.0, 3);
    let winner = storage.rank_best(&mut || false).unwrap();
    assert_eq!(winner.pair(), (0, 1));
    let reinserted = order(&storage);
    assert_eq!(reinserted.len(), 5);
    vec![first_order, merged, reinserted]
}

#[test]
fn stable_replacements_and_reused_slots_match_all_layouts() {
    let baseline = ranking_sequence(&[]);
    for experiments in LAYOUTS {
        assert_eq!(
            ranking_sequence(experiments),
            baseline,
            "experiments {experiments:?}"
        );
    }
    set_mask(0);
}

#[test]
fn dense_growth_wraparound_and_large_fallback_preserve_valid_slots() {
    let mut dense = DenseIndex::default();
    assert!(dense.ensure_routes(3));
    dense.epoch = u32::MAX;
    dense.insert((0, 2), 17);
    assert!(dense.ensure_routes(40));
    assert_eq!(dense.get((0, 2)), Some(17));
    assert_eq!(dense.get((7, 15)), None);
    dense.clear();
    assert_eq!(dense.epoch, 1);
    assert_eq!(dense.get((0, 2)), None);
    let max_bytes = dense.entries.capacity() * mem::size_of::<DenseEntry>();
    assert!(max_bytes <= DENSE_INDEX_BYTES);
    assert!(!dense.ensure_routes(usize::MAX));
    assert!(!dense.ensure_routes(1_000));

    set_mask(mask(&[8, 9, 11]));
    let mut storage = Candidates::default();
    storage.configure(Options::repair());
    storage.ensure_routes(3);
    offer(&mut storage, 0, 2, 2.0, 1);
    storage.ensure_routes(1_000);
    let Storage::Slots(slots) = &storage.storage else {
        panic!("expected slots")
    };
    assert!(!slots.index.use_dense);
    assert_eq!(slots.find((0, 2), true), Some(0));
    offer(&mut storage, 0, 2, 1.0, 1);
    offer(&mut storage, 1, 999, 2.0, 1);
    storage.rank_best(&mut || false).unwrap();
    assert_eq!(order(&storage).len(), 2);
    assert!(storage.invalidate(999, 999, &mut || false));
    assert_eq!(order(&storage).len(), 1);
    set_mask(0);
}

#[test]
fn scratch_is_clean_between_nested_different_and_large_repairs() {
    for experiments in [&[7][..], &[7, 8, 9, 10, 11, 12]] {
        set_mask(mask(experiments));
        let mut outer = Candidates::default();
        outer.configure(Options::repair());
        outer.ensure_routes(100);
        offer(&mut outer, 40, 90, -1.0, 1);
        {
            let mut nested = Candidates::default();
            nested.configure(Options::repair());
            nested.ensure_routes(2);
            assert!(nested.is_empty());
            offer(&mut nested, 0, 1, -2.0, 1);
        }
        assert_eq!(outer.rank_best(&mut || false).unwrap().pair(), (40, 90));
        drop(outer);
        let mut reused = Candidates::default();
        reused.configure(Options::repair());
        reused.ensure_routes(2);
        assert!(reused.is_empty());
        offer(&mut reused, 0, 1, -2.0, 1);
        assert_eq!(reused.rank_best(&mut || false).unwrap().pair(), (0, 1));
    }

    for experiments in [&[7][..], &[7, 8]] {
        set_mask(mask(experiments));
        let mut one_off = Candidates::default();
        one_off.configure(Options::repair());
        one_off.ensure_routes(RETAIN_CANDIDATES + 2);
        for route in 1..=RETAIN_CANDIDATES + 1 {
            offer(&mut one_off, 0, route, 1.0, 1);
        }
        drop(one_off);
        SCRATCH.with_borrow(|scratch| {
            assert!(if experiments.contains(&8) {
                scratch.slots.is_none()
            } else {
                scratch.legacy.is_none()
            });
        });
    }
    set_mask(0);
}

fn repair_state(case: usize, rounded: bool) -> (Instance, Solution) {
    let dimension = 17;
    let demand: Vec<_> = std::iter::once(0)
        .chain((1..dimension).map(|node| ((node * 7 + case * 3) % 8) as i64))
        .collect();
    let coordinates = (0..dimension)
        .map(|node| {
            (
                ((node * 13 + case) % 11) as f64,
                ((node * 3 + case) % 7) as f64,
            )
        })
        .collect();
    let instance =
        Instance::from_euclidean(15, demand, coordinates, rounded, dimension - 1).unwrap();
    let route_count = if case % 3 == 0 { 4 } else { 5 };
    let mut routes = vec![vec![]; route_count];
    for node in 1..dimension {
        let route = if node <= 8 {
            0
        } else {
            (node * 13 + case) % route_count
        };
        routes[route].push(node);
    }
    for route in &mut routes {
        if case % 2 == 0 {
            route.reverse();
        }
    }
    let mut state = Solution::from_routes(dimension, routes, &instance);
    state.modified.fill(true);
    state.node_modified.fill(true);
    (instance, state)
}

fn assert_same_state(actual: &Solution, expected: &Solution, dimension: usize) {
    assert_eq!(actual.routes, expected.routes);
    assert_eq!(actual.f.to_bits(), expected.f.to_bits());
    assert_eq!(actual.modified, expected.modified);
    assert_eq!(actual.node_modified, expected.node_modified);
    for node in 1..dimension + actual.routes.len() {
        assert_eq!(actual.next(node), expected.next(node));
        assert_eq!(actual.prev(node), expected.prev(node));
        assert_eq!(actual.route_of(node), expected.route_of(node));
        assert_eq!(
            actual.accumulated_demand(node),
            expected.accumulated_demand(node)
        );
    }
    for route in 0..actual.routes.len() {
        assert_eq!(actual.load(route), expected.load(route));
        assert_eq!(
            actual.route_cost(route).to_bits(),
            expected.route_cost(route).to_bits()
        );
    }
}

#[test]
fn production_repair_matches_after_early_success_and_scan_interruption() {
    for case in 0..32 {
        let (instance, original) = repair_state(case, case % 2 == 0);
        let fleet = if case % 3 == 0 {
            Fleet::AtMost(6)
        } else {
            Fleet::Exactly(5)
        };
        let adjacency = 2 + case % 14;
        for stop_after in [Some(23), None] {
            let run = |experiments: &[u32]| {
                set_mask(mask(experiments));
                let mut state = original.clone();
                let mut polls = 0;
                let report =
                    make_feasible_until(&mut state, &instance, adjacency, fleet, 0.01, &mut || {
                        polls += 1;
                        stop_after.is_some_and(|limit| polls >= limit)
                    });
                if report.outcome == crate::improvement::RepairOutcome::Feasible {
                    check_routes(&instance, &state.routes, fleet, None).unwrap();
                }
                (state, report)
            };
            let (expected, expected_report) = run(&[]);
            for experiments in LAYOUTS {
                let (current, report) = run(experiments);
                assert_eq!(
                    report.outcome, expected_report.outcome,
                    "case {case} {experiments:?}"
                );
                assert_eq!(
                    report.moves, expected_report.moves,
                    "case {case} {experiments:?}"
                );
                assert_same_state(&current, &expected, instance.size());
            }
        }
    }
    set_mask(0);
}
