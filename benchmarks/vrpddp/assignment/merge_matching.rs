//! Candidate graphs and transactional rounds for the experimental initializer.
use super::{interleave, Instance, Route, Solution};
use std::{cmp::Reverse, fmt::Write, time::Instant};

const NEAREST: usize = 12;
const MEMORY: usize = 32 * 1024 * 1024;
const PROBES: usize = 50_000;
const NONE: usize = usize::MAX;
type Stop = &'static str;
type Candidate = (i64, i64, usize, usize);

#[derive(Debug)]
struct Edge {
    a: usize,
    b: usize,
    weight: i64,
    route: Route,
}

impl Edge {
    fn other(&self, endpoint: usize) -> usize {
        if endpoint == self.a {
            self.b
        } else {
            self.a
        }
    }
}

fn check(end: Option<Instant>) -> Result<(), Stop> {
    if end.is_some_and(|stop| Instant::now() >= stop) {
        Err("deadline")
    } else {
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    static EXPIRE_STAGE: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

fn check_stage(end: Option<Instant>, _stage: &'static str) -> Result<(), Stop> {
    #[cfg(test)]
    if EXPIRE_STAGE.with(|stage| stage.get() == _stage) {
        return Err("deadline");
    }
    check(end)
}

fn prefer(edges: &[Edge], left: usize, right: usize) -> std::cmp::Ordering {
    let a = &edges[left];
    let b = &edges[right];
    (&a.route, a.a, a.b).cmp(&(&b.route, b.a, b.b))
}

fn greedy(n: usize, edges: &[Edge], end: Option<Instant>) -> Result<Vec<usize>, Stop> {
    let mut order: Vec<_> = (0..edges.len()).collect();
    order.sort_unstable_by(|&a, &b| {
        edges[b]
            .weight
            .cmp(&edges[a].weight)
            .then_with(|| prefer(edges, a, b))
    });
    let mut owner = vec![NONE; n];
    for id in order {
        check(end)?;
        let edge = &edges[id];
        if owner[edge.a] == NONE && owner[edge.b] == NONE {
            owner[edge.a] = id;
            owner[edge.b] = id;
        }
    }
    Ok(owner)
}

#[derive(Clone, Copy, Default)]
struct Exact {
    weight: i64,
    len: usize,
    ids: [usize; 7],
}

fn subset(
    mask: usize,
    links: &[Vec<(usize, usize)>],
    edges: &[Edge],
    memo: &mut [Option<Exact>],
    end: Option<Instant>,
) -> Result<Exact, Stop> {
    check(end)?;
    if let Some(saved) = memo[mask] {
        return Ok(saved);
    }
    let a = mask.trailing_zeros() as usize;
    let rest = mask ^ (1 << a);
    let mut best = subset(rest, links, edges, memo, end)?;
    for &(b, id) in &links[a] {
        if rest & (1 << b) == 0 {
            continue;
        }
        let mut trial = subset(rest ^ (1 << b), links, edges, memo, end)?;
        trial.weight += edges[id].weight;
        if trial.weight >= best.weight {
            trial.ids[trial.len] = id;
            trial.len += 1;
            trial.ids[..trial.len].sort_unstable_by(|&a, &b| prefer(edges, a, b));
            let order = trial.ids[..trial.len]
                .iter()
                .zip(&best.ids[..best.len])
                .map(|(&a, &b)| prefer(edges, a, b))
                .find(|order| !order.is_eq())
                .unwrap_or_else(|| trial.len.cmp(&best.len));
            if trial.weight > best.weight || order.is_lt() {
                best = trial;
            }
        }
    }
    memo[mask] = Some(best);
    Ok(best)
}

fn set(owner: &mut [usize], edges: &[Edge], id: usize, value: usize) {
    owner[edges[id].a] = value;
    owner[edges[id].b] = value;
}

fn improve_component(
    vertices: &[usize],
    incident: &[Vec<usize>],
    edges: &[Edge],
    owner: &mut [usize],
    probes: &mut usize,
    end: Option<Instant>,
) -> Result<(), Stop> {
    for _ in 0..2 {
        let mut changed = false;
        for &a in vertices {
            check(end)?;
            let old = owner[a];
            if old == NONE || edges[old].a != a {
                continue;
            }
            let b = edges[old].b;
            let mut best = (0, NONE, NONE, NONE);
            let mut consider = |gain: i64, left: usize, right: usize, extra: usize| {
                let canonical = if right != NONE && prefer(edges, right, left).is_lt() {
                    (right, left)
                } else {
                    (left, right)
                };
                if gain > best.0
                    || (gain > 0
                        && gain == best.0
                        && prefer(edges, canonical.0, best.1)
                            .then_with(|| match (canonical.1, best.2) {
                                (NONE, _) | (_, NONE) => best.2.cmp(&canonical.1),
                                (left, right) => prefer(edges, left, right),
                            })
                            .is_lt())
                {
                    best = (gain, canonical.0, canonical.1, extra);
                }
            };
            let mut probe = || -> Result<bool, Stop> {
                check(end)?;
                if *probes == PROBES {
                    return Ok(false);
                }
                *probes += 1;
                Ok(true)
            };
            'candidates: {
                for &left in &incident[a] {
                    if left == old {
                        continue;
                    }
                    if !probe()? {
                        break 'candidates;
                    }
                    let x = edges[left].other(a);
                    let extra = owner[x];
                    let base = edges[left].weight - edges[old].weight;
                    if extra == NONE {
                        consider(base, left, NONE, NONE);
                    }
                    for &right in &incident[b] {
                        if right == old {
                            continue;
                        }
                        if !probe()? {
                            break 'candidates;
                        }
                        let y = edges[right].other(b);
                        if x == y || owner[y] != extra {
                            continue;
                        }
                        // With two occupied external vertices, both must belong
                        // to the same removed edge.
                        let cost = if extra == NONE {
                            0
                        } else {
                            edges[extra].weight
                        };
                        consider(base + edges[right].weight - cost, left, right, extra);
                    }
                }
                for &right in &incident[b] {
                    if right == old {
                        continue;
                    }
                    if !probe()? {
                        break 'candidates;
                    }
                    if owner[edges[right].other(b)] == NONE {
                        consider(edges[right].weight - edges[old].weight, right, NONE, NONE);
                    }
                }
            }
            if best.0 > 0 {
                set(owner, edges, old, NONE);
                if best.3 != NONE {
                    set(owner, edges, best.3, NONE);
                }
                set(owner, edges, best.1, best.1);
                if best.2 != NONE {
                    set(owner, edges, best.2, best.2);
                }
                changed = true;
            }
            if *probes == PROBES {
                return Ok(());
            }
        }
        if !changed {
            break;
        }
    }
    Ok(())
}

fn weight(owner: &[usize], edges: &[Edge]) -> i64 {
    owner
        .iter()
        .enumerate()
        .filter_map(|(a, &id)| (id != NONE && edges[id].a == a).then(|| edges[id].weight))
        .sum()
}

fn matching(
    n: usize,
    edges: &[Edge],
    improve: bool,
    end: Option<Instant>,
) -> Result<(Vec<usize>, i64, usize), Stop> {
    check(end)?;
    let mut owner = greedy(n, edges, end)?;
    check_stage(end, "matching")?;
    check(end)?;
    let initial = weight(&owner, edges);
    let mut probes = 0;
    if !improve {
        return Ok((owner, initial, probes));
    }
    let mut incident = vec![Vec::new(); n];
    for (id, edge) in edges.iter().enumerate() {
        incident[edge.a].push(id);
        incident[edge.b].push(id);
    }
    for links in &mut incident {
        links.sort_unstable_by(|&a, &b| prefer(edges, a, b));
    }
    let mut visited = vec![false; n];
    let mut index = vec![0; n];
    for root in 0..n {
        check(end)?;
        if visited[root] || incident[root].is_empty() {
            continue;
        }
        let mut vertices = vec![root];
        visited[root] = true;
        let mut head = 0;
        while head < vertices.len() {
            check(end)?;
            let a = vertices[head];
            head += 1;
            for &id in &incident[a] {
                let b = edges[id].other(a);
                if !visited[b] {
                    visited[b] = true;
                    vertices.push(b);
                }
            }
        }
        vertices.sort_unstable();
        if vertices.len() <= 14 {
            for (i, &a) in vertices.iter().enumerate() {
                index[a] = i;
            }
            let links = vertices
                .iter()
                .map(|&a| {
                    incident[a]
                        .iter()
                        .map(|&id| (index[edges[id].other(a)], id))
                        .collect()
                })
                .collect::<Vec<_>>();
            let mut memo = vec![None; 1 << vertices.len()];
            memo[0] = Some(Exact::default());
            let all = memo.len() - 1;
            let exact = subset(all, &links, edges, &mut memo, end)?;
            for &a in &vertices {
                owner[a] = NONE;
            }
            for &id in &exact.ids[..exact.len] {
                set(&mut owner, edges, id, id);
            }
        } else {
            improve_component(&vertices, &incident, edges, &mut owner, &mut probes, end)?;
        }
    }
    Ok((owner, initial, probes))
}

#[derive(Default)]
struct Counts {
    pairs: usize,
    states: usize,
    rounds: usize,
    filtered: usize,
    eligible: usize,
    evaluated: usize,
    missed: usize,
    probes: usize,
    probe_capped_rounds: usize,
}

fn candidates(
    inst: &Instance,
    routes: &[Route],
    costs: &[i64],
    end: Option<Instant>,
    counts: &mut Counts,
) -> Result<Vec<Candidate>, Stop> {
    let loads: Vec<[i64; 2]> = routes
        .iter()
        .map(|route| {
            let mut load = [0; 2];
            for &id in route {
                load[usize::from(id > inst.n())] += inst.demand(id);
            }
            load
        })
        .collect();
    let mut nearby = vec![Vec::new(); routes.len()];
    let mut pairs = Vec::new();
    let mut eligible = 0;
    for (a, left) in routes.iter().enumerate() {
        for b in a + 1..routes.len() {
            check(end)?;
            if (0..2).any(|i| loads[a][i] > inst.capacity() - loads[b][i]) {
                counts.filtered += 1;
                continue;
            }
            eligible += 1;
            let mut distance = i64::MAX;
            for &x in left {
                check(end)?;
                for &y in &routes[b] {
                    distance = distance.min(inst.dist(x, y));
                }
            }
            let pair = (distance, costs[a] + costs[b], a, b);
            if routes.len() <= 24 {
                pairs.push(pair);
            } else {
                retain_near(&mut nearby[a], pair);
                retain_near(&mut nearby[b], pair);
            }
        }
    }
    pairs.extend(nearby.into_iter().flatten());
    pairs.sort_unstable_by_key(|&(d, _, a, b)| (d, a, b));
    pairs.dedup();
    counts.eligible += eligible;
    counts.missed += eligible - pairs.len();
    Ok(pairs)
}

fn retain_near(list: &mut Vec<Candidate>, pair: Candidate) {
    let i = list.partition_point(|saved| *saved < pair);
    if i < NEAREST {
        if list.len() == NEAREST {
            list.pop();
        }
        list.insert(i, pair);
    }
}

struct Limits {
    end: Option<Instant>,
    pair_cap: usize,
    state_cap: usize,
    trace: bool,
}

fn round(
    inst: &Instance,
    current: &Solution,
    arm: &str,
    limits: &Limits,
    counts: &mut Counts,
    history: &mut String,
) -> Result<Solution, Stop> {
    let routes = &current.routes;
    check(limits.end)?;
    // Includes per-path storage, both candidate arrays at peak, prepared
    // orientations, full-cover validation, adjacency, and small-component DP.
    let mut bytes = routes
        .len()
        .saturating_mul(4096)
        .saturating_add(inst.n().saturating_mul(256))
        .saturating_add((1 << 14) * std::mem::size_of::<Option<Exact>>())
        .saturating_add(history.capacity());
    if bytes > MEMORY {
        return Err("memory");
    }
    let costs = routes
        .iter()
        .map(|r| inst.route_cost(r).ok_or("invalid"))
        .collect::<Result<Vec<_>, _>>()?;
    let pairs = candidates(inst, routes, &costs, limits.end, counts)?;
    let retained_pairs = pairs.len();
    let mut orientations = Vec::with_capacity(routes.len());
    for route in routes {
        check(limits.end)?;
        orientations.push(interleave::orientations(inst, route));
    }
    let mut edges = Vec::new();
    for (_, old, a, b) in pairs {
        check(limits.end)?;
        let mut best: Option<(i64, Route)> = None;
        for left in &orientations[a] {
            for right in &orientations[b] {
                check(limits.end)?;
                if counts.pairs >= limits.pair_cap {
                    return Err("pairs");
                }
                let concat = arm == "e";
                let scratch = if concat {
                    left.len().saturating_add(right.len()).saturating_mul(64)
                } else {
                    interleave::scratch_bytes(left.len(), right.len()).ok_or("memory")?
                };
                if scratch.saturating_add(bytes) > MEMORY {
                    return Err("memory");
                }
                counts.pairs += 1;
                if let Some(priced) = interleave::price(
                    inst,
                    left,
                    right,
                    concat,
                    &mut counts.states,
                    limits.state_cap,
                    limits.end,
                )? {
                    if best.as_ref().is_none_or(|saved| &priced < saved) {
                        best = Some(priced);
                    }
                }
            }
        }
        counts.evaluated += 1;
        if let Some((cost, route)) = best.filter(|(cost, _)| *cost < old) {
            bytes = bytes.saturating_add(256 + route.capacity() * std::mem::size_of::<usize>());
            if bytes > MEMORY {
                return Err("memory");
            }
            edges.push(Edge {
                a,
                b,
                weight: old - cost,
                route,
            });
        }
    }
    if edges.is_empty() {
        check(limits.end)?;
        if limits.trace && retained_pairs > 0 {
            let additional = 1024 + 48 * inst.n();
            if bytes
                .saturating_add(history.len())
                .saturating_add(additional)
                > MEMORY
            {
                return Err("memory");
            }
            history
                .try_reserve_exact(additional)
                .map_err(|_| "memory")?;
            let old_len = history.len();
            if counts.rounds > 0 {
                history.push(',');
            }
            write!(history, "{{\"before\":{routes:?},\"greedy_weight\":0,\"improved_weight\":0,\"edges\":[],\"committed\":false}}").unwrap();
            if let Err(stop) = check(limits.end) {
                history.truncate(old_len);
                return Err(stop);
            }
        }
        return Err("no_positive");
    }
    let (owner, greedy_weight, probes) = matching(routes.len(), &edges, arm != "g", limits.end)?;
    counts.probes += probes;
    counts.probe_capped_rounds += usize::from(probes == PROBES);
    let gain = weight(&owner, &edges);
    let mut next = Vec::with_capacity(routes.len());
    for (i, route) in routes.iter().enumerate() {
        check(limits.end)?;
        let id = owner[i];
        if id == NONE {
            next.push(route.clone());
        } else if edges[id].a == i {
            let edge = &edges[id];
            if owner[edge.b] != id
                || inst.route_cost(&edge.route) != Some(costs[i] + costs[edge.b] - edge.weight)
            {
                return Err("invalid");
            }
            next.push(edge.route.clone());
        } else if edges[id].b != i || owner[edges[id].a] != id {
            return Err("invalid");
        }
    }
    next.sort_unstable();
    check_stage(limits.end, "commit")?;
    let solution = inst.evaluate(&next).map_err(|_| "invalid")?;
    if solution.cost != current.cost - gain || gain <= 0 {
        return Err("invalid");
    }
    check(limits.end)?;
    if limits.trace {
        let old_len = history.len();
        let additional = 1024
            + routes.iter().map(|r| 4 + 22 * r.len()).sum::<usize>()
            + edges
                .iter()
                .map(|edge| 120 + 22 * edge.route.len())
                .sum::<usize>();
        if bytes
            .saturating_add(history.len())
            .saturating_add(additional)
            > MEMORY
        {
            return Err("memory");
        }
        history
            .try_reserve_exact(additional)
            .map_err(|_| "memory")?;
        if counts.rounds > 0 {
            history.push(',');
        }
        write!(history, "{{\"before\":{routes:?},\"greedy_weight\":{greedy_weight},\"improved_weight\":{gain},\"edges\":[").unwrap();
        for (id, edge) in edges.iter().enumerate() {
            if let Err(stop) = check(limits.end) {
                history.truncate(old_len);
                return Err(stop);
            }
            if id > 0 {
                history.push(',');
            }
            let Edge {
                a,
                b,
                weight,
                route,
            } = edge;
            let selected = owner[*a] == id;
            write!(history, "{{\"a\":{a},\"b\":{b},\"weight\":{weight},\"route\":{route:?},\"selected\":{selected}}}").unwrap();
        }
        history.push_str("]}");
        if let Err(stop) = check(limits.end) {
            history.truncate(old_len);
            return Err(stop);
        }
    }
    Ok(solution)
}

pub(super) fn construct(
    inst: &Instance,
    arm: &str,
    end: Option<Instant>,
    pair_cap: usize,
    state_cap: usize,
    trace: bool,
) -> (Solution, String) {
    let limits = Limits {
        end,
        pair_cap: pair_cap.min(250_000),
        state_cap: state_cap.min(8_000_000),
        trace,
    };
    let mut current = inst.fallback();
    let mut counts = Counts::default();
    let mut history = String::from("[");
    let stop = loop {
        if current.routes.len() <= 1 {
            break "one_path";
        }
        if counts.rounds == 16 {
            break "rounds";
        }
        match round(inst, &current, arm, &limits, &mut counts, &mut history) {
            Ok(next) => {
                current = next;
                counts.rounds += 1;
            }
            Err(stop) => break stop,
        }
    };
    write!(history, "],\"stop\":\"{stop}\",\"pairs\":{},\"states\":{},\"completed_rounds\":{},\"filtered\":{},\"eligible\":{},\"evaluated\":{},\"missed\":{},\"probes\":{},\"probe_capped_rounds\":{}}}",
        counts.pairs, counts.states, counts.rounds, counts.filtered, counts.eligible,
        counts.evaluated, counts.missed, counts.probes, counts.probe_capped_rounds).unwrap();
    history.insert_str(0, "{\"rounds\":");
    (current, history)
}

fn draw(seed: &mut u64, bound: usize) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    ((*seed >> 32) % bound as u64) as usize
}

fn synthetic(case: usize, large: bool) -> (usize, Vec<Edge>) {
    let mut seed = case as u64 + 530;
    let n = if large {
        15 + draw(&mut seed, 38)
    } else {
        1 + draw(&mut seed, 10)
    };
    let density = 2 + case % 8;
    let mut edges = Vec::new();
    for a in 0..n {
        for b in a + 1..n {
            if draw(&mut seed, density) == 0 || (large && b == a + 1) {
                edges.push(Edge {
                    a,
                    b,
                    weight: 1 + draw(&mut seed, 3 + case % 97) as i64,
                    route: vec![],
                });
            }
        }
    }
    (n, edges)
}

pub(super) fn probe(input: &str) {
    if input.trim() == "synthetic" {
        for case in 0..256 {
            let (n, edges) = synthetic(case, true);
            let (owner, initial, probes) = matching(n, &edges, true, None).unwrap();
            let gain = weight(&owner, &edges);
            let graph: Vec<_> = edges
                .iter()
                .map(|edge| [edge.a as i64, edge.b as i64, edge.weight])
                .collect();
            println!("{{\"case\":{case},\"n\":{n},\"edges\":{graph:?},\"greedy_weight\":{initial},\"improved_weight\":{gain},\"probes\":{probes}}}");
        }
        return;
    }
    let result = (|| {
        let mut tokens = input.split_whitespace();
        let mut number = || tokens.next()?.parse::<usize>().ok();
        let n = number()?;
        let improve = number()?;
        let m = number()?;
        if n > 2048 || m > 25_000 || improve > 1 {
            return None;
        }
        let mut edges = Vec::with_capacity(m);
        let mut total_services = 0usize;
        for _ in 0..m {
            let a = number()?;
            let b = number()?;
            let weight = i64::try_from(number()?).ok()?;
            let len = number()?;
            total_services = total_services.checked_add(len)?;
            if a >= b
                || b >= n
                || weight <= 0
                || weight > i64::MAX / n as i64
                || total_services > 1_000_000
            {
                return None;
            }
            let route = (0..len).map(|_| number()).collect::<Option<Vec<_>>>()?;
            edges.push(Edge {
                a,
                b,
                weight,
                route,
            });
        }
        if tokens.next().is_some() {
            return None;
        }
        let (owner, greedy_weight, probes) = matching(n, &edges, improve != 0, None).ok()?;
        let improved_weight = weight(&owner, &edges);
        let selected: Vec<_> = owner
            .iter()
            .enumerate()
            .filter_map(|(a, &id)| (id != NONE && edges[id].a == a).then_some(id))
            .collect();
        Some(format!("{{\"greedy_weight\":{greedy_weight},\"improved_weight\":{improved_weight},\"selected\":{selected:?},\"probes\":{probes}}}"))
    })();
    println!(
        "{}",
        result
            .as_deref()
            .unwrap_or("{\"error\":\"malformed matching graph\"}")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute(edges: &[Edge], i: usize, used: usize) -> i64 {
        if i == edges.len() {
            return 0;
        }
        let edge = &edges[i];
        let mask = (1 << edge.a) | (1 << edge.b);
        let skip = brute(edges, i + 1, used);
        if mask & used != 0 {
            skip
        } else {
            skip.max(edge.weight + brute(edges, i + 1, used | mask))
        }
    }

    fn verify_matching(n: usize, edges: &[Edge], owner: &[usize]) -> i64 {
        let mut occupied = vec![false; n];
        let mut gain = 0;
        for (i, edge) in edges.iter().enumerate() {
            if owner[edge.a] == i {
                assert_eq!(owner[edge.b], i);
                assert!(!occupied[edge.a] && !occupied[edge.b]);
                occupied[edge.a] = true;
                occupied[edge.b] = true;
                gain += edge.weight;
            }
        }
        for (i, &id) in owner.iter().enumerate() {
            assert_eq!(id != NONE, occupied[i]);
        }
        gain
    }

    #[test]
    fn exact_small_graphs_against_exhaustive_edge_sets() {
        for case in 0..1024 {
            let (n, edges) = synthetic(case, false);
            let (owner, greedy, _) = matching(n, &edges, true, None).unwrap();
            let gain = verify_matching(n, &edges, &owner);
            assert_eq!(gain, brute(&edges, 0, 0), "graph {case}");
            assert!(gain >= greedy);
        }
    }

    #[test]
    fn larger_graphs_improve_deterministically() {
        let mut strict = 0;
        for case in 0..256 {
            let (n, edges) = synthetic(case, true);
            let result = matching(n, &edges, true, None).unwrap();
            assert_eq!(result, matching(n, &edges, true, None).unwrap());
            let (owner, greedy, probes) = result;
            let gain = verify_matching(n, &edges, &owner);
            assert!(gain >= greedy);
            assert!(probes <= PROBES);
            strict += usize::from(gain > greedy);
        }
        assert!(strict > 0);
    }

    fn service_cost(inst: &Instance, route: &[usize]) -> i64 {
        let mut load: i64 = route
            .iter()
            .filter(|&&id| id <= inst.n())
            .map(|&id| inst.demand(id))
            .sum();
        let mut cost = 0;
        let mut previous = 0;
        assert!(load <= inst.capacity());
        for &id in route {
            assert!(id > 0 && id <= 2 * inst.n());
            assert!(id > inst.n() || previous != id + inst.n());
            load += if id <= inst.n() {
                -inst.demand(id)
            } else {
                inst.demand(id)
            };
            assert!((0..=inst.capacity()).contains(&load));
            cost += inst.dist(previous, id);
            previous = id;
        }
        cost + inst.dist(previous, 0)
    }

    fn cover_cost(inst: &Instance, routes: &[Route]) -> i64 {
        let mut ids: Vec<_> = routes.iter().flatten().copied().collect();
        ids.sort_unstable();
        assert!(ids.into_iter().eq(1..=2 * inst.n()));
        routes.iter().map(|r| service_cost(inst, r)).sum()
    }

    #[test]
    fn incomplete_rounds_do_not_publish() {
        let matrix = vec![
            vec![0, 10, 10, 10],
            vec![10, 0, 1, 1],
            vec![10, 1, 0, 1],
            vec![10, 1, 1, 0],
        ];
        let inst = Instance::new(9, vec![1; 3], vec![1; 3], matrix).unwrap();
        for stage in ["matching", "commit"] {
            EXPIRE_STAGE.with(|value| value.set(stage));
            let (cover, trace) = construct(&inst, "m", None, 250_000, 8_000_000, true);
            EXPIRE_STAGE.with(|value| value.set(""));
            assert_eq!(cover, inst.fallback(), "{stage}");
            assert!(trace.contains("\"rounds\":[]"));
            assert!(trace.contains("\"stop\":\"deadline\""));
        }
        for (pairs, states, stop) in [(1, 8_000_000, "pairs"), (250_000, 1, "states")] {
            let (cover, trace) = construct(&inst, "m", None, pairs, states, true);
            assert_eq!(cover, inst.fallback());
            assert!(trace.contains("\"rounds\":[]"));
            assert!(trace.contains(&format!("\"stop\":\"{stop}\"")));
        }
    }

    #[test]
    fn complete_constructions_rebuild_every_round_and_relabel_witnesses() {
        for case in 0..512 {
            let mut seed = 776 + case;
            let n = 2 + draw(&mut seed, 9);
            let delivery: Vec<_> = (0..n).map(|_| draw(&mut seed, 8) as i64).collect();
            let pickup: Vec<_> = (0..n).map(|_| draw(&mut seed, 8) as i64).collect();
            let mut matrix = vec![vec![0; n + 1]; n + 1];
            for a in 0..=n {
                for b in a..=n {
                    let dist = draw(&mut seed, 30) as i64;
                    matrix[a][b] = dist;
                    matrix[b][a] = dist;
                }
            }
            let relabel = |id| if id <= n { n + 1 - id } else { 3 * n + 1 - id };
            let mut swapped = vec![vec![0; n + 1]; n + 1];
            for a in 0..=n {
                for b in 0..=n {
                    let map = |id| if id == 0 { 0 } else { relabel(id) };
                    swapped[map(a)][map(b)] = matrix[a][b];
                }
            }
            let remapped = Instance::new(
                15,
                delivery.iter().rev().copied().collect(),
                pickup.iter().rev().copied().collect(),
                swapped,
            )
            .unwrap();
            let inst = Instance::new(15, delivery, pickup, matrix).unwrap();
            let arm = ["m", "g", "e"][case as usize % 3];
            let limits = Limits {
                end: None,
                pair_cap: 250_000,
                state_cap: 8_000_000,
                trace: false,
            };
            let mut current = inst.fallback();
            let mut counts = Counts::default();
            while current.routes.len() > 1 {
                let next = match round(
                    &inst,
                    &current,
                    arm,
                    &limits,
                    &mut counts,
                    &mut String::new(),
                ) {
                    Ok(next) => next,
                    Err("no_positive") => break,
                    Err(stop) => panic!("{stop} on case {case}"),
                };
                assert!(next.cost < current.cost);
                assert_eq!(next.cost, cover_cost(&inst, &next.routes));
                let mapped: Vec<Route> = next
                    .routes
                    .iter()
                    .rev()
                    .map(|r| r.iter().copied().map(relabel).collect())
                    .collect();
                assert_eq!(next.cost, cover_cost(&remapped, &mapped));
                current = next;
                counts.rounds += 1;
            }
            let (actual, _) = construct(&inst, arm, None, 250_000, 8_000_000, true);
            assert_eq!(current, actual);
            let (expired, trace) =
                construct(&inst, arm, Some(Instant::now()), 250_000, 8_000_000, true);
            assert_eq!(expired, inst.fallback());
            assert!(trace.contains("\"stop\":\"deadline\""));
            let (capped, trace) = construct(&inst, arm, None, 1, 8_000_000, true);
            if trace.contains("\"stop\":\"pairs\"") {
                assert_eq!(cover_cost(&inst, &capped.routes), capped.cost);
            }
        }
    }
}
