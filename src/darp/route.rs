use super::DarpProblem;

pub(super) const EPS: f64 = 1e-8;

/// Windows and load on the unchanged portions of a route let paired insertion
/// reject most positions without rebuilding and scheduling a candidate.
#[derive(Clone)]
pub(super) struct Route {
    pub nodes: Vec<usize>,
    pub cost: f64,
    pub earliest: Vec<f64>,
    pub latest: Vec<f64>,
    pub loads: Vec<usize>,
    pub prefix_ok: Vec<bool>,
    valid_load: bool,
}

impl Route {
    pub fn new(problem: &DarpProblem, nodes: Vec<usize>) -> Self {
        let count = nodes.len() + 2;
        let mut route = Self {
            nodes,
            cost: 0.0,
            earliest: vec![0.0; count],
            latest: vec![0.0; count],
            loads: vec![0; count],
            prefix_ok: vec![true; count],
            valid_load: true,
        };
        route.earliest[0] = problem.windows[0].0;
        route.latest[count - 1] = problem.windows[problem.end()].1;
        for pos in 1..count {
            let node = route.node(problem, pos);
            let previous = route.node(problem, pos - 1);
            let travel = problem.travel[previous][node];
            route.cost += travel;
            let earliest = problem.windows[node]
                .0
                .max(route.earliest[pos - 1] + problem.service[previous] + travel);
            route.earliest[pos] = earliest;
            route.prefix_ok[pos] = route.prefix_ok[pos - 1]
                && earliest.is_finite()
                && earliest <= problem.windows[node].1 + EPS;
            let load = route.loads[pos - 1];
            let next_load = match node {
                node if node == problem.end() => Some(load),
                node if node <= problem.requests => load.checked_add(problem.demands[node - 1]),
                _ => load.checked_sub(problem.demands[node - problem.requests - 1]),
            };
            route.loads[pos] = next_load.unwrap_or(usize::MAX);
            route.valid_load &= next_load.is_some() && route.loads[pos] <= problem.capacity;
        }
        route.valid_load &= route.loads[count - 1] == 0;
        for pos in (0..count - 1).rev() {
            let node = route.node(problem, pos);
            let next = route.node(problem, pos + 1);
            route.latest[pos] = problem.windows[node]
                .1
                .min(route.latest[pos + 1] - problem.service[node] - problem.travel[node][next]);
        }
        if route.nodes.is_empty() {
            route.cost = 0.0;
        }
        route
    }

    pub fn node(&self, problem: &DarpProblem, pos: usize) -> usize {
        match pos {
            0 => 0,
            pos if pos == self.nodes.len() + 1 => problem.end(),
            _ => self.nodes[pos - 1],
        }
    }

    pub fn requests(&self, problem: &DarpProblem) -> impl Iterator<Item = usize> + '_ {
        let count = problem.requests;
        self.nodes
            .iter()
            .copied()
            .filter(move |&node| node <= count)
            .map(|node| node - 1)
    }

    pub fn without(&self, problem: &DarpProblem, request: usize) -> Self {
        let pickup = problem.pickup(request);
        let delivery = problem.delivery(request);
        Self::new(
            problem,
            self.nodes
                .iter()
                .copied()
                .filter(|&node| node != pickup && node != delivery)
                .collect(),
        )
    }
}

/// The least feasible time vector solves lower-bound difference constraints.
/// Consecutive stops give forward edges, while the ride and duration bounds
/// give reverse edges. Relaxation from the window lower bounds checks every
/// constraint and detects an improving cycle after the simple-path bound.
pub(super) fn schedule(problem: &DarpProblem, route: &Route) -> Option<Vec<f64>> {
    if route.nodes.is_empty() {
        return Some(Vec::new());
    }
    let last = route.nodes.len() + 1;
    if !route.valid_load || !route.prefix_ok[last] || !route.cost.is_finite() {
        return None;
    }
    let mut pickups = vec![0; problem.requests];
    let mut rides = Vec::with_capacity(route.nodes.len() / 2);
    let mut delivery_from = vec![None; last + 1];
    for (offset, &node) in route.nodes.iter().enumerate() {
        let pos = offset + 1;
        if node <= problem.requests {
            pickups[node - 1] = pos;
        } else {
            let request = node - problem.requests - 1;
            let pickup = std::mem::take(&mut pickups[request]);
            if pickup == 0 {
                return None;
            }
            let pickup_node = problem.pickup(request);
            delivery_from[pos] = Some((pickup, pickup_node, problem.travel[pickup_node][node]));
            if problem.travel[pickup_node][node] > problem.max_ride[request] + EPS {
                return None;
            }
            if problem.max_ride[request].is_finite() {
                let lag = problem.service[problem.pickup(request)] + problem.max_ride[request];
                rides.push((pickup, pos, lag));
            }
        }
    }
    if pickups.iter().any(|&pos| pos != 0) {
        return None;
    }
    if problem.max_duration.is_finite() {
        rides.push((0, last, problem.max_duration));
    }

    let mut starts = route.earliest.clone();
    for _ in 0..=last {
        if starts[0] > problem.windows[0].1 + EPS {
            return None;
        }
        for pos in 1..=last {
            let previous = route.node(problem, pos - 1);
            let node = route.node(problem, pos);
            starts[pos] = starts[pos]
                .max(starts[pos - 1] + problem.service[previous] + problem.travel[previous][node]);
            if let Some((pickup, pickup_node, direct)) = delivery_from[pos] {
                starts[pos] =
                    starts[pos].max(starts[pickup] + problem.service[pickup_node] + direct);
            }
            if !starts[pos].is_finite() || starts[pos] > problem.windows[node].1 + EPS {
                return None;
            }
        }

        let mut changed = false;
        for &(from, to, lag) in &rides {
            let required = starts[to] - lag;
            if required > starts[from] + EPS {
                starts[from] = required;
                changed = true;
            }
        }
        if !changed {
            return Some(starts);
        }
    }
    None
}
