use std::time::Instant;

use super::route::{Route, ScheduleScratch, EPS};
use super::{DarpProblem, DarpStats};

const MAX_GROUP: usize = 4;
const MAX_STOPS: usize = 2 * MAX_GROUP;

struct Fragment {
    requests: Vec<usize>,
    nodes: Vec<usize>,
    load: usize,
    earliest_finish: f64,
    latest_start: f64,
    duration: f64,
}

impl Fragment {
    fn start(&self) -> usize {
        self.nodes[0]
    }

    fn end(&self) -> usize {
        self.nodes[self.nodes.len() - 1]
    }

    fn finish_after(&self, start: f64) -> f64 {
        self.earliest_finish.max(start + self.duration)
    }
}

fn expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|time| Instant::now() >= time)
}

fn window_center((lower, upper): (f64, f64)) -> f64 {
    if upper.is_finite() {
        lower * 0.5 + upper * 0.5
    } else {
        lower
    }
}

/// A closed fragment's finish as a function of its arrival time is
/// max(earliest_finish, arrival + duration). Its latest permissible arrival
/// follows from the longest paths out of the first stop. The difference
/// constraints include pairing lags, while depot constraints are deferred
/// until the fragment is placed on a complete route.
fn profile(
    problem: &DarpProblem,
    nodes: &[usize],
    requests: &[usize],
    load: usize,
) -> Option<Fragment> {
    let size = nodes.len();
    let mut earliest = [0.0; MAX_STOPS];
    let mut offsets = [f64::NEG_INFINITY; MAX_STOPS];
    offsets[0] = 0.0;
    let mut arcs = [0.0; MAX_STOPS];
    let mut pairings = [(0, 0.0, 0.0); MAX_GROUP];
    for (pos, &node) in nodes.iter().enumerate() {
        earliest[pos] = problem.windows[node].0;
        if pos > 0 {
            let previous = nodes[pos - 1];
            arcs[pos] = problem.service[previous] + problem.travel[previous][node];
        }
        if pos >= requests.len() {
            let request = node - problem.requests - 1;
            let pickup = problem.pickup(request);
            let index = nodes[..requests.len()]
                .iter()
                .position(|&stop| stop == pickup)?;
            let service = problem.service[pickup];
            pairings[pos - requests.len()] = (
                index,
                service + problem.travel[pickup][node],
                service + problem.max_ride[request],
            );
        }
    }

    for _ in 0..size {
        for pos in 1..size {
            earliest[pos] = earliest[pos].max(earliest[pos - 1] + arcs[pos]);
            offsets[pos] = offsets[pos].max(offsets[pos - 1] + arcs[pos]);
            if pos >= requests.len() {
                let (pickup, direct, _) = pairings[pos - requests.len()];
                earliest[pos] = earliest[pos].max(earliest[pickup] + direct);
                offsets[pos] = offsets[pos].max(offsets[pickup] + direct);
            }
        }

        if nodes.iter().enumerate().any(|(pos, &node)| {
            !earliest[pos].is_finite() || earliest[pos] > problem.windows[node].1 + EPS
        }) {
            return None;
        }

        let mut changed = false;
        for (index, &(pickup, _, maximum)) in pairings[..requests.len()].iter().enumerate() {
            let delivery = index + requests.len();
            let earliest_pickup = earliest[delivery] - maximum;
            let pickup_offset = offsets[delivery] - maximum;
            if earliest_pickup > earliest[pickup] + EPS {
                earliest[pickup] = earliest_pickup;
                changed = true;
            }
            if pickup_offset > offsets[pickup] + EPS {
                offsets[pickup] = pickup_offset;
                changed = true;
            }
        }

        if !changed {
            let latest_start = nodes
                .iter()
                .enumerate()
                .map(|(pos, &node)| problem.windows[node].1 - offsets[pos])
                .fold(f64::INFINITY, f64::min);
            return Some(Fragment {
                requests: requests.to_vec(),
                nodes: nodes.to_vec(),
                load,
                earliest_finish: earliest[size - 1],
                latest_start,
                duration: offsets[size - 1],
            });
        }
    }

    None
}

fn permute(nodes: &mut [usize], index: usize, evaluate: &mut impl FnMut(&[usize])) {
    if index == nodes.len() {
        evaluate(nodes);
        return;
    }
    for next in index..nodes.len() {
        nodes.swap(index, next);
        permute(nodes, index + 1, evaluate);
        nodes.swap(index, next);
    }
}

fn merge(
    problem: &DarpProblem,
    left: &Fragment,
    right: &Fragment,
    flexibility: f64,
    deadline: Option<Instant>,
) -> Option<Fragment> {
    let load = left.load.checked_add(right.load)?;
    if load > problem.capacity || left.requests.len() + right.requests.len() > MAX_GROUP {
        return None;
    }
    let requests: Vec<_> = left
        .requests
        .iter()
        .chain(&right.requests)
        .copied()
        .collect();
    let mut pickups: Vec<_> = requests
        .iter()
        .map(|&request| problem.pickup(request))
        .collect();
    let mut deliveries: Vec<_> = requests
        .iter()
        .map(|&request| problem.delivery(request))
        .collect();
    let mut best_score = f64::INFINITY;
    let mut best = None;
    let mut nodes = [0; MAX_STOPS];
    let count = requests.len();
    permute(&mut pickups, 0, &mut |pickup_order| {
        if expired(deadline) {
            return;
        }
        nodes[..count].copy_from_slice(pickup_order);
        permute(&mut deliveries, 0, &mut |delivery_order| {
            nodes[count..2 * count].copy_from_slice(delivery_order);
            let nodes = &nodes[..2 * count];
            let Some(candidate) = profile(problem, nodes, &requests, load) else {
                return;
            };
            let travel: f64 = nodes
                .windows(2)
                .map(|arc| problem.travel[arc[0]][arc[1]])
                .sum();
            let slack = (candidate.latest_start - candidate.earliest_finish + candidate.duration)
                .clamp(0.0, 1e6);
            let score = travel + 0.25 * candidate.duration - flexibility * slack;
            if score < best_score {
                best_score = score;
                best = Some(candidate);
            }
        });
    });
    best
}

fn random_unit(seed: u64, a: usize, b: usize) -> f64 {
    let mut value = seed
        .wrapping_add((a as u64).wrapping_mul(0x9e3779b97f4a7c15))
        .wrapping_add((b as u64).wrapping_mul(0xbf58476d1ce4e5b9));
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((value ^ (value >> 31)) >> 11) as f64 * (1.0 / (1_u64 << 53) as f64)
}

fn group(
    problem: &DarpProblem,
    stats: &mut DarpStats,
    attempt: usize,
    seed: u64,
    deadline: Option<Instant>,
) -> Option<Vec<Fragment>> {
    let n = problem.requests;
    let mut fragments = Vec::with_capacity(n);
    for request in 0..n {
        let nodes = [problem.pickup(request), problem.delivery(request)];
        fragments.push(Some(profile(
            problem,
            &nodes,
            &[request],
            problem.demands[request],
        )?));
    }
    if attempt == 1 || (problem.capacity <= 1 && !problem.demands.contains(&0)) {
        return Some(fragments.into_iter().flatten().collect());
    }

    let time_weights = [0.65, 0.05, 1.1, 0.3, 1.6, 0.45, 0.8, 0.2];
    let flexibility_weights = [0.65, 0.3, 1.0, 0.25, 1.5, 0.5, 2.0, 0.1];
    let time_weight = time_weights[attempt % time_weights.len()];
    let flexibility = flexibility_weights[attempt % flexibility_weights.len()];
    let jitter_strength = (attempt / time_weights.len() + 1) as f64 * 0.2;
    let compare = |left: &(f64, usize, usize), right: &(f64, usize, usize)| {
        left.0
            .total_cmp(&right.0)
            .then_with(|| (left.1, left.2).cmp(&(right.1, right.2)))
    };
    let mut affinity = Vec::new();
    for request in 0..n {
        if expired(deadline) {
            return None;
        }
        let mut neighbors = Vec::new();
        for other in (0..n).filter(|&other| other != request) {
            let (a, b) = (request.min(other), request.max(other));
            let pa = problem.pickup(a);
            let da = problem.delivery(a);
            let pb = problem.pickup(b);
            let db = problem.delivery(b);
            let geography = (problem.travel[pa][pb]
                + problem.travel[pb][pa]
                + problem.travel[da][db]
                + problem.travel[db][da])
                * 0.5;
            let scale = problem.travel[pa][da]
                + problem.travel[pb][db]
                + problem.service[pa]
                + problem.service[pb];
            let time = (window_center(problem.windows[pa]) - window_center(problem.windows[pb]))
                .abs()
                + (window_center(problem.windows[da]) - window_center(problem.windows[db])).abs();
            if geography > scale || time > 2.0 * (scale + geography) {
                continue;
            }
            let jitter = if attempt == 0 {
                1.0
            } else {
                1.0 + jitter_strength * (2.0 * random_unit(seed, a, b) - 1.0)
            };
            neighbors.push(((geography + time_weight * time) * jitter, a, b));
        }
        if neighbors.len() > 12 {
            neighbors.select_nth_unstable_by(12, compare);
            neighbors.truncate(12);
        }
        affinity.extend(neighbors);
    }
    affinity.sort_unstable_by(compare);
    affinity.dedup_by_key(|entry| (entry.1, entry.2));

    let mut owners: Vec<_> = (0..n).collect();
    for (_, a, b) in affinity {
        if expired(deadline) {
            return None;
        }
        let (a, b) = (owners[a], owners[b]);
        if a == b {
            continue;
        }
        let left = fragments[a].as_ref().unwrap();
        let right = fragments[b].as_ref().unwrap();
        if let Some(fragment) = merge(problem, left, right, flexibility, deadline) {
            for &request in &fragment.requests {
                owners[request] = a;
            }
            fragments[a] = Some(fragment);
            fragments[b] = None;
            stats.fragment_merges += 1;
        }
    }
    Some(fragments.into_iter().flatten().collect())
}

fn augment(
    left: usize,
    graph: &[Vec<usize>],
    seen: &mut [bool],
    predecessor: &mut [Option<usize>],
    stack: &mut Vec<(usize, usize)>,
    deadline: Option<Instant>,
) -> bool {
    stack.clear();
    stack.push((left, 0));
    while let Some((left, index)) = stack.last_mut() {
        if *index % 64 == 0 && expired(deadline) {
            return false;
        }
        let Some(&right) = graph[*left].get(*index) else {
            stack.pop();
            continue;
        };
        *index += 1;
        if std::mem::replace(&mut seen[right], true) {
            continue;
        }
        if let Some(other) = predecessor[right] {
            stack.push((other, 0));
        } else {
            // Flip the alternating path. Each cursor is one past the
            // edge used by that frame.
            for &(left, index) in stack.iter().rev() {
                predecessor[graph[left][index - 1]] = Some(left);
            }
            return true;
        }
    }
    false
}

pub(super) fn construct(
    problem: &DarpProblem,
    stats: &mut DarpStats,
    attempt: usize,
    seed: u64,
    deadline: Option<Instant>,
) -> Option<Vec<Vec<usize>>> {
    if expired(deadline) {
        return None;
    }
    stats.fragment_attempts += 1;
    let mut fragments = group(problem, stats, attempt, seed, deadline)?;
    // The time order makes the graph acyclic, so a matching gives a
    // path cover without having to remove subtours.
    fragments.sort_by(|a, b| {
        window_center(problem.windows[a.start()])
            .total_cmp(&window_center(problem.windows[b.start()]))
    });

    let n = fragments.len();
    let mut graph = vec![Vec::new(); n];
    for (left, a) in fragments.iter().enumerate() {
        if expired(deadline) {
            return None;
        }
        let mut successors = Vec::new();
        for (right, b) in fragments.iter().enumerate().skip(left + 1) {
            let bridge = problem.travel[a.end()][b.start()];
            let arrival = a.earliest_finish + problem.service[a.end()] + bridge;
            if !arrival.is_finite() || arrival > b.latest_start + EPS {
                continue;
            }
            let touching = bridge + problem.service[a.end()];
            let time = (b.finish_after(arrival) - b.earliest_finish).max(0.0);
            let saving =
                problem.travel[a.end()][problem.end()] + problem.travel[0][b.start()] - bridge;
            let jitter = if attempt == 0 {
                0.0
            } else {
                random_unit(seed, left, right)
            };
            let score = -saving + 1.5 * time + jitter * (touching + 1.0);
            successors.push((score, right));
        }
        successors.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        graph[left] = successors.into_iter().map(|(_, index)| index).collect();
    }

    let mut order: Vec<_> = (0..n).collect();
    order.sort_unstable_by_key(|&index| (graph[index].len(), index));
    let mut seen = vec![false; n];
    let mut stack = Vec::new();
    let mut scratch = ScheduleScratch::default();
    for repair in 0..12 {
        let mut predecessor = vec![None; n];
        let mut links = 0;
        for &left in &order {
            if links >= n.saturating_sub(problem.vehicles) {
                break;
            }
            if expired(deadline) {
                return None;
            }
            seen.fill(false);
            if augment(
                left,
                &graph,
                &mut seen,
                &mut predecessor,
                &mut stack,
                deadline,
            ) {
                links += 1;
            }
        }
        stats.fragment_links += links;
        if n - links > problem.vehicles {
            return None;
        }

        let mut successor = vec![None; n];
        for (right, &left) in predecessor.iter().enumerate() {
            if let Some(left) = left {
                successor[left] = Some(right);
            }
        }

        let mut routes = Vec::new();
        let mut changed = false;
        for (start, incoming) in predecessor.iter().enumerate() {
            if expired(deadline) {
                return None;
            }
            if incoming.is_some() {
                continue;
            }
            let mut nodes = fragments[start].nodes.clone();
            let mut path = vec![start];
            let mut tail = start;
            while let Some(next) = successor[tail] {
                path.push(next);
                nodes.extend_from_slice(&fragments[next].nodes);
                tail = next;
            }
            let route = Route::new(problem, nodes);
            stats.route_checks += 1;
            if scratch.check(problem, &route) {
                routes.push(route.nodes);
            } else if path.len() > 1 {
                // A pairwise link can fail after accumulated delays or a
                // depot constraint. Remove one link and rebuild the cover.
                let edge = if repair % 2 == 0 { path.len() - 2 } else { 0 };
                graph[path[edge]].retain(|&right| right != path[edge + 1]);
                changed = true;
            } else {
                return None;
            }
        }
        if !changed {
            return Some(routes);
        }
    }
    None
}
