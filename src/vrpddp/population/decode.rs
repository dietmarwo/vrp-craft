use std::time::Instant;

use crate::vrpddp::{Instance, Route, Solution};

#[derive(Clone, Copy)]
struct Block {
    first: usize,
    last: usize,
    delivery: i64,
    pickup: i64,
    inside_cost: i64,
}

impl Block {
    fn new(inst: &Instance, first: usize, last: usize) -> Self {
        Self {
            first,
            last,
            delivery: if first <= inst.n() {
                inst.demand(first)
            } else {
                0
            },
            pickup: if last > inst.n() {
                inst.demand(last)
            } else {
                0
            },
            inside_cost: if first == last {
                0
            } else {
                inst.dist(first, last)
            },
        }
    }
}

pub(super) fn decode(
    inst: &Instance,
    source: &Solution,
    seed: u64,
    until: Instant,
) -> Option<Solution> {
    if Instant::now() >= until {
        return None;
    }

    let mut seed = seed;
    let mutation = sample(&mut seed, 4);
    let lock_rate = 1 + sample(&mut seed, 3);
    let mut route_order: Vec<_> = (0..source.routes.len()).collect();
    if mutation == 1 && route_order.len() > 1 {
        let from = sample(&mut seed, route_order.len());
        let to = sample_other(&mut seed, route_order.len(), from);
        relocate(&mut route_order, from, to);
    }

    let mut order = Vec::with_capacity(2 * inst.n());
    for index in route_order {
        let route = &source.routes[index];
        let mut services = route.iter().copied().peekable();
        while let Some(first) = services.next() {
            if order.len() % 64 == 0 && Instant::now() >= until {
                return None;
            }
            let last = if first <= inst.n()
                && services.peek() == Some(&(first + inst.n()))
                && sample(&mut seed, 4) < lock_rate
            {
                services.next().unwrap()
            } else {
                first
            };
            order.push(Block::new(inst, first, last));
        }
    }

    if mutation >= 2 && order.len() > 1 {
        let from = sample(&mut seed, order.len());
        if mutation == 2 {
            let low = from.saturating_sub(8);
            let high = (from + 8).min(order.len() - 1);
            let to = low + sample_other(&mut seed, high - low + 1, from - low);
            relocate(&mut order, from, to);
        } else {
            let to = sample_other(&mut seed, order.len(), from);
            order.swap(from, to);
        }
    }

    split(inst, &order, until)
}

/// Exact minimum-cost partition of a fixed sequence of indivisible blocks.
fn split(inst: &Instance, order: &[Block], until: Instant) -> Option<Solution> {
    let mut best = vec![None; order.len() + 1];
    let mut previous = vec![0; order.len() + 1];
    best[0] = Some(0i64);
    for start in 0..order.len() {
        if Instant::now() >= until {
            return None;
        }
        let Some(mut path_cost) = best[start] else {
            continue;
        };

        let mut peak = 0i64;
        let mut pickups = 0i64;
        let mut last = 0;
        for (offset, block) in order[start..].iter().enumerate() {
            if offset % 64 == 63 && Instant::now() >= until {
                return None;
            }
            if last > inst.n() && last - inst.n() == block.first {
                break;
            }

            // A newly appended delivery rides through the whole preceding
            // prefix. The pickup load at the new endpoint may set a new peak.
            if block.delivery > inst.capacity() - peak || block.pickup > inst.capacity() - pickups {
                break;
            }
            pickups += block.pickup;
            peak = (peak + block.delivery).max(pickups);

            let Some(next_cost) = path_cost
                .checked_add(inst.dist(last, block.first))
                .and_then(|cost| cost.checked_add(block.inside_cost))
            else {
                // All internal travel costs are nonnegative.
                break;
            };
            path_cost = next_cost;
            last = block.last;
            let Some(cost) = path_cost.checked_add(inst.dist(last, 0)) else {
                // A later endpoint can have a cheaper return to the depot.
                continue;
            };
            let end = start + offset + 1;
            if best[end].is_none_or(|incumbent| cost < incumbent) {
                best[end] = Some(cost);
                previous[end] = start;
            }
        }
    }

    let mut end = order.len();
    let cost = best[end]?;
    let mut routes = Vec::new();
    while end > 0 {
        if Instant::now() >= until {
            return None;
        }
        let start = previous[end];
        let mut route = Route::with_capacity(end - start);
        for block in &order[start..end] {
            route.push(block.first);
            if block.first != block.last {
                route.push(block.last);
            }
        }
        routes.push(route);
        end = start;
    }
    routes.reverse();
    (Instant::now() < until).then_some(Solution { routes, cost })
}

fn sample(seed: &mut u64, len: usize) -> usize {
    *seed = seed.wrapping_add(0x9e3779b97f4a7c15);
    let value = (*seed ^ (*seed >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((value ^ (value >> 31)) % len as u64) as usize
}

fn sample_other(seed: &mut u64, len: usize, excluded: usize) -> usize {
    let index = sample(seed, len - 1);
    index + usize::from(index >= excluded)
}

fn relocate<T>(items: &mut [T], from: usize, to: usize) {
    if from < to {
        items[from..=to].rotate_left(1);
    } else {
        items[to..=from].rotate_right(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    fn exhaustive(inst: &Instance, order: &[Block]) -> Option<i64> {
        if order.is_empty() {
            return Some(0);
        }
        let mut best = None;
        for cuts in 0..1 << (order.len() - 1) {
            let mut routes = Vec::new();
            let mut route = Vec::new();
            for (index, block) in order.iter().enumerate() {
                route.push(block.first);
                if block.first != block.last {
                    route.push(block.last);
                }
                if index == order.len() - 1 || cuts & (1 << index) != 0 {
                    routes.push(std::mem::take(&mut route));
                }
            }
            if let Ok(solution) = inst.evaluate(&routes) {
                best = Some(best.map_or(solution.cost, |cost: i64| cost.min(solution.cost)));
            }
        }
        best
    }

    fn check(inst: &Instance, order: &[Block]) {
        let solution = split(inst, order, deadline());
        assert_eq!(solution.as_ref().map(|s| s.cost), exhaustive(inst, order));
        if let Some(solution) = solution {
            assert_eq!(inst.evaluate(&solution.routes).unwrap(), solution);
        }
    }

    fn check_orders(inst: &Instance, services: &mut [usize], start: usize) {
        if start == services.len() {
            let mut order = Vec::new();
            let mut remaining = services.iter().copied().peekable();
            while let Some(first) = remaining.next() {
                let last = if first <= inst.n() && remaining.peek() == Some(&(first + inst.n())) {
                    remaining.next().unwrap()
                } else {
                    first
                };
                order.push(Block::new(inst, first, last));
            }
            check(inst, &order);

            let order: Vec<_> = services
                .iter()
                .map(|&id| Block::new(inst, id, id))
                .collect();
            check(inst, &order);
            return;
        }
        for index in start..services.len() {
            services.swap(start, index);
            check_orders(inst, services, start + 1);
            services.swap(start, index);
        }
    }

    #[test]
    fn bellman_matches_all_partitions_with_and_without_locked_pairs() {
        // The positive service diagonals and nonmetric arc costs are deliberate.
        let inst = Instance::new(
            9,
            vec![8, 3, 4],
            vec![6, 8, 0],
            vec![
                vec![9, 3, 3, 3],
                vec![3, 7, 10, 0],
                vec![3, 10, 1, 2],
                vec![3, 0, 2, 0],
            ],
        )
        .unwrap();
        check_orders(&inst, &mut [1, 2, 3, 4, 5, 6], 0);
    }

    #[test]
    fn bellman_uses_exact_load_and_ignores_unrepresentable_partitions() {
        let inst = Instance::new(
            i64::MAX,
            vec![i64::MAX, 0],
            vec![0, i64::MAX],
            vec![vec![0, 1, 1], vec![1, 0, i64::MAX], vec![1, i64::MAX, 0]],
        )
        .unwrap();
        for services in [[1, 3, 2, 4], [4, 1, 3, 2], [4, 3, 1, 2]] {
            let order: Vec<_> = services
                .into_iter()
                .map(|id| Block::new(&inst, id, id))
                .collect();
            check(&inst, &order);
        }

        let radial = i64::MAX / 5;
        let inst = Instance::new(
            1,
            vec![0, 0, 0],
            vec![0, 0, 0],
            vec![
                vec![0, radial, radial, 0],
                vec![radial, 0, i64::MAX, 0],
                vec![radial, i64::MAX, 0, 0],
                vec![0, 0, 0, 0],
            ],
        )
        .unwrap();
        // The return from service 4 would overflow the running objective.
        // Its route can extend via service 3 and eventually return for zero.
        let order: Vec<_> = [1, 2, 4, 3, 5, 6]
            .into_iter()
            .map(|id| Block::new(&inst, id, id))
            .collect();
        check(&inst, &order);
        assert_eq!(
            split(&inst, &order, deadline()).unwrap().routes,
            vec![vec![1], vec![2], vec![4, 3, 5, 6]]
        );
    }

    #[test]
    fn mutations_preserve_coverage_and_stop_at_the_deadline() {
        let inst = Instance::new(4, vec![2; 4], vec![1; 4], vec![vec![0; 5]; 5]).unwrap();
        let source = inst.fallback();
        let mut repartitioned = false;
        let mut separated = false;
        for seed in 0..64 {
            let candidate = decode(&inst, &source, seed, deadline()).unwrap();
            assert_eq!(inst.evaluate(&candidate.routes).unwrap(), candidate);
            assert_eq!(decode(&inst, &source, seed, deadline()).unwrap(), candidate);
            repartitioned |= candidate.routes.len() < source.routes.len();
            separated |= candidate.routes.iter().any(|route| {
                route
                    .iter()
                    .any(|&id| id <= inst.n() && !route.contains(&(id + inst.n())))
            });
        }
        assert!(repartitioned && separated);
        assert!(decode(&inst, &source, 0, Instant::now()).is_none());
        assert!(split(&inst, &[], Instant::now()).is_none());
    }
}
