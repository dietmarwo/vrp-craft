use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use crate::vrpddp::{Instance, Route, Solution};

use super::{construct, cycles, decode::Decoder};

pub(super) struct Random(u64);

impl Random {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        value ^ (value >> 31)
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, (self.next() % (i as u64 + 1)) as usize);
        }
    }
}

pub(super) fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

fn partition(solution: &Solution) -> Vec<Route> {
    let mut key = solution.routes.clone();
    for route in &mut key {
        route.sort_unstable();
    }
    key.sort_unstable();
    key
}

/// Fraction of expanded services outside the maximum-overlap route matching.
pub fn distance(a: &Solution, b: &Solution) -> f64 {
    let size = a.routes.len().max(b.routes.len());
    let mut overlap = vec![vec![0i64; size]; size];
    let owner: HashMap<_, _> = a
        .routes
        .iter()
        .enumerate()
        .flat_map(|(row, route)| route.iter().map(move |&node| (node, row)))
        .collect();
    let mut count_b = 0;
    for (column, route) in b.routes.iter().enumerate() {
        count_b += route.len();
        for node in route {
            if let Some(&row) = owner.get(node) {
                overlap[row][column] += 1;
            }
        }
    }
    let count = owner.len().max(count_b);
    if count == 0 {
        return 0.0;
    }

    // Hungarian algorithm with dummy routes and negated intersection weights.
    let mut row_price = vec![0; size + 1];
    let mut col_price = vec![0; size + 1];
    let mut matching = vec![0; size + 1];
    let mut previous = vec![0; size + 1];
    for row in 1..=size {
        matching[0] = row;
        let mut column = 0;
        let mut slack = vec![i64::MAX; size + 1];
        let mut used = vec![false; size + 1];
        loop {
            used[column] = true;
            let current = matching[column];
            let mut delta = i64::MAX;
            let mut next = 0;
            for candidate in 1..=size {
                if used[candidate] {
                    continue;
                }
                let cost = -overlap[current - 1][candidate - 1]
                    - row_price[current]
                    - col_price[candidate];
                if cost < slack[candidate] {
                    slack[candidate] = cost;
                    previous[candidate] = column;
                }
                if slack[candidate] < delta {
                    delta = slack[candidate];
                    next = candidate;
                }
            }
            for candidate in 0..=size {
                if used[candidate] {
                    row_price[matching[candidate]] += delta;
                    col_price[candidate] -= delta;
                } else {
                    slack[candidate] -= delta;
                }
            }
            column = next;
            if matching[column] == 0 {
                break;
            }
        }
        while column != 0 {
            let predecessor = previous[column];
            matching[column] = matching[predecessor];
            column = predecessor;
        }
    }
    let matched: i64 = (1..=size)
        .map(|col| overlap[matching[col] - 1][col - 1])
        .sum();
    (count - matched as usize) as f64 / count as f64
}

fn edge_difference(a: &Solution, b: &Solution) -> usize {
    fn edges(solution: &Solution) -> HashSet<(usize, usize)> {
        solution
            .routes
            .iter()
            .flat_map(|route| {
                [0].iter()
                    .chain(route)
                    .copied()
                    .zip(route.iter().copied().chain([0]))
            })
            .collect()
    }
    edges(a).symmetric_difference(&edges(b)).count()
}

fn select(
    inst: &Instance,
    routes: &[Route],
    visits: &[usize],
    uniform: bool,
    random: &mut Random,
    end: Option<Instant>,
) -> Option<Vec<usize>> {
    let mut indices: Vec<_> = (0..routes.len()).collect();
    if routes.is_empty() || expired(end) {
        return None;
    }
    random.shuffle(&mut indices);
    let mode = random.next() % 5;
    if uniform || mode == 0 {
        return Some(indices);
    }
    let &root = indices.iter().max_by_key(|&&i| {
        let route = &routes[i];
        match mode {
            1 => {
                i128::from(inst.dist(0, route[0]))
                    + i128::from(inst.dist(*route.last().unwrap(), 0))
            }
            2 | 3 => route
                .windows(2)
                .map(|pair| i128::from(inst.dist(pair[0], pair[1])))
                .max()
                .unwrap_or(0),
            _ => -(visits.get(i).copied().unwrap_or(0) as i128),
        }
    })?;
    let mut distances = Vec::with_capacity(indices.len());
    for i in indices {
        if expired(end) {
            return None;
        }
        let near = routes[root]
            .iter()
            .flat_map(|&a| routes[i].iter().map(move |&b| inst.dist(a, b)))
            .min()
            .unwrap();
        distances.push((i != root, near, i));
    }
    distances.sort_unstable();
    Some(distances.into_iter().map(|(_, _, i)| i).collect())
}

fn medoid(inst: &Instance, route: &[usize], end: Option<Instant>) -> Option<usize> {
    let mut best = None;
    for &node in route {
        if expired(end) {
            return None;
        }
        let value: i128 = route
            .iter()
            .map(|&other| i128::from(inst.dist(node, other)))
            .sum();
        let candidate = (value, node);
        if best.is_none_or(|old| candidate < old) {
            best = Some(candidate);
        }
    }
    best.map(|(_, node)| node)
}

fn region_groups(
    inst: &Instance,
    routes: &[Route],
    order: &[usize],
    fraction: usize,
    varying: bool,
    uniform: bool,
    random: &mut Random,
    end: Option<Instant>,
    placements: &mut u64,
    released: &mut usize,
) -> Option<Vec<Route>> {
    let target = 2 * inst.n() * fraction;
    let mut count = 0;
    let take = order
        .iter()
        .enumerate()
        .map(|(i, &r)| {
            count += routes[r].len();
            ((count * 100).abs_diff(target), i + 1)
        })
        .min()?
        .1;
    let selected = &order[..take];
    let mut tokens: Route = selected
        .iter()
        .flat_map(|&i| routes[i].iter().copied())
        .collect();
    *released = tokens.len();
    let k = if varying {
        match random.next() % 3 {
            0 => take.saturating_sub(1).max(1),
            1 => take,
            _ => (take + 1).min(tokens.len()),
        }
    } else {
        take
    };

    let mut centers = Vec::with_capacity(k);
    if uniform {
        random.shuffle(&mut tokens);
        centers.extend_from_slice(&tokens[..k]);
    } else {
        for &i in selected.iter().take(k) {
            let medoid = medoid(inst, &routes[i], end)?;
            let boundary = routes[i].iter().copied().min_by_key(|&node| {
                order.get(take).map_or(0, |&j| {
                    routes[j]
                        .iter()
                        .map(|&other| inst.dist(node, other))
                        .min()
                        .unwrap()
                })
            })?;
            centers.push(match random.next() % 3 {
                0 => boundary,
                1 => routes[i][(random.next() % routes[i].len() as u64) as usize],
                _ => medoid,
            });
        }
        if centers.len() < k {
            centers.push(tokens.iter().copied().max_by_key(|&node| {
                centers
                    .iter()
                    .map(|&center| inst.dist(node, center))
                    .min()
                    .unwrap()
            })?);
        }
    }
    let mut groups = construct::region(inst, &tokens, k, &centers, end, placements)?;
    // The allocator may leave some centers empty. Split a populated route to
    // maintain the requested count without changing the released token set.
    while groups.len() < k {
        if expired(end) {
            return None;
        }
        let route = groups
            .iter_mut()
            .filter(|route| route.len() > 1)
            .max_by_key(|route| route.len())?;
        let node = route.pop()?;
        groups.push(vec![node]);
    }
    let mut replacement = groups.into_iter();
    // Preserve indices of untouched routes whenever the route count is retained.
    let mut result: Vec<Route> = routes
        .iter()
        .enumerate()
        .filter_map(|(i, route)| {
            if selected.contains(&i) {
                replacement.next()
            } else {
                Some(route.clone())
            }
        })
        .collect();
    result.extend(replacement);
    (!expired(end)).then_some(result)
}

pub fn run(
    inst: &Instance,
    start: &Solution,
    arm: &str,
    seed: u64,
    end: Option<Instant>,
    limit: usize,
    mut descent: impl FnMut(&Solution, Option<Instant>) -> Solution,
) -> (Solution, usize, String) {
    let mut options = arm.split('-');
    let policy = options.next().unwrap_or("");
    let modifiers: HashSet<_> = options.collect();
    let uphill = modifiers.contains("uphill");
    let restarting = modifiers.contains("restart");
    let importing = modifiers.contains("import");
    let start = inst
        .evaluate(&start.routes)
        .unwrap_or_else(|_| inst.fallback());
    let initial_key = partition(&start);
    let mut best = start.clone();
    let mut current = start.clone();
    let mut offered: Option<Solution> = None;
    let mut archive = vec![start];
    let mut recent = VecDeque::from([initial_key.clone()]);
    let mut decoder = Decoder::new(inst);
    let mut selection = Random::new(seed);
    let mut transfers = Random(selection.next());
    let mut reconstruction = Random(selection.next());
    let mut visits = vec![0; current.routes.len()];
    let mut completed = 0;
    let mut accepted = 0;
    let mut uphill_accepted = 0;
    let mut uphill_streak = 0;
    let mut restarts = 0;
    let mut failures = 0;
    let mut feasible = 0;
    let mut placements = 0;
    let mut history = Vec::new();
    let started = Instant::now();

    for attempt in 0..limit {
        let Some(order) = select(
            inst,
            &current.routes,
            &visits,
            policy == "random",
            &mut selection,
            end,
        ) else {
            break;
        };
        let mut released = 0;
        let groups = match policy {
            "single" | "cycle" => {
                let size = [3, 5, 8][attempt % 3].min(order.len());
                released = order[..size].iter().map(|&i| current.routes[i].len()).sum();
                cycles::propose(
                    inst,
                    &current.routes,
                    &order[..size],
                    policy == "single",
                    &mut transfers,
                    end,
                    &mut feasible,
                )
            }
            "random" | "region10" | "region20" | "region35" | "regionk" => {
                let fraction = match policy {
                    "region10" => 10,
                    "region35" => 35,
                    _ => 20,
                };
                region_groups(
                    inst,
                    &current.routes,
                    &order,
                    fraction,
                    policy == "regionk",
                    policy == "random",
                    &mut reconstruction,
                    end,
                    &mut placements,
                    &mut released,
                )
            }
            _ => break,
        };
        if expired(end) {
            break;
        }
        let mut proposal_cost = None;
        let mut proposal_hash = None;
        let mut directed_edges = None;
        let mut moved = false;
        if let Some(candidate) = groups.and_then(|groups| {
            let mut inherited = current.routes.clone();
            // When K changes, recover sequences of fixed memberships at their new indices.
            if groups.len() != inherited.len() {
                let memberships: HashMap<_, _> = current
                    .routes
                    .iter()
                    .map(|route| {
                        let mut key = route.clone();
                        key.sort_unstable();
                        (key, route)
                    })
                    .collect();
                inherited = groups
                    .iter()
                    .map(|group| {
                        let mut key = group.clone();
                        key.sort_unstable();
                        memberships
                            .get(&key)
                            .map_or_else(Vec::new, |route| (*route).clone())
                    })
                    .collect();
            }
            decoder.cover(&groups, Some(&inherited), end)
        }) {
            let descended = descent(&candidate, end);
            let checked = inst
                .evaluate(&descended.routes)
                .ok()
                .filter(|result| result.cost == descended.cost && result.cost <= candidate.cost)
                .unwrap_or(candidate);
            if expired(end) {
                break;
            }
            let key = partition(&checked);
            proposal_cost = Some(checked.cost);
            proposal_hash = Some(partition_hash(&key));
            directed_edges = Some(edge_difference(&checked, &current));
            let improves = checked.cost < best.cost;
            if importing
                && key != initial_key
                && offered.as_ref().is_none_or(|old| checked.cost < old.cost)
            {
                offered = Some(checked.clone());
            }
            let epoch_remaining = end.map_or_else(
                || 1.0 - attempt as f64 / limit as f64,
                |deadline| {
                    deadline
                        .saturating_duration_since(Instant::now())
                        .as_secs_f64()
                        / deadline.saturating_duration_since(started).as_secs_f64()
                },
            );
            let eligible_uphill = uphill
                && uphill_streak < 2
                && checked.cost > current.cost
                && (checked.cost - current.cost) as f64
                    <= current.cost as f64 * 0.0015 * epoch_remaining
                && (checked.cost - best.cost) as f64 <= best.cost as f64 * 0.004;
            if improves
                || (!recent.contains(&key) && (checked.cost < current.cost || eligible_uphill))
            {
                let increasing = checked.cost > current.cost;
                uphill_accepted += usize::from(increasing);
                uphill_streak = if increasing { uphill_streak + 1 } else { 0 };
                recent.push_back(key);
                if recent.len() > 8 {
                    recent.pop_front();
                }
                current = checked.clone();
                visits.resize(current.routes.len(), 0);
                accepted += 1;
                moved = true;
            }
            if improves {
                best = checked.clone();
            }
            if restarting {
                retain(&mut archive, checked);
            }
        }
        completed += 1;
        if moved {
            failures = 0;
        } else {
            failures += 1;
            visits[order[0]] += 1;
        }
        if restarting && failures >= 8 {
            if let Some(other) = archive
                .iter()
                .filter(|other| partition(other) != partition(&current))
                .max_by(|a, b| distance(a, &current).total_cmp(&distance(b, &current)))
            {
                current = other.clone();
                visits = vec![0; current.routes.len()];
                uphill_streak = 0;
                restarts += 1;
            }
            failures = 0;
        }
        let cost_json = proposal_cost.map_or_else(|| "null".into(), |cost| cost.to_string());
        let hash_json =
            proposal_hash.map_or_else(|| "null".into(), |hash| format!("\"{hash:016x}\""));
        let edge_json = directed_edges.map_or_else(|| "null".into(), |count| count.to_string());
        history.push(format!(
            "[{cost_json},{},{},{released},{hash_json},{edge_json},{}]",
            current.cost,
            best.cost,
            u8::from(moved)
        ));
    }
    let details = format!(
        "{{\"placements\":{placements},\"dp_states\":{},\"feasible_cycles\":{feasible},\"accepted\":{accepted},\"uphill\":{uphill_accepted},\"restarts\":{restarts},\"services\":{},\"history_columns\":[\"proposal\",\"current\",\"best\",\"released\",\"partition\",\"directed_edge_difference\",\"accepted\"],\"history\":[{}]}}",
        decoder.states, 2 * inst.n(), history.join(",")
    );
    (offered.unwrap_or(best), completed, details)
}

fn partition_hash(key: &[Route]) -> u64 {
    key.iter()
        .flat_map(|route| route.iter().copied().chain([0]))
        .fold(0xcbf29ce484222325u64, |hash, node| {
            (hash ^ node as u64).wrapping_mul(0x100000001b3)
        })
}

fn retain(archive: &mut Vec<Solution>, candidate: Solution) {
    let near = |old: &Solution| distance(old, &candidate) < 0.05;
    if archive
        .iter()
        .any(|old| near(old) && old.cost <= candidate.cost)
    {
        return;
    }
    archive.retain(|old| !near(old));
    archive.push(candidate);
    archive.sort_by_key(|solution| solution.cost);
    archive.truncate(8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_finds_the_best_assignment_and_ignores_route_order() {
        let a = Solution {
            routes: vec![vec![1, 2, 3, 4, 5], vec![6, 7]],
            cost: 0,
        };
        let b = Solution {
            routes: vec![vec![7, 6, 3, 2, 1], vec![4, 5]],
            cost: 0,
        };
        assert_eq!(distance(&a, &b), 3.0 / 7.0);
        assert_eq!(distance(&b, &a), 3.0 / 7.0);
        let same = Solution {
            routes: vec![vec![7, 6], vec![5, 4, 3, 2, 1]],
            cost: 0,
        };
        assert_eq!(distance(&a, &same), 0.0);
        let merged = Solution {
            routes: vec![vec![1, 2, 3, 4, 5, 6, 7]],
            cost: 0,
        };
        assert_eq!(distance(&a, &merged), 2.0 / 7.0);
    }

    #[test]
    fn region_fixtures_preserve_fixed_routes_and_verify_costs() {
        let n = 7;
        for fixture in 0..1000 {
            let metric = (0..=n)
                .map(|a: usize| {
                    (0..=n)
                        .map(|b: usize| (a.abs_diff(b) * (fixture % 7 + 1)) as i64)
                        .collect()
                })
                .collect();
            let inst = Instance::new(4, vec![1; n], vec![1; n], metric).unwrap();
            let start = inst.fallback();
            let mut random = Random::new(fixture as u64);
            let mut order: Vec<_> = (0..n).collect();
            random.shuffle(&mut order);
            let fraction = [10, 20, 35][fixture % 3];
            let take = (1..=n)
                .min_by_key(|&i| (i * 200).abs_diff(2 * n * fraction))
                .unwrap();
            let mut placements = 0;
            let mut released = 0;
            let groups = region_groups(
                &inst,
                &start.routes,
                &order,
                fraction,
                false,
                fixture % 2 == 0,
                &mut random,
                None,
                &mut placements,
                &mut released,
            )
            .unwrap();
            assert_eq!(released, 2 * take);
            for &i in &order[take..] {
                assert_eq!(groups[i], start.routes[i]);
            }
            let reconstructed = Decoder::new(&inst)
                .cover(&groups, Some(&start.routes), None)
                .unwrap();
            for &i in &order[take..] {
                assert_eq!(reconstructed.routes[i], start.routes[i]);
            }
            let mut services: Route = groups.into_iter().flatten().collect();
            services.sort_unstable();
            assert_eq!(services, (1..=2 * n).collect::<Route>());
            let direct_cost: i64 = reconstructed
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
            assert_eq!(reconstructed.cost, direct_cost);
            assert!(region_groups(
                &inst,
                &start.routes,
                &order,
                fraction,
                false,
                false,
                &mut random,
                Some(Instant::now()),
                &mut placements,
                &mut released
            )
            .is_none());
            assert_eq!(start, inst.fallback());
        }
    }

    #[test]
    fn expired_run_keeps_incumbent() {
        let inst = Instance::new(1, vec![1; 3], vec![1; 3], vec![vec![1; 4]; 4]).unwrap();
        let start = inst.fallback();
        let (result, proposals, _) = run(
            &inst,
            &start,
            "single-import",
            1,
            Some(Instant::now()),
            10,
            |_, _| panic!("descent on expired search"),
        );
        assert_eq!(result, start);
        assert_eq!(proposals, 0);
    }
}
