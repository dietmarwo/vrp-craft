use crate::vrpddp::{Instance, Route};
use std::collections::{BTreeSet, HashSet};
use std::time::Instant;

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(super) struct Start {
    pub window: Vec<usize>,
    pub from: usize,
    pub to: usize,
    pub block: Route,
    pub displaced: Route,
    pub donor: Route,
    pub receiver: Route,
}

fn insertion_delta(inst: &Instance, left: usize, service: usize, right: usize) -> i128 {
    i128::from(inst.dist(left, service)) + i128::from(inst.dist(service, right))
        - i128::from(inst.dist(left, right))
}

fn gaps(route: &[usize]) -> impl Iterator<Item = (usize, usize)> + '_ {
    std::iter::once(0)
        .chain(route.iter().copied())
        .zip(route.iter().copied().chain(std::iter::once(0)))
}

fn cross_score(
    inst: &Instance,
    left: &[usize],
    right: &[usize],
    stop: &mut impl FnMut() -> bool,
) -> Option<i128> {
    let mut best = i128::MAX;
    for (source, target) in [(left, right), (right, left)] {
        for &service in source {
            if stop() {
                return None;
            }
            for (a, b) in gaps(target) {
                best = best.min(insertion_delta(inst, a, service, b));
            }
        }
    }
    Some(best)
}

fn select_windows(
    inst: &Instance,
    routes: &[Route],
    stop: &mut impl FnMut() -> bool,
) -> Option<Vec<Vec<usize>>> {
    if routes.len() < 2 {
        return Some(Vec::new());
    }
    if routes.len() <= 4 {
        return Some(vec![(0..routes.len()).collect()]);
    }
    let mut neighbors = vec![Vec::new(); routes.len()];
    for (left, route) in routes.iter().enumerate() {
        for right in left + 1..routes.len() {
            let score = cross_score(inst, route, &routes[right], stop)?;
            for (owner, other) in [(left, right), (right, left)] {
                neighbors[owner].push((score, &routes[other], other));
                neighbors[owner].sort_unstable();
                neighbors[owner].truncate(3);
            }
        }
    }
    let mut ranked = Vec::new();
    for (owner, nearby) in neighbors.into_iter().enumerate() {
        let score = nearby[0].0;
        let mut window = vec![owner];
        window.extend(nearby.into_iter().map(|(_, _, slot)| slot));
        window.sort_unstable();
        let mut signature: Vec<_> = window.iter().map(|&slot| &routes[slot]).collect();
        signature.sort_unstable();
        ranked.push((score, signature, window));
    }
    ranked.sort_unstable();
    let mut seen = HashSet::new();
    ranked.retain(|(_, _, window)| seen.insert(window.clone()));
    assert_eq!(
        ranked.len(),
        ranked
            .iter()
            .map(|(_, _, window)| window)
            .collect::<BTreeSet<_>>()
            .len()
    );
    Some(
        ranked
            .into_iter()
            .take(16)
            .map(|(_, _, window)| window)
            .collect(),
    )
}

fn distance(inst: &Instance, route: &[usize]) -> i128 {
    if route.is_empty() {
        return 0;
    }
    gaps(route).map(|(a, b)| i128::from(inst.dist(a, b))).sum()
}

fn excess(inst: &Instance, route: &[usize]) -> i128 {
    let mut totals = [0_i128; 2];
    for &service in route {
        totals[usize::from(service > inst.n())] += i128::from(inst.demand(service));
    }
    totals
        .into_iter()
        .map(|total| (total - i128::from(inst.capacity())).max(0))
        .sum()
}

fn pending_cost(
    inst: &Instance,
    route: &[usize],
    service: usize,
    protected_gap: Option<usize>,
) -> i128 {
    gaps(route)
        .enumerate()
        .filter(|&(gap, _)| Some(gap) != protected_gap)
        .map(|(_, (a, b))| {
            if route.is_empty() {
                i128::from(inst.dist(0, service)) + i128::from(inst.dist(service, 0))
            } else {
                insertion_delta(inst, a, service, b)
            }
        })
        .min()
        .unwrap()
}

fn rank_pair(
    inst: &Instance,
    routes: &[Route],
    window: &[usize],
    (from, to): (usize, usize),
    stop: &mut impl FnMut() -> bool,
) -> Option<Vec<Start>> {
    let left = &routes[from];
    let right = &routes[to];
    let before = distance(inst, left) + distance(inst, right);
    let mut ranked = [BTreeSet::new(), BTreeSet::new()];
    // Rank pending services independently, allowing placement into any window route.
    let unchanged_cost: Vec<_> = right
        .iter()
        .map(|&service| {
            window
                .iter()
                .copied()
                .filter(|&slot| slot != from && slot != to)
                .map(|slot| pending_cost(inst, &routes[slot], service, None))
                .min()
                .unwrap_or(i128::MAX)
        })
        .collect();
    for (size, kept) in (1..=2).zip(&mut ranked) {
        for (offset, block) in left.windows(size).enumerate() {
            let donor: Route = left[..offset]
                .iter()
                .chain(&left[offset + size..])
                .copied()
                .collect();
            let donor_delta = distance(inst, &donor) - before;
            let pressure = excess(inst, &donor);
            let donor_pending: Vec<_> = right
                .iter()
                .enumerate()
                .map(|(index, &service)| {
                    unchanged_cost[index].min(pending_cost(inst, &donor, service, None))
                })
                .collect();
            let mut receiver = Vec::with_capacity(right.len() + size);
            for gap in 0..=right.len() {
                if stop() {
                    return None;
                }
                for displaced_len in 0..=2.min(right.len() - gap) {
                    let after = gap + displaced_len;
                    receiver.clear();
                    receiver.extend_from_slice(&right[..gap]);
                    receiver.extend_from_slice(block);
                    receiver.extend_from_slice(&right[after..]);
                    let Some(cost) = inst.route_cost(&receiver) else {
                        continue;
                    };
                    let protected_gap = (size == 2).then_some(gap + 1);
                    let pending = (gap..after)
                        .map(|index| {
                            donor_pending[index].min(pending_cost(
                                inst,
                                &receiver,
                                right[index],
                                protected_gap,
                            ))
                        })
                        .sum::<i128>();
                    let travel = donor_delta + i128::from(cost) + pending;
                    let displaced = &right[gap..after];
                    // Avoid allocating a Start for a candidate that cannot enter the top eight.
                    if kept.len() == 8 {
                        let worst: &(i128, i128, Start) = kept.last().unwrap();
                        if (
                            travel,
                            pressure,
                            block,
                            displaced,
                            donor.as_slice(),
                            receiver.as_slice(),
                        ) >= (
                            worst.0,
                            worst.1,
                            &worst.2.block,
                            &worst.2.displaced,
                            &worst.2.donor,
                            &worst.2.receiver,
                        ) {
                            continue;
                        }
                    }
                    kept.insert((
                        travel,
                        pressure,
                        Start {
                            window: window.to_vec(),
                            from,
                            to,
                            block: block.to_vec(),
                            displaced: displaced.to_vec(),
                            donor: donor.clone(),
                            receiver: receiver.clone(),
                        },
                    ));
                    if kept.len() > 8 {
                        kept.pop_last();
                    }
                }
            }
        }
    }
    let [one, two] = ranked;
    let mut lengths = [one.into_iter(), two.into_iter()];
    let mut starts = Vec::new();
    for rank in 0..8 {
        let next = lengths[rank % 2]
            .next()
            .or_else(|| lengths[1 - rank % 2].next());
        if let Some((_, _, start)) = next {
            starts.push(start);
        }
    }
    Some(starts)
}

fn generate_until(
    inst: &Instance,
    routes: &[Route],
    mut stop: impl FnMut() -> bool,
) -> (Vec<Vec<usize>>, Vec<Start>, bool) {
    if stop() {
        return (Vec::new(), Vec::new(), true);
    }
    let Some(windows) = select_windows(inst, routes, &mut stop) else {
        return (Vec::new(), Vec::new(), true);
    };
    let mut pairs: Vec<Vec<_>> = windows
        .iter()
        .map(|window| {
            window
                .iter()
                .flat_map(|&from| {
                    window
                        .iter()
                        .copied()
                        .filter(move |&to| from != to)
                        .map(move |to| ((from, to), None))
                })
                .collect()
        })
        .collect();
    let mut output = Vec::new();
    let mut seen = HashSet::new();
    for rank in 0..8 {
        for pair_slot in 0..pairs.iter().map(Vec::len).max().unwrap_or(0) {
            for (window, pairs) in windows.iter().zip(&mut pairs) {
                let Some((pair, cache)) = pairs.get_mut(pair_slot) else {
                    continue;
                };
                if stop() {
                    return (windows, output, true);
                }
                if rank == 0 {
                    let Some(starts) = rank_pair(inst, routes, window, *pair, &mut stop) else {
                        return (windows, output, true);
                    };
                    *cache = Some(starts.into_iter());
                    if stop() {
                        return (windows, output, true);
                    }
                }
                if let Some(start) = cache.as_mut().unwrap().next() {
                    if seen.insert(start.clone()) {
                        output.push(start);
                    }
                }
            }
        }
    }
    (windows, output, false)
}

pub(super) fn generate(
    inst: &Instance,
    routes: &[Route],
    end: Option<Instant>,
) -> (Vec<Vec<usize>>, Vec<Start>, bool) {
    generate_until(inst, routes, || {
        end.is_some_and(|deadline| Instant::now() >= deadline)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(n: usize) -> (Instance, Vec<Route>) {
        let mut distances = vec![vec![1; n + 1]; n + 1];
        for (i, row) in distances.iter_mut().enumerate() {
            row[i] = 0;
        }
        let inst = Instance::new(10, vec![1; n], vec![1; n], distances).unwrap();
        let routes = (1..=n).map(|i| vec![i, n + i]).collect();
        (inst, routes)
    }

    #[test]
    fn fixed_stream_rotates_windows_and_pairs_before_ranks() {
        let (inst, routes) = fixture(6);
        let (windows, starts, timed_out) = generate(&inst, &routes, None);
        assert!(!timed_out);
        assert_eq!(
            windows,
            vec![vec![0, 1, 2, 3], vec![0, 1, 2, 4], vec![0, 1, 2, 5]]
        );
        let expected = [
            (3, 0, 1, vec![1], vec![]),
            (4, 0, 1, vec![1], vec![]),
            (5, 0, 1, vec![1], vec![]),
            (3, 0, 2, vec![1], vec![]),
            (4, 0, 2, vec![1], vec![]),
            (5, 0, 2, vec![1], vec![]),
        ];
        for (start, (last, from, to, block, displaced)) in starts.iter().zip(expected) {
            assert_eq!((start.window[3], start.from, start.to), (last, from, to));
            assert_eq!(start.block, block);
            assert_eq!(start.displaced, displaced);
        }
        assert_eq!(starts.iter().collect::<HashSet<_>>().len(), starts.len());
        for window in &windows {
            for &from in window {
                for &to in window.iter().filter(|&&to| to != from) {
                    let pair: Vec<_> = starts
                        .iter()
                        .filter(|s| &s.window == window && s.from == from && s.to == to)
                        .collect();
                    assert!(pair.len() <= 8);
                    assert_eq!((pair[0].block.len(), pair[1].block.len()), (1, 2));
                    for start in pair {
                        assert!(inst.route_cost(&start.receiver).is_some());
                        assert!(start
                            .receiver
                            .windows(start.block.len())
                            .any(|b| b == start.block));
                        let mut before = routes[from].clone();
                        before.extend(&routes[to]);
                        let mut after = start.donor.clone();
                        after.extend(&start.receiver);
                        after.extend(&start.displaced);
                        before.sort_unstable();
                        after.sort_unstable();
                        assert_eq!(before, after);
                    }
                }
            }
        }
        assert_eq!(generate(&inst, &routes, None), (windows, starts, false));
    }

    #[test]
    fn cancellation_returns_only_completed_prefix() {
        let (inst, routes) = fixture(3);
        let mut polls = 0;
        let (_, full, _) = generate_until(&inst, &routes, || {
            polls += 1;
            false
        });
        for limit in 1..=polls {
            let mut count = 0;
            let (_, prefix, timed_out) = generate_until(&inst, &routes, || {
                count += 1;
                count == limit
            });
            assert!(timed_out, "missed poll {limit}");
            assert!(full.starts_with(&prefix), "changed prefix at poll {limit}");
        }
        assert_eq!(
            generate(&inst, &routes, Some(Instant::now())),
            (vec![], vec![], true)
        );
        assert_eq!(generate(&inst, &routes[..1], None), (vec![], vec![], false));
    }
}
