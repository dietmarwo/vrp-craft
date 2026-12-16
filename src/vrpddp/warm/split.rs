use std::cmp::Reverse;
use std::time::Instant;

use crate::vrpddp::{Instance, Solution};

struct RouteProfile {
    delivery_room: Vec<i64>,
    pickup_room: Vec<i64>,
}

impl RouteProfile {
    fn new(inst: &Instance, nodes: &[usize]) -> Self {
        let mut load = nodes
            .iter()
            .filter(|&&node| node <= inst.n())
            .map(|&node| inst.demand(node))
            .sum::<i64>();
        let mut room = Vec::with_capacity(nodes.len() + 1);
        room.push(inst.capacity() - load);
        for &node in nodes {
            let demand = inst.demand(node);
            if node <= inst.n() {
                load -= demand;
            } else {
                load += demand;
            }
            room.push(inst.capacity() - load);
        }

        // A new delivery consumes room through its visit. A new pickup
        // consumes room from its visit to the end.
        let mut delivery_room = room.clone();
        for cut in 1..room.len() {
            delivery_room[cut] = delivery_room[cut].min(delivery_room[cut - 1]);
        }
        let mut pickup_room = room;
        for cut in (0..nodes.len()).rev() {
            pickup_room[cut] = pickup_room[cut].min(pickup_room[cut + 1]);
        }
        Self {
            delivery_room,
            pickup_room,
        }
    }
}

#[derive(Clone, Copy)]
struct Removal {
    node: usize,
    route: usize,
    position: usize,
    savings: i128,
}

struct Relocation {
    removal: Removal,
    target: usize,
    cut: usize,
    key: (i64, bool, u64),
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

fn mixed(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

fn forbidden(n: usize, from: usize, to: usize) -> bool {
    from > n && from - n == to
}

fn candidate_removals(
    inst: &Instance,
    solution: &Solution,
    profiles: &[RouteProfile],
    seed: u64,
    limit: usize,
) -> Vec<Removal> {
    let n = inst.n();
    let mut routes = vec![0; 2 * n + 1];
    for (route, nodes) in solution.routes.iter().enumerate() {
        for &node in nodes {
            routes[node] = route;
        }
    }

    let mut candidates = Vec::with_capacity(2 * n);
    for (route, nodes) in solution.routes.iter().enumerate() {
        let profile = &profiles[route];
        for (position, &node) in nodes.iter().enumerate() {
            let (counterpart, room) = if node <= n {
                (node + n, profile.delivery_room[position])
            } else {
                (node - n, profile.pickup_room[position + 1])
            };
            if route != routes[counterpart] {
                continue;
            }
            let previous = position.checked_sub(1).map_or(0, |index| nodes[index]);
            let next = nodes.get(position + 1).copied().unwrap_or(0);
            if forbidden(n, previous, next) {
                continue;
            }
            let savings = i128::from(inst.dist(previous, node)) + i128::from(inst.dist(node, next))
                - i128::from(inst.dist(previous, next));
            let slack = i128::from(room) * 6 / i128::from(inst.capacity());
            let edge = position.min(nodes.len() - 1 - position);
            let priority = (
                slack,
                edge.min(3),
                Reverse(savings),
                mixed(seed ^ node as u64),
            );
            candidates.push((
                priority,
                Removal {
                    node,
                    route,
                    position,
                    savings,
                },
            ));
        }
    }
    candidates.sort_unstable_by_key(|&(priority, _)| priority);
    candidates
        .into_iter()
        .take(limit)
        .map(|(_, removal)| removal)
        .collect()
}

fn best_relocation(
    inst: &Instance,
    solution: &Solution,
    seed: u64,
    limit: usize,
    end: Option<Instant>,
) -> Option<Relocation> {
    let profiles: Vec<_> = solution
        .routes
        .iter()
        .map(|nodes| RouteProfile::new(inst, nodes))
        .collect();
    let removals = candidate_removals(inst, solution, &profiles, seed, limit);
    let mut best: Option<Relocation> = None;
    for removal in removals {
        if expired(end) {
            break;
        }
        let remaining_cost = i128::from(solution.cost) - removal.savings;
        let node = removal.node;
        let demand = inst.demand(node);
        let mut consider = |target, cut, new_route, cost| {
            if cost > i128::from(solution.cost) {
                return;
            }
            let Ok(cost) = i64::try_from(cost) else {
                return;
            };
            let tie = mixed(seed ^ mixed(node as u64) ^ mixed(target as u64) ^ cut as u64);
            let key = (cost, new_route, tie);
            if best.as_ref().is_none_or(|selected| key < selected.key) {
                best = Some(Relocation {
                    removal,
                    target,
                    cut,
                    key,
                });
            }
        };
        for (target, nodes) in solution.routes.iter().enumerate() {
            if target == removal.route {
                continue;
            }
            let profile = &profiles[target];
            let rooms = if node <= inst.n() {
                &profile.delivery_room
            } else {
                &profile.pickup_room
            };
            for (cut, &room) in rooms.iter().enumerate() {
                if room < demand {
                    continue;
                }
                let previous = cut.checked_sub(1).map_or(0, |index| nodes[index]);
                let next = nodes.get(cut).copied().unwrap_or(0);
                let extra = i128::from(inst.dist(previous, node))
                    + i128::from(inst.dist(node, next))
                    - i128::from(inst.dist(previous, next));
                consider(target, cut, false, remaining_cost + extra);
            }
        }
        let num_routes = solution.routes.len();
        if num_routes < inst.n() {
            let singleton = i128::from(inst.dist(0, node)) + i128::from(inst.dist(node, 0));
            consider(num_routes, 0, true, remaining_cost + singleton);
        }
    }
    best
}

pub(super) fn improve(
    inst: &Instance,
    base: &Solution,
    seed: u64,
    effort: usize,
    end: Option<Instant>,
) -> Option<Solution> {
    if effort == 0 || expired(end) || base.routes.len() > inst.n() {
        return None;
    }
    let mut current = inst.evaluate(&base.routes).ok()?;
    if current.cost != base.cost {
        return None;
    }
    let (attempts, limit) = if effort == 1 { (1, 20) } else { (3, 64) };
    for attempt in 0..attempts {
        if expired(end) {
            break;
        }
        let Some(edit) = best_relocation(inst, &current, seed.wrapping_add(attempt), limit, end)
        else {
            break;
        };
        let Removal {
            node,
            route,
            position,
            ..
        } = edit.removal;
        current.routes[route].remove(position);
        if edit.target == current.routes.len() {
            current.routes.push(vec![node]);
        } else {
            current.routes[edit.target].insert(edit.cut, node);
        }
        current.cost = edit.key.0;
    }
    if current.routes == base.routes {
        return None;
    }
    inst.evaluate(&current.routes)
        .ok()
        .filter(|checked| checked.cost == current.cost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_pickup_off_a_capacity_critical_route() {
        let inst = Instance::new(
            3,
            vec![3, 1],
            vec![1, 2],
            vec![vec![17, 8, 8], vec![8, 9, 1], vec![8, 1, 0]],
        )
        .unwrap();
        let base = inst.fallback();
        let result = improve(&inst, &base, 7, 1, None).unwrap();
        assert_eq!(base.cost, 41);
        assert_eq!(result.cost, 33);
        assert_eq!(result.routes[0], vec![1]);
        assert_eq!(inst.evaluate(&result.routes), Ok(result));
    }

    #[test]
    fn keeps_equal_cost_splits_and_honors_expiration() {
        let inst = Instance::new(
            2,
            vec![1, 1],
            vec![1, 1],
            vec![vec![8, 1, 1], vec![1, 0, 0], vec![1, 0, 0]],
        )
        .unwrap();
        let base = inst.fallback();
        let result = improve(&inst, &base, 7, 2, None).unwrap();
        assert_eq!(base.cost, result.cost);
        assert_eq!(improve(&inst, &base, 7, 2, None), Some(result));
        assert!(improve(&inst, &base, 7, 2, Some(Instant::now())).is_none());
    }

    #[test]
    fn skips_overflowing_arcs() {
        let inst = Instance::new(
            2,
            vec![1, 1],
            vec![1, 1],
            vec![vec![0, 1, 1], vec![1, 0, i64::MAX], vec![1, i64::MAX, 0]],
        )
        .unwrap();
        assert!(improve(&inst, &inst.fallback(), 7, 2, None).is_none());
    }
}
