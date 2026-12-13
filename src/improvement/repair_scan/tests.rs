use super::{opposite_neighbor_mask, positive_gain, InterSearch, RepairScan};
use crate::{
    checker::Fleet,
    improvement::{make_feasible_until, Phase, RepairOutcome},
    instance::Instance,
    moves::Move,
    repair_flags::set_mask,
    solution::Solution,
};

const MASKED_NEIGHBORS: u32 = (1 << 19) | (1 << 4) | (1 << 1);

fn matrix(capacity: i64, demand: Vec<i64>) -> Instance {
    let n = demand.len();
    Instance::from_matrix(capacity, demand, vec![vec![0; n]; n], n - 1).unwrap()
}

#[test]
fn exact_gain_matches_reference_on_small_and_wide_loads() {
    let check = |load_a: i64, load_b: i64, capacity: i64, transfer: i64| {
        let excess = |load: i64| (load - capacity).max(0);
        let expected =
            excess(load_a) + excess(load_b) - excess(load_a - transfer) - excess(load_b + transfer);
        assert_eq!(
            positive_gain(load_a, load_b, capacity, transfer),
            expected.max(0)
        );
    };
    for capacity in 1..=8 {
        for load_a in 0..=12 {
            for load_b in 0..=12 {
                for transfer in -load_b..=load_a {
                    check(load_a, load_b, capacity, transfer);
                }
            }
        }
    }
    let mut rng = 54321_u64;
    let mut draw = || {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        (rng >> 2) as i64
    };
    for _ in 0..1000 {
        let (a, b, capacity) = (draw(), draw(), draw().max(1));
        let transfer = draw() % (a + b + 1) - b;
        check(a, b, capacity, transfer);
        check(b, a, capacity, -transfer);
    }
}

#[test]
fn ordered_depots_track_full_route_transitions_and_opening() {
    set_mask((1 << 1) | (1 << 3));
    let instance = matrix(5, vec![0, 4, 2, 5, 1, 1]);
    let mut solution = Solution::from_routes(
        instance.size(),
        vec![vec![1, 2], vec![3], vec![4], vec![5], vec![]],
        &instance,
    );
    let mut stop = || false;
    let mut search = InterSearch::new(&instance, 3, Phase::Repair, 0.01, &mut stop);
    search.repair_scan = RepairScan::new();
    assert!(search.initialize_repair_routes(&solution));
    assert_eq!(
        search.repair_scan.as_ref().unwrap().ordered_depots,
        [vec![2, 3, 4], vec![0]]
    );
    for (customer, source, destination, slack, overloaded) in [
        (5, 3, 1, vec![2, 3, 4], vec![0, 1]),
        (2, 0, 2, vec![0, 2, 3, 4], vec![1]),
        (5, 1, 3, vec![0, 2, 3, 4], vec![]),
        (3, 1, 4, vec![0, 1, 2, 3], vec![]),
    ] {
        Move::Shift {
            a: customer,
            b: solution.depot(destination),
        }
        .apply(&mut solution, &instance);
        search.track_repair_move(&solution, source, destination);
        let scan = search.repair_scan.as_ref().unwrap();
        assert_eq!(scan.overloads, overloaded.len());
        assert_eq!(scan.ordered_depots, [slack, overloaded]);
    }
    solution.add_route();
    search.track_added_repair_route();
    assert_eq!(
        search.repair_scan.as_ref().unwrap().ordered_depots,
        [vec![0, 1, 2, 3, 5], vec![]]
    );
    set_mask(0);
}

#[test]
fn insertion_cache_preserves_ties_and_invalidates_scan_mode() {
    set_mask(1 << 12);
    let mut instance = matrix(5, vec![0, 1, 1, 1, 1]);
    instance.knn[1] = vec![2, 3, 4, 0];
    let mut solution =
        Solution::from_routes(instance.size(), vec![vec![1], vec![2, 3, 4]], &instance);
    let mut stop = || false;
    let mut search = InterSearch::new(&instance, 3, Phase::Repair, 0.01, &mut stop);
    search.repair_scan = RepairScan::new();
    for (removed, expected) in [(2, 3), (3, 2), (4, 2)] {
        assert_eq!(search.best_insertion(&solution, 1, removed, 1), expected);
        assert_eq!(
            search.repair_best_insertion(&solution, 1, removed, 1),
            Some(expected)
        );
    }
    Move::Shift {
        a: 2,
        b: solution.depot(0),
    }
    .apply(&mut solution, &instance);
    search.track_repair_move(&solution, 1, 0);
    assert_eq!(
        search.repair_best_insertion(&solution, 1, 3, 1),
        Some(solution.depot(1))
    );
    set_mask(0);
}

#[test]
fn feasible_source_discovers_reverse_knn_shift() {
    let mut instance = matrix(4, vec![0, 1, 3, 2]);
    instance.knn[1] = vec![2];
    let mut initial = Solution::from_routes(instance.size(), vec![vec![1], vec![2, 3]], &instance);
    initial.modified = vec![true, false];
    initial.node_modified[1] = true;
    for mask in [0, 1, 2, 1 << 4, 0x303f, MASKED_NEIGHBORS] {
        set_mask(mask);
        let mut solution = initial.clone();
        let report = make_feasible_until(
            &mut solution,
            &instance,
            1,
            Fleet::Exactly(2),
            0.01,
            &mut || false,
        );
        assert_eq!(report.outcome, RepairOutcome::Feasible);
        assert_eq!(report.moves, 1);
        assert_eq!(solution.routes, [vec![1, 2], vec![3]]);
    }
    set_mask(0);
}

#[test]
fn neighbor_mask_uses_original_knn_positions_and_tracked_capacity() {
    use std::cmp::Ordering::{Equal, Greater, Less};

    let instance = matrix(5, vec![0, 4, 3, 5, 1, 1, 7]);
    let solution = Solution::from_routes(
        instance.size(),
        vec![vec![1, 2], vec![3], vec![4], vec![6]],
        &instance,
    );
    let states = [Greater, Equal, Less, Greater];
    let mut neighbors = [0; 64];
    neighbors[..6].copy_from_slice(&[0, 1, 3, 4, 5, 6]);
    neighbors[63] = 4;
    assert_eq!(
        opposite_neighbor_mask(&solution, &states, 0, Less, &neighbors),
        (1 << 3) | (1 << 63)
    );
    assert_eq!(
        opposite_neighbor_mask(&solution, &states, 2, Greater, &neighbors),
        (1 << 1) | (1 << 5)
    );
}

#[test]
fn masked_scan_preserves_ties_at_the_prefix_boundary_and_falls_back_above_it() {
    let mut demands = vec![0, 1, 3, 3];
    demands.resize(66, 0);
    demands.push(4);
    let mut instance = matrix(4, demands);
    let source = std::iter::once(1).chain(4..66).collect();
    let mut initial = Solution::from_routes(
        instance.size(),
        vec![source, vec![2, 3], vec![66]],
        &instance,
    );
    initial.modified = vec![true, false, false];
    initial.node_modified[1] = true;
    set_mask(MASKED_NEIGHBORS);

    for (penultimate, limit, expected) in [
        (3, 64, Some(3)),
        (3, 65, Some(3)),
        (66, 64, None),
        (66, 65, Some(2)),
    ] {
        instance.knn[1] = (4..66).chain([0, penultimate, 2]).collect();
        let mut solution = initial.clone();
        let report = make_feasible_until(
            &mut solution,
            &instance,
            limit,
            Fleet::Exactly(3),
            0.01,
            &mut || false,
        );
        if let Some(customer) = expected {
            assert_eq!(report.outcome, RepairOutcome::Feasible);
            assert_eq!(report.moves, 1);
            assert_eq!(solution.next(1), customer);
        } else {
            assert_eq!(report.outcome, RepairOutcome::Stalled);
            assert_eq!(report.moves, 0);
            assert_eq!(solution.routes, initial.routes);
        }
    }
    set_mask(0);
}
