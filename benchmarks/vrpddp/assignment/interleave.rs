//! Exact pricing for two fixed, oriented service sequences.
use super::{Instance, Route};
use std::time::Instant;

type Cell = [Option<i64>; 2];

pub(super) fn orientations(inst: &Instance, route: &[usize]) -> Vec<Route> {
    let mut reversed = Vec::with_capacity(route.len());
    let mut end = route.len();
    while end > 0 {
        let paired = end >= 2
            && (1..=inst.n()).contains(&route[end - 2])
            && route[end - 1] == inst.n() + route[end - 2];
        let start = end - if paired { 2 } else { 1 };
        reversed.extend_from_slice(&route[start..end]);
        end = start;
    }
    let mut result = vec![];
    if inst.route_cost(route).is_some() {
        result.push(route.to_vec());
    }
    if reversed != route && inst.route_cost(&reversed).is_some() {
        result.push(reversed);
    }
    result.sort_unstable();
    result
}

pub(super) fn scratch_bytes(a: usize, b: usize) -> Option<usize> {
    let grid = a.checked_add(1)?.checked_mul(b.checked_add(1)?)?;
    let total = a.checked_add(b)?;
    grid.checked_mul(std::mem::size_of::<Cell>())?
        .checked_add(
            total
                .checked_add(2)?
                .checked_mul(std::mem::size_of::<i128>())?,
        )?
        .checked_add(total.checked_mul(std::mem::size_of::<usize>())?)
}

fn check_deadline(end: Option<Instant>) -> Result<(), &'static str> {
    if end.is_some_and(|deadline| Instant::now() >= deadline) {
        Err("deadline")
    } else {
        Ok(())
    }
}

fn visit(states: &mut usize, limit: usize, end: Option<Instant>) -> Result<(), &'static str> {
    if *states >= limit {
        return Err("states");
    }
    if *states % 256 == 0 {
        check_deadline(end)?;
    }
    *states += 1;
    Ok(())
}

fn allocate<T>(capacity: usize) -> Result<Vec<T>, &'static str> {
    let mut data = Vec::new();
    data.try_reserve_exact(capacity).map_err(|_| "memory")?;
    Ok(data)
}

fn walk(
    inst: &Instance,
    route: impl Iterator<Item = usize>,
    mut load: i128,
    arc: impl Fn(usize, usize) -> i64,
) -> Option<i64> {
    let mut previous = 0;
    let mut cost = 0i64;
    for id in route {
        if previous > inst.n() && previous - inst.n() == id {
            return None;
        }
        let demand = i128::from(inst.demand(id));
        load += if id <= inst.n() { -demand } else { demand };
        if !(0..=i128::from(inst.capacity())).contains(&load) {
            return None;
        }
        cost = cost.checked_add(arc(previous, id))?;
        previous = id;
    }
    cost.checked_add(arc(previous, 0))
}

pub(super) fn price(
    inst: &Instance,
    a: &[usize],
    b: &[usize],
    concat_only: bool,
    states: &mut usize,
    limit: usize,
    end: Option<Instant>,
) -> Result<Option<(i64, Route)>, &'static str> {
    price_with_arc(inst, [a, b], concat_only, states, limit, end, |u, v| {
        inst.dist(u, v)
    })
}

fn price_with_arc(
    inst: &Instance,
    paths: [&[usize]; 2],
    concat_only: bool,
    states: &mut usize,
    limit: usize,
    end: Option<Instant>,
    arc: impl Fn(usize, usize) -> i64,
) -> Result<Option<(i64, Route)>, &'static str> {
    check_deadline(end)?;
    let [a, b] = paths;
    if (a.is_empty() && b.is_empty())
        || paths
            .into_iter()
            .flatten()
            .any(|&id| id == 0 || id >= inst.q.len())
    {
        return Ok(None);
    }
    let mut demand = [0i128; 2];
    for &id in paths.into_iter().flatten() {
        demand[usize::from(id > inst.n())] += i128::from(inst.demand(id));
    }
    let capacity = i128::from(inst.capacity());
    if demand.into_iter().any(|sum| sum > capacity) {
        return Ok(None);
    }
    if concat_only {
        let cost_ab = walk(inst, a.iter().chain(b).copied(), demand[0], &arc);
        let cost_ba = walk(inst, b.iter().chain(a).copied(), demand[0], &arc);
        let best = match (cost_ab, cost_ba) {
            (None, None) => return Ok(None),
            (Some(cost), None) => (cost, [a, b]),
            (None, Some(cost)) => (cost, [b, a]),
            (Some(x), Some(y)) => {
                if x < y || (x == y && a.iter().chain(b).le(b.iter().chain(a))) {
                    (x, [a, b])
                } else {
                    (y, [b, a])
                }
            }
        };
        let mut route = allocate(a.len() + b.len())?;
        for path in best.1 {
            route.extend_from_slice(path);
        }
        check_deadline(end)?;
        return Ok(Some((best.0, route)));
    }
    // The empty depot state is counted separately from the two ending sides.
    visit(states, limit, end)?;
    if scratch_bytes(a.len(), b.len()).is_none_or(|bytes| bytes > 32 * 1024 * 1024) {
        return Err("memory");
    }
    let prefix = |path: &[usize]| -> Result<Vec<i128>, &'static str> {
        let mut sums = allocate(path.len() + 1)?;
        let mut sum = 0;
        sums.push(sum);
        for &id in path {
            let demand = i128::from(inst.demand(id));
            sum += if id <= inst.n() { -demand } else { demand };
            sums.push(sum);
        }
        Ok(sums)
    };
    let pa = prefix(a)?;
    let pb = prefix(b)?;
    let width = b.len() + 1;
    let count = (a.len() + 1) * width;
    check_deadline(end)?;
    let mut suffix: Vec<Cell> = allocate(count)?;
    suffix.resize(count, [None; 2]);

    // A suffix value includes its depot return. Because arc costs are
    // nonnegative, an overflowing suffix cannot be part of a representable route.
    let arc = &arc;
    let next = |suffix: &[Cell], i: usize, j: usize, previous: usize| {
        [(a.get(i), i + 1, j, 0), (b.get(j), i, j + 1, 1)]
            .into_iter()
            .filter_map(move |(id, ni, nj, side)| {
                let &id = id?;
                if previous > inst.n() && previous - inst.n() == id {
                    return None;
                }
                let tail = suffix[ni * width + nj][side]?;
                let cost = arc(previous, id).checked_add(tail)?;
                Some((cost, id, ni, nj))
            })
            .min()
    };
    for i in (0..=a.len()).rev() {
        for j in (0..=b.len()).rev() {
            let full = i == a.len() && j == b.len();
            let load_valid = (0..=capacity).contains(&(demand[0] + pa[i] + pb[j]));
            for (side, (path, taken)) in [(a, i), (b, j)].into_iter().enumerate() {
                if taken == 0 {
                    continue;
                }
                visit(states, limit, end)?;
                if load_valid {
                    let previous = path[taken - 1];
                    suffix[i * width + j][side] = if full {
                        Some(arc(previous, 0))
                    } else {
                        next(&suffix, i, j, previous).map(|choice| choice.0)
                    };
                }
            }
        }
    }
    let Some((cost, _, _, _)) = next(&suffix, 0, 0, 0) else {
        check_deadline(end)?;
        return Ok(None);
    };
    // Greedily choose the smallest next ID among minimum-cost suffixes.
    // The fixed sequences come from disjoint paths, so next IDs cannot tie.
    let mut route = allocate(a.len() + b.len())?;
    let (mut i, mut j, mut previous) = (0, 0, 0);
    while let Some((_, id, ni, nj)) = next(&suffix, i, j, previous) {
        route.push(id);
        (i, j, previous) = (ni, nj, id);
    }
    check_deadline(end)?;
    if route.len() != a.len() + b.len()
        || walk(inst, route.iter().copied(), demand[0], arc) != Some(cost)
    {
        return Err("validation");
    }
    Ok(Some((cost, route)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enumerate(
        paths: [&[usize]; 2],
        route: &mut Route,
        score: &impl Fn(&[usize]) -> Option<i64>,
        best: &mut Option<(i64, Route)>,
    ) {
        if paths.iter().all(|path| path.is_empty()) {
            if let Some(cost) = score(route) {
                let candidate = (cost, route.clone());
                if best.as_ref().is_none_or(|old| candidate < *old) {
                    *best = Some(candidate);
                }
            }
            return;
        }
        for (side, path) in paths.iter().enumerate() {
            if let Some((&node, tail)) = path.split_first() {
                let mut remaining = paths;
                remaining[side] = tail;
                route.push(node);
                enumerate(remaining, route, score, best);
                route.pop();
            }
        }
    }

    fn oracle(
        paths: [&[usize]; 2],
        score: impl Fn(&[usize]) -> Option<i64>,
    ) -> Option<(i64, Route)> {
        let mut best = None;
        enumerate(paths, &mut vec![], &score, &mut best);
        best
    }

    fn independent_walk(
        route: &[usize],
        delivery: &[i64],
        pickup: &[i64],
        capacity: i64,
        distance: &[Vec<i64>],
    ) -> Option<i64> {
        let n = delivery.len();
        let physical = |node| if node > n { node - n } else { node };
        let mut load: i128 = route
            .iter()
            .filter(|&&node| node <= n)
            .map(|&node| i128::from(delivery[node - 1]))
            .sum();
        let mut cost = 0i128;
        let mut previous = 0;
        if load > i128::from(capacity) || route.is_empty() {
            return None;
        }
        for &id in route {
            if previous > n && physical(previous) == id {
                return None;
            }
            if id <= n {
                load -= i128::from(delivery[id - 1]);
            } else {
                load += i128::from(pickup[id - n - 1]);
            }
            if load < 0 || load > i128::from(capacity) {
                return None;
            }
            cost += i128::from(distance[physical(previous)][physical(id)]);
            previous = id;
        }
        cost += i128::from(distance[physical(previous)][0]);
        i64::try_from(cost).ok()
    }

    #[test]
    fn exhaustive_shuffles() {
        let mut seed = 530u64;
        let mut sample = |limit| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 32) as usize % limit
        };
        for fixture in 0..2048 {
            let n = 1 + fixture % 5;
            let capacity = (1 + sample(12)) as i64;
            let delivery: Vec<_> = (0..n)
                .map(|_| sample(5).min(capacity as usize) as i64)
                .collect();
            let pickup: Vec<_> = (0..n)
                .map(|_| sample(5).min(capacity as usize) as i64)
                .collect();
            let mut matrix = vec![vec![0; n + 1]; n + 1];
            for i in 0..=n {
                for j in 0..=i {
                    let cost = sample(9) as i64;
                    matrix[i][j] = cost;
                    matrix[j][i] = cost;
                }
            }
            let instance =
                Instance::new(capacity, delivery.clone(), pickup.clone(), matrix.clone()).unwrap();
            let mut ids: Route = (1..=2 * n).collect();
            for i in (1..ids.len()).rev() {
                ids.swap(i, sample(i + 1));
            }
            let length = 1 + sample(ids.len());
            let cut = sample(length + 1);
            let paths = [&ids[..cut], &ids[cut..length]];
            let score =
                |route: &[usize]| independent_walk(route, &delivery, &pickup, capacity, &matrix);
            let expected = oracle(paths, score);
            let mut states = 0;
            assert_eq!(
                price(
                    &instance,
                    paths[0],
                    paths[1],
                    false,
                    &mut states,
                    usize::MAX,
                    None
                ),
                Ok(expected.clone()),
                "fixture {fixture}"
            );
            let best_concat = [paths, [paths[1], paths[0]]]
                .into_iter()
                .filter_map(|orders| {
                    let route = orders.concat();
                    score(&route).map(|cost| (cost, route))
                })
                .min();
            assert_eq!(
                price(
                    &instance,
                    paths[0],
                    paths[1],
                    true,
                    &mut states,
                    usize::MAX,
                    None
                ),
                Ok(best_concat)
            );
            if let Some((cost, route)) = expected {
                assert_eq!(instance.route_cost(&route), Some(cost));
            }

            // The production constructor rejects asymmetric matrices. Feed
            // directed arcs to the pricing core and compare by independent walk.
            if fixture % 4 == 0 {
                for (i, row) in matrix.iter_mut().enumerate() {
                    for (j, cost) in row.iter_mut().enumerate() {
                        if i < j {
                            *cost = sample(9) as i64;
                        }
                    }
                }
                let physical = |id| if id > n { id - n } else { id };
                assert_eq!(
                    price_with_arc(
                        &instance,
                        paths,
                        false,
                        &mut states,
                        usize::MAX,
                        None,
                        |u, v| matrix[physical(u)][physical(v)]
                    ),
                    Ok(oracle(paths, |route| independent_walk(
                        route, &delivery, &pickup, capacity, &matrix
                    ))),
                );
            }
        }
    }

    #[test]
    fn reproducible_interleaving_beats_all_oriented_concatenations() {
        let coordinates: [(f64, f64); 5] = [(0., 0.), (1., 7.), (9., 5.), (2., 10.), (11., 10.)];
        let matrix = coordinates
            .iter()
            .map(|&(x, y)| {
                coordinates
                    .iter()
                    .map(|&(u, v)| (x - u).hypot(y - v).ceil() as i64)
                    .collect()
            })
            .collect();
        let instance = Instance::new(13, vec![3, 4, 2, 4], vec![1, 1, 4, 2], matrix).unwrap();
        let a = [1, 5, 2, 6];
        let b = [3, 7, 4, 8];
        assert_eq!(instance.route_cost(&a), Some(28));
        assert_eq!(instance.route_cost(&b), Some(35));
        assert_eq!(
            orientations(&instance, &a),
            vec![vec![1, 5, 2, 6], vec![2, 6, 1, 5]]
        );
        assert_eq!(orientations(&instance, &[1, 5]), vec![vec![1, 5]]);
        assert_eq!(orientations(&instance, &[5, 1]), vec![vec![1, 5]]);
        let mut states = 0;
        let mut merged = None;
        let mut concat = None;
        for a in orientations(&instance, &a) {
            for b in orientations(&instance, &b) {
                let result =
                    price(&instance, &a, &b, false, &mut states, usize::MAX, None).unwrap();
                assert_eq!(result, oracle([&a, &b], |r| instance.route_cost(r)));
                merged = merged.into_iter().chain(result).min();
                concat = concat
                    .into_iter()
                    .chain(price(&instance, &a, &b, true, &mut states, usize::MAX, None).unwrap())
                    .min();
            }
        }
        assert_eq!(merged, Some((38, vec![1, 5, 3, 7, 4, 8, 2, 6])));
        assert_eq!(concat.map(|best| best.0), Some(43));
    }

    #[test]
    fn state_cap_deadline_and_overflow() {
        let matrix = vec![vec![0, 0, 0], vec![0, 0, i64::MAX], vec![0, i64::MAX, 0]];
        let inst = Instance::new(i64::MAX, vec![0, 0], vec![0, 0], matrix).unwrap();
        let mut states = 0;
        assert_eq!(
            price(
                &inst,
                &[1],
                &[2],
                false,
                &mut states,
                5,
                Some(Instant::now())
            ),
            Err("deadline")
        );
        assert_eq!(states, 0);
        assert_eq!(
            price(&inst, &[1], &[2], false, &mut states, 4, None),
            Err("states")
        );
        assert_eq!(states, 4);
        assert_eq!(
            price(&inst, &[1], &[2], false, &mut states, 9, None),
            Ok(Some((i64::MAX, vec![1, 2])))
        );
        assert_eq!(states, 9);
        assert_eq!(
            price(&inst, &[1, 2, 3], &[], false, &mut states, usize::MAX, None),
            Ok(None)
        );
        assert_eq!(
            price(&inst, &[3], &[1], false, &mut states, usize::MAX, None),
            Ok(Some((0, vec![1, 3])))
        );
        let inst = Instance::new(
            i64::MAX,
            vec![i64::MAX; 2],
            vec![i64::MAX; 2],
            vec![vec![0; 3]; 3],
        )
        .unwrap();
        assert_eq!(
            price(&inst, &[1], &[2], false, &mut states, usize::MAX, None),
            Ok(None)
        );
        assert_eq!(
            price(&inst, &[1, 3], &[], false, &mut states, usize::MAX, None),
            Ok(Some((0, vec![1, 3])))
        );
    }
}
