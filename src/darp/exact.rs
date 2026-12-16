use super::route::{Route, EPS};
use super::search::Search;

pub(super) const MAX_REQUESTS: usize = 5;
const MAX_NODES: usize = 90_000;

/// Enumerate alternative route partitions and stop orders over the selected
/// requests. Lower bounds use travel already committed and the earliest time
/// reachable on the current prefix. The exact scheduler checks closed routes.
pub(super) fn optimize(
    search: &mut Search<'_>,
    requests: &[usize],
    vehicles: usize,
    upper: f64,
) -> Option<Vec<Vec<usize>>> {
    if requests.is_empty() || requests.len() > MAX_REQUESTS || vehicles == 0 || search.expired() {
        return None;
    }
    let earliest = search.problem.windows[0].0;
    let mut state = Enumeration {
        search,
        requests,
        full: (1 << requests.len()) - 1,
        vehicles,
        upper,
        visited: 0,
        best: None,
        completed: Vec::new(),
        prefix: Vec::new(),
    };
    state.visit(0, 0.0, Prefix::new(earliest));
    state.best
}

struct Enumeration<'a, 'b> {
    search: &'a mut Search<'b>,
    requests: &'a [usize],
    full: u8,
    vehicles: usize,
    upper: f64,
    visited: usize,
    best: Option<Vec<Vec<usize>>>,
    completed: Vec<Vec<usize>>,
    prefix: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Prefix {
    active: u8,
    delivered: u8,
    last: usize,
    earliest: f64,
    load: usize,
    travel: f64,
}

impl Prefix {
    fn new(earliest: f64) -> Self {
        Self {
            active: 0,
            delivered: 0,
            last: 0,
            earliest,
            load: 0,
            travel: 0.0,
        }
    }
}

impl Enumeration<'_, '_> {
    fn visit(&mut self, previous: u8, committed: f64, prefix: Prefix) {
        if self.visited >= MAX_NODES || (self.visited & 31 == 0 && self.search.expired()) {
            return;
        }
        self.visited += 1;
        self.search.stats.exact_nodes += 1;
        if committed + prefix.travel >= self.upper - EPS {
            return;
        }
        let problem = self.search.problem;
        let remaining = self.full ^ previous;
        let all_delivered = prefix.delivered == remaining;
        // Vehicle order is interchangeable. Complete the route containing
        // the lowest remaining request before opening the next route.
        let lowest_remaining = 1 << remaining.trailing_zeros();
        if prefix.active == 0 && prefix.delivered & lowest_remaining != 0 {
            let final_leg = problem.travel[prefix.last][problem.end()];
            let total = committed + prefix.travel + final_leg;
            if total.is_finite() && total < self.upper - EPS {
                let route = Route::new(problem, self.prefix.clone());
                if self.search.check(&route).is_some() {
                    self.completed.push(std::mem::take(&mut self.prefix));
                    if all_delivered {
                        self.upper = total;
                        self.best = Some(self.completed.clone());
                    } else if self.completed.len() < self.vehicles {
                        self.visit(
                            previous | prefix.delivered,
                            total,
                            Prefix::new(problem.windows[0].0),
                        );
                    }
                    self.prefix = self
                        .completed
                        .pop()
                        .expect("the completed route was pushed");
                }
            }
        }
        if all_delivered {
            return;
        }
        for (index, &request) in self.requests.iter().enumerate() {
            let bit = 1 << index;
            if (previous | prefix.delivered) & bit != 0 {
                continue;
            }
            let is_pickup = prefix.active & bit == 0;
            let demand = problem.demands[request];
            let (node, load, active, delivered) = if is_pickup {
                let Some(load) = prefix.load.checked_add(demand) else {
                    continue;
                };
                if load > problem.capacity {
                    continue;
                }
                (
                    problem.pickup(request),
                    load,
                    prefix.active | bit,
                    prefix.delivered,
                )
            } else {
                (
                    problem.delivery(request),
                    prefix.load - demand,
                    prefix.active ^ bit,
                    prefix.delivered | bit,
                )
            };
            let leg = problem.travel[prefix.last][node];
            let earliest = problem.windows[node]
                .0
                .max(prefix.earliest + problem.service[prefix.last] + leg);
            if !earliest.is_finite() || earliest > problem.windows[node].1 + EPS {
                continue;
            }
            self.prefix.push(node);
            self.visit(
                previous,
                committed,
                Prefix {
                    active,
                    delivered,
                    last: node,
                    earliest,
                    load,
                    travel: prefix.travel + leg,
                },
            );
            self.prefix.pop();
        }
    }
}
