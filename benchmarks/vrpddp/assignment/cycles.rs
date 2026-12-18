use crate::vrpddp::{Instance, Route};
use std::time::Instant;

use super::search::{expired, Random};

#[derive(Clone)]
struct Transfer {
    from: usize,
    to: usize,
    tokens: Route,
    load: [i128; 2],
    score: i128,
}

fn totals(inst: &Instance, route: &[usize]) -> [i128; 2] {
    let mut result = [0; 2];
    for &node in route {
        result[usize::from(node > inst.n())] += i128::from(inst.demand(node));
    }
    result
}

fn apply(
    inst: &Instance,
    routes: &[Route],
    transfers: &[Transfer],
    mut stop: impl FnMut() -> bool,
) -> Option<Vec<Route>> {
    let mut result = routes.to_vec();
    let mut loads: Vec<_> = routes.iter().map(|route| totals(inst, route)).collect();
    for transfer in transfers {
        if stop() {
            return None;
        }
        for &node in &transfer.tokens {
            let index = result[transfer.from].iter().position(|&t| t == node)?;
            result[transfer.from].remove(index);
        }
        for (kind, load) in transfer.load.into_iter().enumerate() {
            loads[transfer.from][kind] -= load;
            loads[transfer.to][kind] += load;
        }
    }
    for transfer in transfers {
        if stop() {
            return None;
        }
        result[transfer.to].extend(&transfer.tokens);
    }
    if stop() || result.iter().any(Vec::is_empty) {
        return None;
    }
    if loads
        .iter()
        .flatten()
        .any(|&load| load > i128::from(inst.capacity()))
    {
        return None;
    }
    let mut seen = vec![false; 2 * inst.n() + 1];
    for &token in result.iter().flatten() {
        if std::mem::replace(&mut seen[token], true) {
            return None;
        }
    }
    if !seen[1..].iter().all(|&present| present) || stop() {
        return None;
    }
    Some(result)
}

fn bundles(
    inst: &Instance,
    routes: &[Route],
    from: usize,
    to: usize,
    single: bool,
    random: &mut Random,
    end: Option<Instant>,
) -> Vec<Transfer> {
    let source = &routes[from];
    let target = &routes[to];
    let site = |node| (node - 1) % inst.n();
    let mut candidates = Vec::new();
    for &token in source {
        if expired(end) {
            break;
        }
        let mut groups = vec![vec![token]];
        if !single {
            let colocated: Route = source
                .iter()
                .copied()
                .filter(|&other| site(other) == site(token))
                .collect();
            if colocated.len() > 1 {
                groups.push(colocated);
            }
            let mut neighbors = source.clone();
            neighbors.sort_unstable_by_key(|&node| (node != token, inst.dist(token, node), node));
            groups.extend((2..=4.min(source.len())).map(|size| neighbors[..size].to_vec()));
        }
        // Score the complete deletion, including both newly adjacent edges.
        // Capacity is checked only once all transfers are applied.
        for mut tokens in groups {
            tokens.sort_unstable();
            let mut previous = 0;
            let mut reduced = 0i128;
            for node in source
                .iter()
                .copied()
                .filter(|n| !tokens.contains(n))
                .chain([0])
            {
                reduced += i128::from(inst.dist(previous, node));
                previous = node;
            }
            let removal = i128::from(inst.route_cost(source).unwrap()) - reduced;
            let insertion: i128 = tokens
                .iter()
                .map(|&node| {
                    let mut previous = 0;
                    target
                        .iter()
                        .copied()
                        .chain([0])
                        .map(|next| {
                            let delta = i128::from(inst.dist(previous, node))
                                + i128::from(inst.dist(node, next))
                                - i128::from(inst.dist(previous, next));
                            previous = next;
                            delta
                        })
                        .min()
                        .unwrap()
                })
                .sum();
            candidates.push((insertion - removal, random.next(), tokens));
        }
    }
    candidates.sort_unstable();
    let mut transfers: Vec<Transfer> = Vec::new();
    for (score, _, tokens) in candidates {
        if transfers.iter().any(|transfer| transfer.tokens == tokens) {
            continue;
        }
        let load = totals(inst, &tokens);
        transfers.push(Transfer {
            from,
            to,
            tokens,
            load,
            score,
        });
        if transfers.len() == 8 {
            break;
        }
    }
    transfers
}

pub(super) fn propose(
    inst: &Instance,
    routes: &[Route],
    selected: &[usize],
    single: bool,
    random: &mut Random,
    end: Option<Instant>,
    feasible: &mut u64,
) -> Option<Vec<Route>> {
    let &root = selected.first()?;
    if selected.len() < 3 {
        return None;
    }
    let mut pairs = std::collections::HashMap::new();
    for &from in selected {
        for &to in selected.iter().filter(|&&to| to != from) {
            if expired(end) {
                return None;
            }
            pairs.insert(
                (from, to),
                bundles(inst, routes, from, to, single, random, end),
            );
        }
    }

    let mut beam = vec![(0, vec![root], Vec::<Transfer>::new())];
    let mut best = None;
    for length in 1..=if single { 3 } else { selected.len().min(6) } {
        let mut next = Vec::new();
        for (score, path, transfers) in beam {
            if expired(end) {
                return None;
            }
            let last = *path.last().unwrap();
            if length >= 3 {
                for outgoing in &pairs[&(last, root)] {
                    let mut closed = transfers.clone();
                    closed.push(outgoing.clone());
                    if let Some(groups) = apply(inst, routes, &closed, || expired(end)) {
                        *feasible += 1;
                        let rank = (score + outgoing.score, random.next());
                        if best.as_ref().is_none_or(|(old, _)| rank < *old) {
                            best = Some((rank, groups));
                        }
                    }
                }
            }
            if length == (if single { 3 } else { selected.len().min(6) }) {
                continue;
            }
            for &to in selected.iter().filter(|to| !path.contains(to)) {
                for transfer in &pairs[&(last, to)] {
                    let mut new_path = path.clone();
                    new_path.push(to);
                    let mut new_transfers = transfers.clone();
                    new_transfers.push(transfer.clone());
                    next.push((
                        score + transfer.score,
                        random.next(),
                        new_path,
                        new_transfers,
                    ));
                }
            }
        }
        next.sort_unstable_by_key(|entry| (entry.0, entry.1));
        beam = next
            .into_iter()
            .take(16)
            .map(|(score, _, path, transfers)| (score, path, transfers))
            .collect();
    }
    best.map(|(_, groups)| groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrpddp::assignment::decode::Decoder;

    #[test]
    fn simultaneous_edits_and_interruptions_match_rebuild_oracle() {
        let mut random = Random::new(45);
        for fixture in 0..1000 {
            let n = 6;
            let count = 3 + fixture % 4;
            let distance = (0..=n)
                .map(|a: usize| {
                    (0..=n)
                        .map(|b: usize| (a.abs_diff(b) * (1 + fixture % 7)) as i64)
                        .collect()
                })
                .collect();
            let delivery = (0..n).map(|_| (random.next() % 6) as i64).collect();
            let pickup = (0..n).map(|_| (random.next() % 6) as i64).collect();
            let inst = Instance::new(5 + (fixture % 8) as i64, delivery, pickup, distance).unwrap();
            let start = inst.fallback();
            let mut transfers = Vec::new();
            let mut destination = vec![0; 2 * n + 1];
            for (from, route) in start.routes.iter().enumerate() {
                let tokens: Route = route
                    .iter()
                    .copied()
                    .filter(|&node| {
                        let send = from < count && (random.next() % 2 == 0 || node == route[0]);
                        destination[node] = if send { (from + 1) % count } else { from };
                        send
                    })
                    .collect();
                if from < count {
                    transfers.push(Transfer {
                        from,
                        to: (from + 1) % count,
                        load: totals(&inst, &tokens),
                        tokens,
                        score: 0,
                    });
                }
            }
            // Numerical ID order is a direct feasible witness whenever endpoint loads fit.
            let mut rebuilt = vec![Vec::new(); n];
            for (node, &route) in destination.iter().enumerate().skip(1) {
                rebuilt[route].push(node);
            }
            let oracle = inst.evaluate(&rebuilt).ok();
            let actual = apply(&inst, &start.routes, &transfers, || false);
            assert_eq!(oracle.is_some(), actual.is_some(), "fixture {fixture}");
            for boundary in 0..2 * transfers.len() + 2 {
                let mut calls = 0;
                assert!(
                    apply(&inst, &start.routes, &transfers, || {
                        let stop = calls == boundary;
                        calls += 1;
                        stop
                    })
                    .is_none(),
                    "fixture {fixture}, boundary {boundary}"
                );
                assert_eq!(start, inst.fallback());
            }
            if let Some(mut actual) = actual {
                let result = Decoder::new(&inst)
                    .cover(&actual, Some(&start.routes), None)
                    .unwrap();
                for route in &mut actual {
                    route.sort_unstable();
                }
                assert_eq!(actual, rebuilt);
                assert_eq!(inst.evaluate(&result.routes).unwrap(), result);
                let direct_cost: i64 = result
                    .routes
                    .iter()
                    .map(|route| {
                        [0].iter()
                            .chain(route)
                            .copied()
                            .zip(route.iter().copied().chain([0]))
                            .map(|(a, b)| inst.dist(a, b))
                            .sum::<i64>()
                    })
                    .sum();
                assert_eq!(direct_cost, result.cost);
            }
        }
    }
}
