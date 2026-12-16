//! Build paired routes by optimally splitting improved customer tours.

use crate::vrpddp::{Instance, Solution};
use std::time::Instant;

pub(super) fn build(
    inst: &Instance,
    seed: u64,
    effort: usize,
    end: Option<Instant>,
) -> Option<Solution> {
    if expired(end) {
        return None;
    }
    if inst.n <= 1 {
        return Some(inst.fallback());
    }

    let closest = (1..=inst.n).min_by_key(|&node| inst.dist(0, node))?;
    let mut first = nearest_neighbor(inst, closest, end)?;
    let mut best = None;
    consider(inst, &first, &[0], end, &mut best);

    if effort > 0 {
        let farthest = (1..=inst.n).max_by_key(|&node| inst.dist(0, node))?;
        let offset = (seed ^ (seed >> 32)) as usize % inst.n;
        let mut starts = vec![closest];
        let limit = if effort == 1 { 3 } else { 7 }.min(inst.n);
        for node in std::iter::once(farthest)
            .chain((0..inst.n).map(|pos| 1 + (offset + pos * (inst.n / 5 + 1)) % inst.n))
            .chain(1..=inst.n)
        {
            if starts.len() == limit {
                break;
            }
            if !starts.contains(&node) {
                starts.push(node);
            }
        }

        let neighbors = nearest_edges(inst, end);
        let mut tours = Vec::with_capacity(limit);
        for (index, start) in starts.into_iter().enumerate() {
            if expired(end) {
                break;
            }
            let mut tour = if index == 0 {
                std::mem::take(&mut first)
            } else {
                let Some(tour) = nearest_neighbor(inst, start, end) else {
                    break;
                };
                tour
            };
            two_opt(inst, &neighbors, &mut tour, 12, end);
            let gap = depot_gaps(inst, &tour).min().map_or(0, |(_, gap)| gap);
            if gap == 0 {
                consider(inst, &tour, &[0], end, &mut best);
            } else {
                consider(inst, &tour, &[0, gap], end, &mut best);
            }
            tours.push(tour);
        }

        if effort > 1 {
            for (index, mut tour) in tours.into_iter().enumerate() {
                if expired(end) {
                    break;
                }
                two_opt(inst, &neighbors, &mut tour, 12, end);
                for _ in 0..3 {
                    if !relocate(inst, &neighbors, &mut tour, end) {
                        break;
                    }
                    two_opt(inst, &neighbors, &mut tour, 4, end);
                }

                let mut gaps: Vec<_> = depot_gaps(inst, &tour).collect();
                gaps.sort_unstable();
                let mut shifts = Vec::with_capacity(7);
                for shift in [0, (offset + index * inst.n / limit) % inst.n]
                    .into_iter()
                    .chain(gaps.into_iter().take(3).map(|(_, gap)| gap))
                    .chain([inst.n / 3, 2 * inst.n / 3])
                {
                    if !shifts.contains(&shift) {
                        shifts.push(shift);
                    }
                }
                consider(inst, &tour, &shifts, end, &mut best);
            }
        }
    }

    let best = best?;
    let checked = inst.evaluate(&best.routes).ok()?;
    debug_assert_eq!(checked.cost, best.cost);
    Some(checked)
}

#[inline]
fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|end| Instant::now() >= end)
}

fn nearest_neighbor(inst: &Instance, start: usize, end: Option<Instant>) -> Option<Vec<usize>> {
    let mut remaining: Vec<_> = (1..=inst.n).filter(|&node| node != start).collect();
    let mut tour = Vec::with_capacity(inst.n);
    let mut current = start;
    tour.push(current);
    while !remaining.is_empty() {
        if expired(end) {
            return None;
        }
        let (index, _) = remaining
            .iter()
            .enumerate()
            .min_by_key(|&(_, &node)| (inst.dist(current, node), node))?;
        current = remaining.swap_remove(index);
        tour.push(current);
    }
    Some(tour)
}

/// Extra travel incurred by opening a tour at each gap and adding depot legs.
fn depot_gaps<'a>(
    inst: &'a Instance,
    tour: &'a [usize],
) -> impl Iterator<Item = (i128, usize)> + 'a {
    tour.iter().enumerate().map(|(index, &to)| {
        let from = tour[(index + tour.len() - 1) % tour.len()];
        let delta =
            inst.dist(from, 0) as i128 + inst.dist(0, to) as i128 - inst.dist(from, to) as i128;
        (delta, index)
    })
}

fn consider(
    inst: &Instance,
    tour: &[usize],
    shifts: &[usize],
    end: Option<Instant>,
    best: &mut Option<Solution>,
) {
    let mut order = Vec::with_capacity(tour.len());
    for &shift in shifts {
        order.clear();
        order.extend_from_slice(&tour[shift..]);
        order.extend_from_slice(&tour[..shift]);
        for _ in 0..2 {
            let Some(candidate) = split(inst, &order, end) else {
                return;
            };
            if best.as_ref().is_none_or(|old| candidate.cost < old.cost) {
                *best = Some(candidate);
            }
            order.reverse();
        }
    }
}

fn nearest_edges(inst: &Instance, end: Option<Instant>) -> Vec<Vec<usize>> {
    const LIMIT: usize = 16;
    let mut neighbors = vec![Vec::new()];
    for from in 1..=inst.n {
        if expired(end) {
            break;
        }
        let mut row: Vec<_> = (1..=inst.n)
            .filter(|&to| to != from)
            .map(|to| (inst.dist(from, to), to))
            .collect();
        if row.len() > LIMIT {
            row.select_nth_unstable(LIMIT);
            row.truncate(LIMIT);
        }
        row.sort_unstable();
        neighbors.push(row.into_iter().map(|(_, node)| node).collect());
    }
    neighbors
}

fn positions(tour: &[usize]) -> Vec<usize> {
    let mut positions = vec![0; tour.len() + 1];
    for (index, &node) in tour.iter().enumerate() {
        positions[node] = index;
    }
    positions
}

fn two_opt(
    inst: &Instance,
    neighbors: &[Vec<usize>],
    tour: &mut [usize],
    rounds: usize,
    end: Option<Instant>,
) {
    let n = tour.len();
    if n < 4 {
        return;
    }
    let mut positions = positions(tour);
    for _ in 0..rounds {
        let mut best_gain = 0;
        let mut best = None;
        for left in 0..n - 2 {
            if left % 16 == 0 && expired(end) {
                return;
            }
            let a = tour[left];
            let b = tour[left + 1];
            let removed = inst.dist(a, b) as i128;
            let mut assess = |right: usize| {
                if right <= left + 1 || (left == 0 && right + 1 == n) {
                    return;
                }
                let c = tour[right];
                let d = tour[if right + 1 == n { 0 } else { right + 1 }];
                let gain = removed + inst.dist(c, d) as i128
                    - inst.dist(a, c) as i128
                    - inst.dist(b, d) as i128;
                if gain > best_gain {
                    best_gain = gain;
                    best = Some((left + 1, right));
                }
            };
            for &c in &neighbors[a] {
                assess(positions[c]);
            }
            for &d in &neighbors[b] {
                let index = positions[d];
                assess(if index == 0 { n - 1 } else { index - 1 });
            }
        }
        let Some((first, last)) = best else {
            break;
        };
        tour[first..=last].reverse();
        for index in first..=last {
            positions[tour[index]] = index;
        }
    }
}

/// Move the best consecutive block of one or two customers to a nearby edge.
fn relocate(
    inst: &Instance,
    neighbors: &[Vec<usize>],
    tour: &mut [usize],
    end: Option<Instant>,
) -> bool {
    let n = tour.len();
    let positions = positions(tour);
    let mut best_gain = 0;
    let mut best = None;
    for length in 1..=2 {
        for first in 1..=n - length {
            if first % 16 == 1 && expired(end) {
                return false;
            }
            let stop = first + length;
            let previous = tour[first - 1];
            let next = tour[if stop == n { 0 } else { stop }];
            let head = tour[first];
            let tail = tour[stop - 1];
            let gain = inst.dist(previous, head) as i128 + inst.dist(tail, next) as i128
                - inst.dist(previous, next) as i128;

            let mut assess = |after: usize| {
                if (first - 1..stop).contains(&after) {
                    return;
                }
                let from = tour[after];
                let to = tour[if after + 1 == n { 0 } else { after + 1 }];
                let gain = gain + inst.dist(from, to) as i128
                    - inst.dist(from, head) as i128
                    - inst.dist(tail, to) as i128;
                if gain > best_gain {
                    best_gain = gain;
                    best = Some((first, stop, after));
                }
            };
            for &from in &neighbors[head] {
                assess(positions[from]);
            }
            for &to in &neighbors[tail] {
                let index = positions[to];
                assess(if index == 0 { n - 1 } else { index - 1 });
            }
        }
    }
    let Some((first, stop, after)) = best else {
        return false;
    };
    if after < first {
        tour[after + 1..stop].rotate_right(stop - first);
    } else {
        tour[first..=after].rotate_left(stop - first);
    }
    true
}

/// Each DP edge adds one feasible route for a contiguous run of customers.
fn split(inst: &Instance, order: &[usize], end: Option<Instant>) -> Option<Solution> {
    let n = order.len();
    let mut best = vec![None; n + 1];
    let mut predecessor = vec![0; n + 1];
    best[0] = Some(0i64);
    for start in 0..n {
        if expired(end) {
            return None;
        }
        let Some(prefix_cost) = best[start] else {
            continue;
        };

        let mut delivery = 0;
        let mut pickup = 0;
        let mut peak = 0;
        let mut path_cost = 0i64;
        let mut previous = 0;
        for (offset, &node) in order[start..].iter().enumerate() {
            let d = inst.demand(node);
            let p = inst.demand(node + inst.n);
            if d > inst.capacity - delivery || p > inst.capacity - pickup {
                break;
            }
            delivery += d;
            pickup += p;
            // Load can peak at departure or immediately after a pickup.
            peak = peak.max(pickup - delivery);
            if peak > inst.capacity - delivery {
                break;
            }
            let Some(path) = path_cost
                .checked_add(inst.dist(previous, node))
                .and_then(|cost| cost.checked_add(inst.dist(node, node)))
            else {
                break;
            };
            path_cost = path;
            previous = node;
            let Some(cost) = path_cost
                .checked_add(inst.dist(node, 0))
                .and_then(|route_cost| prefix_cost.checked_add(route_cost))
            else {
                continue;
            };
            let stop = start + offset + 1;
            if best[stop].is_none_or(|old| cost < old) {
                best[stop] = Some(cost);
                predecessor[stop] = start;
            }
        }
    }

    let cost = best[n]?;
    let mut routes = Vec::new();
    let mut stop = n;
    while stop > 0 {
        let start = predecessor[stop];
        let mut route = Vec::with_capacity(2 * (stop - start));
        for &node in &order[start..stop] {
            route.extend([node, node + inst.n]);
        }
        routes.push(route);
        stop = start;
    }
    routes.reverse();
    Some(Solution { routes, cost })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance() -> Instance {
        Instance::new(
            7,
            vec![2, 4, 2, 3, 1],
            vec![5, 0, 2, 3, 3],
            (0..=5)
                .map(|from: usize| {
                    (0..=5)
                        .map(|to| ((from.abs_diff(to) + 1) * (from + to + 2) % 23) as i64)
                        .collect()
                })
                .collect(),
        )
        .unwrap()
    }

    fn check_partitions(inst: &Instance, order: &mut [usize], fixed: usize) {
        if fixed < order.len() {
            for next in fixed..order.len() {
                order.swap(fixed, next);
                check_partitions(inst, order, fixed + 1);
                order.swap(fixed, next);
            }
            return;
        }

        let mut optimum = i64::MAX;
        for cuts in 0..1 << (order.len() - 1) {
            let mut routes = vec![Vec::new()];
            for (index, &node) in order.iter().enumerate() {
                if index > 0 && cuts & (1 << (index - 1)) != 0 {
                    routes.push(Vec::new());
                }
                routes.last_mut().unwrap().extend([node, node + inst.n]);
            }
            if let Ok(candidate) = inst.evaluate(&routes) {
                optimum = optimum.min(candidate.cost);
            }
        }
        let candidate = split(inst, order, None).unwrap();
        assert_eq!(candidate.cost, optimum, "{order:?}");
        assert_eq!(inst.evaluate(&candidate.routes).unwrap(), candidate);
    }

    #[test]
    fn split_matches_all_tiny_partitions() {
        check_partitions(&instance(), &mut [1, 2, 3, 4, 5], 0);
    }

    #[test]
    fn effort_preserves_coverage_pairs_and_cost() {
        let inst = instance();
        assert_eq!(build(&inst, 0, 2, Some(Instant::now())), None);
        let mut upper = inst.fallback().cost;
        for effort in 0..=2 {
            let candidate = build(&inst, 42, effort, None).unwrap();
            assert_eq!(build(&inst, 42, effort, None), Some(candidate.clone()));
            assert_eq!(inst.evaluate(&candidate.routes).unwrap(), candidate);
            assert!(candidate.cost <= upper);
            upper = candidate.cost;
            for route in candidate.routes {
                for pair in route.chunks_exact(2) {
                    assert_eq!(pair[1], pair[0] + inst.n);
                }
            }
        }
    }

    #[test]
    fn split_skips_overflowing_arcs_and_loads() {
        let max = i64::MAX;
        let inst = Instance::new(
            max,
            vec![max, 1, 0],
            vec![2, max, 0],
            vec![
                vec![7, 1, 2, 1],
                vec![1, 5, 1, 0],
                vec![2, 1, 1, max],
                vec![1, 0, max, 2],
            ],
        )
        .unwrap();
        check_partitions(&inst, &mut [1, 2, 3], 0);
    }
}
