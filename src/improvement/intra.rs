use crate::{instance::Instance, moves::Move, repair_flags, solution::Solution};

/// Best improvement in Java's depot-first, node, neighbor, move order.
pub fn intra_search(
    solution: &mut Solution,
    instance: &Instance,
    route: usize,
    limit_adj: usize,
) -> f64 {
    let previous_cost = solution.route_cost(route);
    intra_search_until(solution, instance, route, limit_adj, &mut || false, &mut 0);
    solution.route_cost(route) - previous_cost
}

pub(super) fn intra_search_until(
    solution: &mut Solution,
    instance: &Instance,
    route: usize,
    limit_adj: usize,
    stop: &mut dyn FnMut() -> bool,
    moves: &mut u64,
) -> bool {
    let depot = solution.depot(route);
    let filtered = repair_flags::enabled(18) && repair_flags::in_repair();
    let allow_shift = solution.routes[route].len() > 1;
    loop {
        let mut best = None;
        let mut best_cost = 0.0;
        let mut consider = |movement: Move| {
            crate::repair_count!(intra_move_calls[movement]);
            let cost = movement.cost(solution, instance);
            if cost < best_cost {
                best = Some(movement);
                best_cost = cost;
            }
        };

        let mut a = depot;
        loop {
            if stop() {
                return false;
            }
            if solution.node_modified[a] {
                if filtered {
                    let next_a = solution.next(a);
                    let eligible = instance.knn[solution.id(a)]
                        .iter()
                        .take(limit_adj)
                        .copied()
                        .map(|node| if node == 0 { depot } else { node })
                        .filter(|&b| a != b && solution.route_of(b) == route);
                    for b in eligible {
                        let forward = next_a != b;
                        if forward {
                            consider(Move::TwoOpt { a, b });
                        }
                        if allow_shift && solution.next(b) != a {
                            consider(Move::Shift { a, b });
                            if forward {
                                consider(Move::Shift { a: b, b: a });
                            }
                            consider(Move::Swap { a, b });
                        }
                    }
                } else {
                    for &neighbor in instance.knn[solution.id(a)].iter().take(limit_adj) {
                        let b = if neighbor == 0 { depot } else { neighbor };
                        if a == b || solution.route_of(b) != route {
                            continue;
                        }
                        if solution.next(a) != b {
                            consider(Move::TwoOpt { a, b });
                        }
                        if solution.routes[route].len() > 1 && solution.next(b) != a {
                            consider(Move::Shift { a, b });
                            if solution.next(a) != b {
                                consider(Move::Shift { a: b, b: a });
                            }
                            consider(Move::Swap { a, b });
                        }
                    }
                }
            }
            a = solution.next(a);
            if a == depot {
                break;
            }
        }

        let Some(movement) = best else {
            return true;
        };
        #[cfg(feature = "repair-profile")]
        crate::repair_profile::applied(
            movement,
            best_cost,
            0,
            crate::repair_profile::MovePhase::Intra,
        );
        movement.apply(solution, instance);
        *moves += 1;
    }
}

#[cfg(all(test, feature = "repair-experiments"))]
mod tests {
    use super::*;

    #[test]
    fn filtered_repair_intra_respects_dirty_nodes_and_knn_prefix_order() {
        let instance = Instance::from_euclidean(
            100,
            vec![0, 7, 7, 9, 0, 1, 9, 14],
            vec![
                (0., 0.),
                (5., 1.),
                (1., 4.),
                (5., 3.),
                (1., 1.),
                (5., 5.),
                (5., 5.),
                (8., 5.),
            ],
            false,
            8,
        )
        .unwrap();
        let _repair = repair_flags::Scope::enter();
        let mut changed = 0;
        for mask in [0b1, 0b111, 0b111111111] {
            for k in 0..=instance.size() {
                let mut baseline = Solution::from_routes(
                    instance.size(),
                    vec![vec![1, 5, 2, 6, 3, 4], vec![7]],
                    &instance,
                );
                for (node, flag) in baseline.node_modified.iter_mut().enumerate() {
                    *flag = mask & (1 << (node % 9)) != 0;
                }
                let mut candidate = baseline.clone();
                let mut baseline_moves = 0;
                let mut candidate_moves = 0;
                repair_flags::set_mask(0);
                assert!(intra_search_until(
                    &mut baseline,
                    &instance,
                    0,
                    k,
                    &mut || false,
                    &mut baseline_moves
                ));
                repair_flags::set_mask(1 << 17);
                assert!(intra_search_until(
                    &mut candidate,
                    &instance,
                    0,
                    k,
                    &mut || false,
                    &mut candidate_moves
                ));
                assert_eq!(baseline_moves, candidate_moves);
                assert_eq!(baseline.routes, candidate.routes);
                assert_eq!(baseline.modified, candidate.modified);
                assert_eq!(baseline.node_modified, candidate.node_modified);
                assert_eq!(baseline.f.to_bits(), candidate.f.to_bits());
                changed += baseline_moves;
            }
        }
        repair_flags::set_mask(0);
        assert!(changed > 0);
    }
}
