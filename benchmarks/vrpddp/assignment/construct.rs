use crate::vrpddp::{Instance, Route};
use std::{cell::RefCell, rc::Rc, time::Instant};

const WIDTH: usize = 8;
const NEAR: usize = 4;

type Insertions = Rc<RefCell<Vec<Option<(i128, usize)>>>>;

#[derive(Clone)]
struct Group {
    center: usize,
    nodes: Route,
    load: [i64; 2],
    insertions: Insertions,
}

#[derive(Clone)]
struct State {
    groups: Vec<Group>,
    owner: Vec<usize>,
    score: f64,
    repaired: bool,
    refreshed: bool,
}

impl State {
    fn partition(&self) -> Vec<Route> {
        let mut routes: Vec<_> = self
            .groups
            .iter()
            .filter(|g| !g.nodes.is_empty())
            .map(|g| {
                let mut nodes = g.nodes.clone();
                nodes.sort_unstable();
                nodes
            })
            .collect();
        routes.sort_unstable();
        routes
    }
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|e| Instant::now() >= e)
}

fn site(inst: &Instance, node: usize) -> usize {
    if node > inst.n() {
        node - inst.n()
    } else {
        node
    }
}

fn partner(inst: &Instance, node: usize) -> usize {
    if node > inst.n() {
        node - inst.n()
    } else {
        node + inst.n()
    }
}

fn resource(inst: &Instance, node: usize) -> usize {
    usize::from(node > inst.n())
}

fn demands(inst: &Instance, nodes: &[usize]) -> [i64; 2] {
    let mut load = [0; 2];
    for &node in nodes {
        load[resource(inst, node)] += inst.demand(node);
    }
    load
}

fn fits(load: [i64; 2], add: [i64; 2], capacity: i64) -> bool {
    add[0] <= capacity - load[0] && add[1] <= capacity - load[1]
}

fn seeds(inst: &Instance, k: usize, demand_first: bool) -> Vec<usize> {
    let mut centers = Vec::with_capacity(k);
    let mut nearest = (0..=inst.n())
        .map(|node| inst.dist(0, node))
        .collect::<Vec<_>>();
    let mut used = vec![false; inst.n() + 1];
    for depth in 0..k {
        let chosen = (1..=inst.n())
            .filter(|&node| !used[node])
            .max_by_key(|&node| {
                let demand =
                    i128::from(inst.demand(node)) + i128::from(inst.demand(node + inst.n()));
                (
                    if demand_first { demand } else { 0 },
                    nearest[node],
                    std::cmp::Reverse(node),
                )
            })
            .unwrap();
        centers.push(chosen);
        used[chosen] = true;
        for (node, d) in nearest.iter_mut().enumerate().skip(1) {
            let arc = inst.dist(chosen, node);
            *d = if depth == 0 { arc } else { (*d).min(arc) };
        }
    }
    centers
}

fn scale(inst: &Instance) -> f64 {
    let mut arcs = Vec::new();
    for a in 1..=inst.n() {
        for b in a + 1..=inst.n() {
            let d = inst.dist(a, b);
            if d > 0 {
                arcs.push(d);
            }
        }
    }
    if arcs.is_empty() {
        return 1.0;
    }
    let mid = arcs.len() / 2;
    *arcs.select_nth_unstable(mid).1 as f64
}

fn legal(inst: &Instance, from: usize, to: usize) -> bool {
    from <= inst.n() || from - inst.n() != to
}

// Demand totals certify a membership, while this provisional sequence only
// estimates distance. Its arcs must be legal. The decoder checks prefix loads.
fn insertion(inst: &Instance, route: &[usize], nodes: &[usize]) -> (i128, usize) {
    let first = nodes[0];
    let last = nodes[nodes.len() - 1];
    let internal = if nodes.len() == 2 {
        inst.dist(first, last)
    } else {
        0
    };
    (0..=route.len())
        .filter_map(|at| {
            let a = if at == 0 { 0 } else { route[at - 1] };
            let b = route.get(at).copied().unwrap_or(0);
            if !legal(inst, a, first) || !legal(inst, last, b) {
                return None;
            }
            let increase = i128::from(inst.dist(a, first))
                + i128::from(internal)
                + i128::from(inst.dist(last, b))
                - if route.is_empty() {
                    0
                } else {
                    i128::from(inst.dist(a, b))
                };
            Some((increase, at))
        })
        .min()
        .expect("at most one boundary is forbidden for each split service")
}

fn cached_insertion(inst: &Instance, group: &Group, nodes: &[usize]) -> (i128, usize) {
    if group.nodes.is_empty() {
        return insertion(inst, &group.nodes, nodes);
    }
    let mut entries = group.insertions.borrow_mut();
    if entries.is_empty() {
        entries.resize(3 * inst.n() + 1, None);
    }
    let key = if nodes.len() == 1 {
        nodes[0]
    } else {
        nodes[0] + 2 * inst.n()
    };
    *entries[key].get_or_insert_with(|| insertion(inst, &group.nodes, nodes))
}

fn placement(
    inst: &Instance,
    state: &State,
    group: usize,
    nodes: &[usize],
    add: [i64; 2],
    unit: f64,
) -> (f64, usize) {
    let target = &state.groups[group];
    let (distance, at) = cached_insertion(inst, target, nodes);
    let [d, p] = target.load;
    let imbalance = (d + add[0]).abs_diff(p + add[1]) as f64 - d.abs_diff(p) as f64;
    let other = state.owner[partner(inst, nodes[0])];
    let split = nodes.len() == 1 && other != usize::MAX && other != group;
    (
        distance as f64
            + unit * (0.25 * imbalance / inst.capacity() as f64 + if split { 0.5 } else { 0.0 }),
        at,
    )
}

fn apply(inst: &Instance, state: &mut State, group: usize, nodes: &[usize], at: usize, score: f64) {
    let target = &mut state.groups[group];
    let add = demands(inst, nodes);
    target.load[0] += add[0];
    target.load[1] += add[1];
    target.nodes.splice(at..at, nodes.iter().copied());
    target.insertions = Rc::default();
    for &node in nodes {
        state.owner[node] = group;
    }
    state.score += score;
}

fn refresh(inst: &Instance, state: &mut State) {
    for group in &mut state.groups {
        if let Some(&node) = group.nodes.iter().min_by_key(|&&candidate| {
            (
                group
                    .nodes
                    .iter()
                    .map(|&other| i128::from(inst.dist(candidate, other)))
                    .sum::<i128>(),
                site(inst, candidate),
            )
        }) {
            group.center = site(inst, node);
        }
    }
}

fn rank_states(a: &State, b: &State) -> std::cmp::Ordering {
    a.score
        .total_cmp(&b.score)
        .then_with(|| a.partition().cmp(&b.partition()))
}

fn retain(layer: &mut Vec<State>, state: State) {
    let at = layer.partition_point(|other| rank_states(other, &state).is_lt());
    if at >= WIDTH {
        return;
    }
    if layer
        .get(at)
        .is_some_and(|other| rank_states(other, &state).is_eq())
    {
        return;
    }
    layer.insert(at, state);
    if layer.len() > WIDTH {
        layer.pop();
    }
}

fn choices(
    inst: &Instance,
    state: &State,
    nodes: &[usize],
    add: [i64; 2],
    unit: f64,
) -> Vec<(f64, usize, usize)> {
    let mut near: Vec<_> = state
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| (inst.dist(nodes[0], g.center), i))
        .collect();
    near.sort_unstable();
    let mut candidates = near
        .iter()
        .take(NEAR)
        .filter(|&&(_, g)| fits(state.groups[g].load, add, inst.capacity()))
        .collect::<Vec<_>>();
    // Widen once when the nearby centers are all at capacity for this job.
    if candidates.is_empty() {
        candidates.extend(
            near.iter()
                .skip(NEAR)
                .filter(|&&(_, g)| fits(state.groups[g].load, add, inst.capacity()))
                .take(NEAR),
        );
    }
    let mut scores: Vec<_> = candidates
        .into_iter()
        .map(|&(_, group)| {
            let (score, at) = placement(inst, state, group, nodes, add, unit);
            (score, group, at)
        })
        .collect();
    scores.sort_by(|a, b| a.0.total_cmp(&b.0));
    scores
}

fn select(inst: &Instance, state: &State, jobs: &[Route], loads: &[[i64; 2]], unit: f64) -> usize {
    let capacity = inst.capacity();
    let mut minimum = usize::MAX;
    let mut scarce = Vec::new();
    for (i, (job, &load)) in jobs.iter().zip(loads).enumerate() {
        if state.owner[job[0]] != usize::MAX {
            continue;
        }
        let count = state
            .groups
            .iter()
            .filter(|g| fits(g.load, load, capacity))
            .take(minimum.saturating_add(1))
            .count();
        if count < minimum {
            minimum = count;
            scarce.clear();
        }
        if count == minimum {
            scarce.push(i);
        }
    }

    let mut best = None;
    for i in scarce {
        let job = &jobs[i];
        let load = loads[i];
        let regret = match minimum {
            0 => 0.0,
            1 => f64::INFINITY,
            _ => {
                let (mut first, mut second) = (f64::INFINITY, f64::INFINITY);
                let mut empty_cost = None;
                for (group, target) in state.groups.iter().enumerate() {
                    if !fits(target.load, load, capacity) {
                        continue;
                    }
                    let cost = if target.nodes.is_empty() {
                        *empty_cost
                            .get_or_insert_with(|| placement(inst, state, group, job, load, unit).0)
                    } else {
                        placement(inst, state, group, job, load, unit).0
                    };
                    if cost < first {
                        second = first;
                        first = cost;
                    } else if cost < second {
                        second = cost;
                    }
                }
                second - first
            }
        };
        let key = (regret, i128::from(load[0]) + i128::from(load[1]));
        if best.is_none_or(|(old, _)| key > old) {
            best = Some((key, i));
        }
    }
    best.expect("incomplete beam state").1
}

fn recount(inst: &Instance, state: &State, unit: f64) -> f64 {
    let mut score = 0.0;
    for group in &state.groups {
        let mut prev = 0;
        for &node in &group.nodes {
            score += inst.dist(prev, node) as f64;
            prev = node;
        }
        if prev != 0 {
            score += inst.dist(prev, 0) as f64;
        }
        score +=
            unit * 0.25 * group.load[0].abs_diff(group.load[1]) as f64 / inst.capacity() as f64;
    }
    if unit > 0.0 {
        for node in 1..=inst.n() {
            let partner = state.owner[node + inst.n()];
            if partner != usize::MAX
                && state.owner[node] != usize::MAX
                && partner != state.owner[node]
            {
                score += unit * 0.5;
            }
        }
    }
    score
}

fn repair(
    inst: &Instance,
    state: &State,
    job: &[usize],
    paired: bool,
    unit: f64,
    end: Option<Instant>,
) -> Option<State> {
    if state.repaired {
        return None;
    }
    let add = demands(inst, job);
    for (from, group) in state.groups.iter().enumerate() {
        for &node in &group.nodes {
            if expired(end) {
                return None;
            }
            if paired && node > inst.n() {
                continue;
            }
            let pair = [node, partner(inst, node)];
            let moved = &pair[..if paired { 2 } else { 1 }];
            let amount = demands(inst, moved);
            let reduced = [group.load[0] - amount[0], group.load[1] - amount[1]];
            if !fits(reduced, add, inst.capacity()) {
                continue;
            }
            for (to, target) in state.groups.iter().enumerate() {
                if to == from || !fits(target.load, amount, inst.capacity()) {
                    continue;
                }
                let mut next = state.clone();
                next.repaired = true;
                next.groups[from].nodes.retain(|id| !moved.contains(id));
                // Removing an interior segment can expose a forbidden boundary.
                next.groups[from].nodes.sort_unstable();
                next.groups[from].load = reduced;
                next.groups[from].insertions = Rc::default();
                let (_, pos) = insertion(inst, &next.groups[to].nodes, moved);
                apply(inst, &mut next, to, moved, pos, 0.0);
                let (_, pos) = insertion(inst, &next.groups[from].nodes, job);
                apply(inst, &mut next, from, job, pos, 0.0);
                next.score = recount(inst, &next, unit);
                return Some(next);
            }
        }
    }
    None
}

fn beam(
    inst: &Instance,
    jobs: &[Route],
    centers: &[usize],
    paired: bool,
    unit: f64,
    end: Option<Instant>,
    placements: &mut u64,
) -> Vec<State> {
    let loads: Vec<_> = jobs.iter().map(|job| demands(inst, job)).collect();
    let count: usize = jobs.iter().map(Vec::len).sum();
    let mut layers = vec![Vec::new(); count + 1];
    layers[0].push(State {
        groups: centers
            .iter()
            .map(|&center| Group {
                center,
                nodes: Vec::new(),
                load: [0; 2],
                insertions: Rc::default(),
            })
            .collect(),
        owner: vec![usize::MAX; 2 * inst.n() + 1],
        score: 0.0,
        repaired: false,
        refreshed: false,
    });
    let mut available = vec![false; 2 * inst.n() + 1];
    for &node in jobs.iter().flatten() {
        available[node] = true;
    }
    for depth in 0..count {
        for mut state in std::mem::take(&mut layers[depth]) {
            if expired(end) {
                return std::mem::take(&mut layers[count]);
            }
            if depth >= count / 2 && !state.refreshed {
                refresh(inst, &mut state);
                state.refreshed = true;
            }
            let i = select(inst, &state, jobs, &loads, unit);
            let job = &jobs[i];
            let options = choices(inst, &state, job, loads[i], unit);
            if options.is_empty() {
                if let Some(next) = repair(inst, &state, job, paired, unit, end) {
                    *placements += 1;
                    retain(&mut layers[depth + job.len()], next);
                }
            }
            for (score, group, at) in options {
                let mut next = state.clone();
                apply(inst, &mut next, group, job, at, score);
                *placements += 1;
                retain(&mut layers[depth + job.len()], next);
            }
            let other = partner(inst, job[0]);
            if !paired && available[other] && state.owner[other] == usize::MAX {
                let pair = [site(inst, job[0]), site(inst, job[0]) + inst.n()];
                for (score, group, at) in choices(inst, &state, &pair, demands(inst, &pair), unit) {
                    let mut next = state.clone();
                    apply(inst, &mut next, group, &pair, at, score);
                    *placements += 1;
                    retain(&mut layers[depth + 2], next);
                }
            }
        }
    }
    std::mem::take(&mut layers[count])
}

fn counts(inst: &Instance) -> Vec<usize> {
    let n = inst.n();
    if n == 0 {
        return Vec::new();
    }
    let q = i128::from(inst.capacity());
    let total = |range: std::ops::RangeInclusive<usize>| {
        range
            .map(|node| i128::from(inst.demand(node)))
            .sum::<i128>()
    };
    let lower = ((total(1..=n).max(total(n + 1..=2 * n)) + q - 1) / q).max(1) as usize;
    (lower..=lower.saturating_add(2).min(n)).collect()
}

pub fn build(
    inst: &Instance,
    paired: bool,
    distance_only: bool,
    end: Option<Instant>,
    placements: &mut u64,
) -> Vec<Vec<Route>> {
    let mut best = Vec::new();
    if expired(end) {
        return best;
    }
    let jobs: Vec<_> = if paired {
        (1..=inst.n()).map(|id| vec![id, id + inst.n()]).collect()
    } else {
        (1..=2 * inst.n()).map(|id| vec![id]).collect()
    };
    let unit = if distance_only { 0.0 } else { scale(inst) };
    let mut complete = Vec::new();
    for k in counts(inst).into_iter().rev() {
        for demand_first in [false, true] {
            if expired(end) {
                break;
            }
            complete.extend(beam(
                inst,
                &jobs,
                &seeds(inst, k, demand_first),
                paired,
                unit,
                end,
                placements,
            ));
        }
    }
    complete.sort_by(rank_states);
    for state in complete {
        let key = state.partition();
        if best.contains(&key) {
            continue;
        }
        best.push(key);
        if best.len() == 4 {
            break;
        }
    }
    best
}

pub fn region(
    inst: &Instance,
    tokens: &[usize],
    k: usize,
    centers: &[usize],
    end: Option<Instant>,
    placements: &mut u64,
) -> Option<Vec<Route>> {
    let valid = |node: &usize| (1..=2 * inst.n()).contains(node);
    if k == 0
        || k != centers.len()
        || tokens.is_empty()
        || !tokens.iter().chain(centers).all(valid)
        || expired(end)
    {
        return None;
    }
    let mut sorted = tokens.to_vec();
    sorted.sort_unstable();
    if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    let jobs: Vec<_> = sorted.into_iter().map(|id| vec![id]).collect();
    let centers: Vec<_> = centers.iter().map(|&node| site(inst, node)).collect();
    beam(inst, &jobs, &centers, false, 0.0, end, placements)
        .first()
        .map(State::partition)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Enumerate every feasible subset, then compute its minimum exact cover.
    // Requiring the lowest bit avoids enumerating permutations of groups.
    fn unrestricted(inst: &Instance, jobs: &[Route]) -> usize {
        let size = 1 << jobs.len();
        let mut feasible = vec![false; size];
        for (mask, fits) in feasible.iter_mut().enumerate().skip(1) {
            let mut load = [0i128; 2];
            for (i, route) in jobs.iter().enumerate() {
                if mask & (1 << i) == 0 {
                    continue;
                }
                for &node in route {
                    load[resource(inst, node)] += i128::from(inst.demand(node));
                }
            }
            *fits = load
                .iter()
                .all(|&amount| amount <= i128::from(inst.capacity()));
        }

        let mut best = vec![jobs.len(); size];
        best[0] = 0;
        for mask in 1..size {
            let first = mask & mask.wrapping_neg();
            let mut subset = mask;
            while subset > 0 {
                if subset & first != 0 && feasible[subset] {
                    best[mask] = best[mask].min(1 + best[mask ^ subset]);
                }
                subset = (subset - 1) & mask;
            }
        }
        best[size - 1]
    }

    // Independent labeled-group enumeration with native route validation.
    fn brute(inst: &Instance, jobs: &[Route], groups: &mut [Route]) -> bool {
        let Some((job, other)) = jobs.split_first() else {
            let routes: Vec<_> = groups
                .iter()
                .filter(|group| !group.is_empty())
                .cloned()
                .collect();
            return inst.evaluate(&routes).is_ok();
        };
        for g in 0..groups.len() {
            let old_len = groups[g].len();
            groups[g].extend(job);
            groups[g].sort_unstable();
            if inst.route_cost(&groups[g]).is_some() && brute(inst, other, groups) {
                return true;
            }
            groups[g].retain(|node| !job.contains(node));
            if old_len == 0 {
                break;
            }
        }
        false
    }

    #[test]
    fn packing_against_brute_force_on_one_thousand_instances() {
        let mut seed = 530u64;
        let mut draw = |max| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % max
        };
        let mut feasible_counts = [0; 2];
        let mut misses = [0; 2];
        let mut checked = 0;
        for _ in 0..1000 {
            let n = 1 + draw(5) as usize;
            let q = 1 + draw(12) as i64;
            let delivery = (0..n).map(|_| draw(q as u64 + 1) as i64).collect();
            let pickup = (0..n).map(|_| draw(q as u64 + 1) as i64).collect();
            let mut matrix = vec![vec![0; n + 1]; n + 1];
            for a in 0..=n {
                for b in 0..=a {
                    let arc = draw(40) as i64;
                    matrix[a][b] = arc;
                    matrix[b][a] = arc;
                }
            }
            let inst = Instance::new(q, delivery, pickup, matrix).unwrap();
            for paired in [false, true] {
                let arm = usize::from(paired);
                let jobs: Vec<_> = if paired {
                    (1..=n).map(|id| vec![id, id + n]).collect()
                } else {
                    (1..=2 * n).map(|id| vec![id]).collect()
                };
                let exact = unrestricted(&inst, &jobs);
                for k in counts(&inst) {
                    let oracle = brute(&inst, &jobs, &mut vec![Vec::new(); k]);
                    assert_eq!(exact <= k, oracle, "n={n} k={k} paired={paired}");
                    feasible_counts[arm] += usize::from(oracle);
                    let states = beam(
                        &inst,
                        &jobs,
                        &seeds(&inst, k, false),
                        paired,
                        scale(&inst),
                        None,
                        &mut 0,
                    );
                    misses[arm] += usize::from(oracle && states.is_empty());
                    for state in states {
                        let routes = state.partition();
                        assert!(oracle && routes.len() <= k);
                        inst.evaluate(&routes).unwrap();
                        if paired {
                            assert!((1..=n).all(|node| state.owner[node] == state.owner[node + n]));
                        }
                        checked += 1;
                    }
                }
            }
        }
        println!(
            "1000 cases, feasible count settings (split, paired)={feasible_counts:?}, beam misses={misses:?}, emitted covers checked={checked}"
        );
    }

    #[test]
    fn region_checks_tokens_deadline_and_center_ids() {
        let inst = Instance::new(5, vec![4, 0, 2], vec![0, 5, 2], vec![vec![0; 4]; 4]).unwrap();
        let tokens = [1, 3, 5, 6];
        let mut placements = 0;
        let output = region(&inst, &tokens, 2, &[1, 5], None, &mut placements).unwrap();
        let mut actual: Vec<_> = output.iter().flatten().copied().collect();
        actual.sort_unstable();
        assert_eq!(actual, tokens);
        assert!(output.iter().all(|r| inst.route_cost(r).is_some()));
        assert!(region(&inst, &[1, 1], 1, &[1], None, &mut placements).is_none());
        assert!(region(&inst, &[7], 1, &[1], None, &mut placements).is_none());
        assert!(region(&inst, &[1], 1, &[7], None, &mut placements).is_none());
        let before = placements;
        assert!(region(
            &inst,
            &tokens,
            2,
            &[1, 5],
            Some(Instant::now()),
            &mut placements
        )
        .is_none());
        assert_eq!(before, placements);
    }
}
