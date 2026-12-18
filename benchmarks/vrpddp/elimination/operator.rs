use crate::vrpddp::{Instance, Route, Solution};
use std::collections::HashSet;
use std::time::Instant;

#[derive(Clone, Copy)]
pub struct Limits {
    pub deadline: Option<Instant>,
    pub work: u64,
    pub beam: usize,
    pub max_depth: usize,
    pub random: bool,
    pub seed: u64,
    #[cfg(test)]
    pub interrupt_at: Option<u64>,
}

#[derive(Default, Debug)]
pub struct Counts {
    pub read_checks: u64,
    pub placements: u64,
    pub capacity: u64,
    pub prefix: u64,
    pub arcs: u64,
    pub cycles: u64,
    pub displacements: u64,
    pub overflow: u64,
    pub beam_pruned: u64,
    pub lower_bound: i128,
    pub eligibility: &'static str,
    pub truncated: &'static str,
    pub donors: Vec<Donor>,
}

#[derive(Default, Debug)]
pub struct Donor {
    pub index: usize,
    pub size: usize,
    pub removable_cost: i64,
    pub placements: u64,
    pub expanded: bool,
    pub complete: u64,
    pub profitable: u64,
    pub best_cost: Option<i64>,
    pub best_depth: usize,
}

#[derive(Debug)]
pub struct Outcome {
    pub best: Solution,
    pub best_closure: Option<Solution>,
    pub best_depth: usize,
    pub best_donor: Option<usize>,
    pub events: Vec<(u64, usize, usize, i64)>,
    pub counts: Counts,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct State {
    routes: Vec<Route>,
    outstanding: Vec<usize>,
    // Members of the current chain, including the entering service.
    chain: Vec<usize>,
    last_receiver: Option<usize>,
    max_depth: usize,
    cost: i128,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Edit {
    delta: i128,
    receiver: usize,
    gap: usize,
    eject: Option<usize>,
}

#[derive(Debug, Eq, PartialEq)]
enum Infeasible {
    Total,
    Prefix,
    Arc,
    Overflow,
}

// An independent direct signed-load walk. It also works for a partial cover.
pub fn walk(instance: &Instance, route: &[usize]) -> Result<i64, &'static str> {
    let n = instance.n();
    let mut load = route
        .iter()
        .filter(|&&service| service <= n)
        .map(|&service| i128::from(instance.demand(service)))
        .sum::<i128>();
    let capacity = i128::from(instance.capacity());
    if load > capacity {
        return Err("initial load");
    }
    let mut cost = 0i128;
    let mut previous = 0;
    for &service in route {
        if previous > n && previous - n == service {
            return Err("forbidden arc");
        }
        let demand = i128::from(instance.demand(service));
        load += if service <= n { -demand } else { demand };
        if !(0..=capacity).contains(&load) {
            return Err("prefix load");
        }
        cost += i128::from(instance.dist(previous, service));
        previous = service;
    }
    if previous != 0 {
        cost += i128::from(instance.dist(previous, 0));
    }
    i64::try_from(cost).map_err(|_| "route cost overflow")
}

pub fn verify(instance: &Instance, routes: &[Route]) -> Result<Solution, String> {
    let checked = instance.evaluate(routes)?;
    let score = routes.iter().try_fold(0i128, |total, route| {
        walk(instance, route).map(|cost| total + i128::from(cost))
    })?;
    if score != i128::from(checked.cost) {
        return Err("independent walk disagrees with native Instance::evaluate".into());
    }
    Ok(checked)
}

fn forbidden(instance: &Instance, from: usize, to: usize) -> bool {
    from > instance.n() && from - instance.n() == to
}

fn totals(instance: &Instance, route: &[usize]) -> (i128, i128) {
    route.iter().fold((0, 0), |(delivery, pickup), &node| {
        let demand = i128::from(instance.demand(node));
        if node <= instance.n() {
            (delivery + demand, pickup)
        } else {
            (delivery, pickup + demand)
        }
    })
}

// Prefix extrema include prefix zero and the final prefix. The route can
// temporarily contain a forbidden arc after removal, which insertion can repair
// only when the new service splits that exact arc.
struct Profile {
    delivery: i128,
    pickup: i128,
    before_min: Vec<i128>,
    before_max: Vec<i128>,
    after_min: Vec<i128>,
    after_max: Vec<i128>,
    bad_arcs: usize,
    cost: i128,
}

impl Profile {
    fn new(instance: &Instance, route: &[usize]) -> Self {
        let (delivery, pickup) = totals(instance, route);
        let mut prefix = Vec::with_capacity(route.len() + 1);
        let mut before_min = Vec::with_capacity(route.len() + 1);
        let mut before_max = Vec::with_capacity(route.len() + 1);
        let mut bad_arcs = 0;
        let mut cost = 0i128;
        let mut previous = 0;
        prefix.push(0);
        before_min.push(0);
        before_max.push(0);
        let mut load = 0;
        for (i, &node) in route.iter().enumerate() {
            let demand = i128::from(instance.demand(node));
            load += if node <= instance.n() {
                -demand
            } else {
                demand
            };
            prefix.push(load);
            before_min.push(before_min[i].min(load));
            before_max.push(before_max[i].max(load));
            bad_arcs += usize::from(forbidden(instance, previous, node));
            cost += i128::from(instance.dist(previous, node));
            previous = node;
        }
        if previous != 0 {
            cost += i128::from(instance.dist(previous, 0));
        }
        let mut after_min = prefix.clone();
        let mut after_max = prefix.clone();
        for i in (0..route.len()).rev() {
            after_min[i] = after_min[i].min(after_min[i + 1]);
            after_max[i] = after_max[i].max(after_max[i + 1]);
        }
        Self {
            delivery,
            pickup,
            before_min,
            before_max,
            after_min,
            after_max,
            bad_arcs,
            cost,
        }
    }

    fn can_fit_total(&self, instance: &Instance, service: usize) -> bool {
        let side = if service <= instance.n() {
            self.delivery
        } else {
            self.pickup
        };
        side + i128::from(instance.demand(service)) <= i128::from(instance.capacity())
    }

    fn insert(
        &self,
        instance: &Instance,
        route: &[usize],
        service: usize,
        gap: usize,
    ) -> Result<i128, Infeasible> {
        if !self.can_fit_total(instance, service) {
            return Err(Infeasible::Total);
        }
        let before = if gap == 0 { 0 } else { route[gap - 1] };
        let after = route.get(gap).copied().unwrap_or(0);
        if self.bad_arcs > usize::from(forbidden(instance, before, after))
            || forbidden(instance, before, service)
            || forbidden(instance, service, after)
        {
            return Err(Infeasible::Arc);
        }
        let demand = i128::from(instance.demand(service));
        let (initial, step) = if service <= instance.n() {
            (self.delivery + demand, -demand)
        } else {
            (self.delivery, demand)
        };
        let min = self.before_min[gap].min(self.after_min[gap] + step);
        let max = self.before_max[gap].max(self.after_max[gap] + step);
        if initial + min < 0 || initial + max > i128::from(instance.capacity()) {
            return Err(Infeasible::Prefix);
        }
        let previous_arc = if route.is_empty() {
            0
        } else {
            i128::from(instance.dist(before, after))
        };
        let cost = self.cost
            + i128::from(instance.dist(before, service))
            + i128::from(instance.dist(service, after))
            - previous_arc;
        if i64::try_from(cost).is_err() {
            return Err(Infeasible::Overflow);
        }
        Ok(cost)
    }
}

fn receiver_order(
    instance: &Instance,
    state: &State,
    profiles: &[Profile],
    service: usize,
    nearest: usize,
) -> Vec<usize> {
    let mut order: Vec<_> = (0..state.routes.len())
        .filter(|&index| state.last_receiver != Some(index))
        .map(|index| {
            let distance = state.routes[index]
                .iter()
                .map(|&node| instance.dist(service, node))
                .min()
                .unwrap_or_else(|| instance.dist(service, 0));
            (
                !profiles[index].can_fit_total(instance, service),
                distance,
                index,
            )
        })
        .collect();
    order.sort_unstable();
    order.truncate(nearest);
    order.into_iter().map(|(_, _, index)| index).collect()
}

fn check(limits: Limits, counts: &mut Counts) -> bool {
    counts.read_checks += 1;
    #[cfg(test)]
    if limits.interrupt_at == Some(counts.read_checks) {
        counts.truncated = "injected";
        return false;
    }
    if limits
        .deadline
        .is_some_and(|deadline| Instant::now() >= deadline)
    {
        counts.truncated = "deadline";
        return false;
    }
    if counts.placements >= limits.work {
        counts.truncated = "work";
        return false;
    }
    true
}

fn record_placement(
    instance: &Instance,
    route: &[usize],
    profile: &Profile,
    service: usize,
    gap: usize,
    limits: Limits,
    counts: &mut Counts,
) -> Result<Option<i128>, ()> {
    if !check(limits, counts) {
        return Err(());
    }
    counts.placements += 1;
    let result = profile.insert(instance, route, service, gap);
    match result {
        Ok(cost) => Ok(Some(cost)),
        Err(reason) => {
            match reason {
                Infeasible::Total => counts.capacity += 1,
                Infeasible::Prefix => counts.prefix += 1,
                Infeasible::Arc => counts.arcs += 1,
                Infeasible::Overflow => counts.overflow += 1,
            }
            Ok(None)
        }
    }
}

fn choices(
    instance: &Instance,
    state: &State,
    profiles: &[Profile],
    nearest: usize,
    limits: Limits,
    counts: &mut Counts,
) -> Result<(usize, Vec<Edit>), ()> {
    let chain = state.chain.last().copied();
    let mut selected: Option<(usize, i128, usize, Vec<Edit>)> = None;
    for &service in &state.outstanding {
        if chain.is_some_and(|active| active != service) {
            continue;
        }
        let mut edits = Vec::new();
        for receiver in receiver_order(instance, state, profiles, service, nearest) {
            let route = &state.routes[receiver];
            let profile = &profiles[receiver];
            for gap in 0..=route.len() {
                if let Some(cost) =
                    record_placement(instance, route, profile, service, gap, limits, counts)?
                {
                    edits.push(Edit {
                        delta: cost - profile.cost,
                        receiver,
                        gap,
                        eject: None,
                    });
                }
            }
        }
        edits.sort_unstable();
        let regret = match edits.as_slice() {
            [first, second, ..] => second.delta - first.delta,
            [_] => i128::MAX,
            [] => 0,
        };
        let priority = (edits.len(), -regret, service);
        if selected
            .as_ref()
            .is_none_or(|&(len, r, id, _)| priority < (len, r, id))
        {
            selected = Some((priority.0, priority.1, service, edits));
        }
    }
    let (_, _, service, mut edits) = selected.expect("a partial state has an outstanding service");
    if !edits.is_empty() || state.chain.len().saturating_sub(1) >= limits.max_depth {
        return Ok((service, edits));
    }

    for receiver in receiver_order(instance, state, profiles, service, nearest) {
        let route = &state.routes[receiver];
        for (position, &ejected) in route.iter().enumerate() {
            if !check(limits, counts) {
                return Err(());
            }
            if state.chain.contains(&ejected) {
                counts.cycles += 1;
                continue;
            }
            let mut remainder = route.clone();
            remainder.remove(position);
            let profile = Profile::new(instance, &remainder);
            for gap in 0..=remainder.len() {
                if let Some(cost) =
                    record_placement(instance, &remainder, &profile, service, gap, limits, counts)?
                {
                    edits.push(Edit {
                        delta: cost - profiles[receiver].cost,
                        receiver,
                        gap,
                        eject: Some(position),
                    });
                }
            }
        }
    }
    edits.sort_unstable();
    Ok((service, edits))
}

fn apply(state: &State, service: usize, edit: Edit) -> State {
    let mut child = state.clone();
    let index = child
        .outstanding
        .binary_search(&service)
        .expect("outstanding service");
    child.outstanding.remove(index);
    let receiver = &mut child.routes[edit.receiver];
    if let Some(position) = edit.eject {
        let ejected = receiver.remove(position);
        let index = child
            .outstanding
            .binary_search(&ejected)
            .expect_err("placed service");
        child.outstanding.insert(index, ejected);
        if child.chain.is_empty() {
            child.chain.push(service);
        }
        child.chain.push(ejected);
        child.last_receiver = Some(edit.receiver);
        child.max_depth = child.max_depth.max(child.chain.len() - 1);
    } else {
        child.chain.clear();
        child.last_receiver = None;
    }
    receiver.insert(edit.gap, service);
    child.cost += edit.delta;
    child
}

struct Search<'a> {
    instance: &'a Instance,
    baseline: &'a Solution,
    limits: Limits,
    outcome: Outcome,
}

impl Search<'_> {
    fn commit(&mut self, child: State, donor: &mut Donor) -> Result<bool, String> {
        if !check(self.limits, &mut self.outcome.counts) {
            return Ok(false);
        }
        if child.cost > i128::from(i64::MAX) {
            self.outcome.counts.overflow += 1;
            return Ok(true);
        }
        let closure = verify(self.instance, &child.routes)?;
        if i128::from(closure.cost) != child.cost
            || closure.routes.len() + 1 != self.baseline.routes.len()
        {
            return Err("closure score or route count disagrees with checked result".into());
        }
        if !check(self.limits, &mut self.outcome.counts) {
            return Ok(false);
        }
        donor.complete += 1;
        if donor.best_cost.is_none_or(|cost| closure.cost < cost) {
            donor.best_cost = Some(closure.cost);
            donor.best_depth = child.max_depth;
        }
        if self
            .outcome
            .best_closure
            .as_ref()
            .is_none_or(|best| closure.cost < best.cost)
        {
            self.outcome.best_closure = Some(closure.clone());
        }
        if closure.cost < self.baseline.cost {
            donor.profitable += 1;
        }
        if closure.cost < self.outcome.best.cost {
            self.outcome.events.push((
                self.outcome.counts.placements,
                donor.index,
                child.max_depth,
                closure.cost,
            ));
            self.outcome.best = closure;
            self.outcome.best_depth = child.max_depth;
            self.outcome.best_donor = Some(donor.index);
        }
        Ok(true)
    }

    fn search_donor(
        &mut self,
        initial: State,
        donor: &mut Donor,
        nearest: usize,
    ) -> Result<(), String> {
        let mut beam = vec![initial];
        while !beam.is_empty() {
            let mut next = Vec::new();
            let mut visited = HashSet::new();
            for state in beam {
                if !check(self.limits, &mut self.outcome.counts) {
                    return Ok(());
                }
                let profiles: Vec<_> = state
                    .routes
                    .iter()
                    .map(|route| Profile::new(self.instance, route))
                    .collect();
                let Ok((service, edits)) = choices(
                    self.instance,
                    &state,
                    &profiles,
                    nearest,
                    self.limits,
                    &mut self.outcome.counts,
                ) else {
                    return Ok(());
                };
                for edit in edits {
                    if !check(self.limits, &mut self.outcome.counts) {
                        return Ok(());
                    }
                    let child = apply(&state, service, edit);
                    self.outcome.counts.displacements += u64::from(edit.eject.is_some());
                    if child.outstanding.is_empty() {
                        if !self.commit(child, donor)? {
                            return Ok(());
                        }
                    } else {
                        // Equal routes imply equal cost. Chain history affects continuation.
                        if visited.insert(child.clone()) {
                            next.push(child);
                        } else {
                            self.outcome.counts.cycles += 1;
                        }
                    }
                }
            }
            next.sort_by(|a, b| {
                (a.outstanding.len(), a.cost, &a.routes, &a.chain).cmp(&(
                    b.outstanding.len(),
                    b.cost,
                    &b.routes,
                    &b.chain,
                ))
            });
            self.outcome.counts.beam_pruned += next.len().saturating_sub(self.limits.beam) as u64;
            next.truncate(self.limits.beam);
            beam = next;
        }
        Ok(())
    }
}

pub(crate) fn shuffled<T>(list: &mut [T], mut seed: u64) {
    for i in (1..list.len()).rev() {
        seed = seed.wrapping_add(0x9e3779b97f4a7c15);
        let mut bits = seed;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
        bits ^= bits >> 31;
        list.swap(i, (bits % (i as u64 + 1)) as usize);
    }
}

fn starting_state(baseline: &Solution, donor: usize, donor_cost: i64) -> State {
    let mut routes = baseline.routes.clone();
    let mut outstanding = routes.remove(donor);
    outstanding.sort_unstable();
    State {
        routes,
        outstanding,
        chain: Vec::new(),
        last_receiver: None,
        max_depth: 0,
        cost: i128::from(baseline.cost) - i128::from(donor_cost),
    }
}

pub fn eliminate(
    instance: &Instance,
    baseline: &Solution,
    limits: Limits,
) -> Result<Outcome, String> {
    let routes = &baseline.routes;
    let (delivery, pickup) = routes
        .iter()
        .map(|route| totals(instance, route))
        .fold((0, 0), |(d, p), (delivery, pickup)| {
            (d + delivery, p + pickup)
        });
    let capacity = i128::from(instance.capacity());
    let lower_bound = (delivery.max(pickup) + capacity - 1) / capacity;
    let mut search = Search {
        instance,
        baseline,
        limits,
        outcome: Outcome {
            best: baseline.clone(),
            best_closure: None,
            best_depth: 0,
            best_donor: None,
            events: Vec::new(),
            counts: Counts {
                lower_bound,
                ..Counts::default()
            },
        },
    };
    search.outcome.counts.eligibility = if baseline.cost == 0 {
        "zero_cost"
    } else if routes.len() <= 1 || routes.len() as i128 <= lower_bound {
        "capacity"
    } else {
        "eligible"
    };
    if search.outcome.counts.eligibility != "eligible" {
        return Ok(search.outcome);
    }

    let mut donors: Vec<_> = routes
        .iter()
        .enumerate()
        .map(|(id, route)| walk(instance, route).map(|cost| (id, route.len(), cost)))
        .collect::<Result<_, _>>()?;
    if limits.random {
        shuffled(&mut donors, limits.seed);
    } else {
        donors.sort_unstable_by(|&(a, a_size, a_cost), &(b, b_size, b_cost)| {
            let cost_a = i128::from(a_cost) * b_size as i128;
            let cost_b = i128::from(b_cost) * a_size as i128;
            (a_size, cost_b, a).cmp(&(b_size, cost_a, b))
        });
    }

    for (index, size, cost) in donors.into_iter().take(3) {
        if !check(limits, &mut search.outcome.counts) {
            break;
        }
        let mut donor = Donor {
            index,
            size,
            removable_cost: cost,
            ..Donor::default()
        };
        let work_before = search.outcome.counts.placements;
        let initial = starting_state(baseline, index, cost);
        search.search_donor(initial.clone(), &mut donor, 6)?;
        if donor.complete == 0 && routes.len() > 7 && check(limits, &mut search.outcome.counts) {
            donor.expanded = true;
            search.search_donor(initial, &mut donor, usize::MAX)?;
        }
        donor.placements = search.outcome.counts.placements - work_before;
        search.outcome.counts.donors.push(donor);
        if !search.outcome.counts.truncated.is_empty() {
            break;
        }
    }
    Ok(search.outcome)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
