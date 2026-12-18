use std::collections::HashSet;
use std::time::Instant;

use super::starts::Start;
use crate::vrpddp::{Instance, Route};

#[derive(Default)]
pub(super) struct Work {
    pub evaluations: usize,
    pub states: usize,
    pub max_eval: usize,
    pub max_states: usize,
    pub end: Option<Instant>,
    pub edits: usize,
    pub duplicates: usize,
    pub caps: usize,
    pub stopped: bool,
}

impl Work {
    fn alive(&mut self) -> bool {
        self.stopped |= self.end.is_some_and(|end| Instant::now() >= end);
        !self.stopped
    }

    fn evaluate(&mut self, inst: &Instance, route: &[usize]) -> Option<Walk> {
        if !self.alive() || (self.max_eval != 0 && self.evaluations >= self.max_eval) {
            self.stopped = true;
            return None;
        }
        self.evaluations += 1;
        walk(inst, route)
    }
}

#[derive(Clone, Copy)]
struct Walk {
    cost: i128,
    // Number of positions eligible for removal before the first violation.
    violation: Option<usize>,
}

fn walk(inst: &Instance, route: &[usize]) -> Option<Walk> {
    let n = inst.n();
    if route.iter().any(|&id| id == 0 || id > 2 * n) {
        return None;
    }
    let mut load = route
        .iter()
        .filter(|&&id| id <= n)
        .try_fold(0i128, |acc, &id| acc.checked_add(inst.demand(id) as i128))?;
    let capacity = inst.capacity() as i128;
    let mut violation = (load > capacity).then_some(route.len());
    let mut cost = 0i128;
    let mut last = 0;
    for (index, &id) in route.iter().enumerate() {
        cost = cost.checked_add(inst.dist(last, id) as i128)?;
        let quantity = inst.demand(id) as i128;
        load = if id <= n {
            load.checked_sub(quantity)?
        } else {
            load.checked_add(quantity)?
        };
        if load < 0 || load > capacity || (last > n && last - n == id) {
            violation.get_or_insert(index + 1);
        }
        last = id;
    }
    if last != 0 {
        cost = cost.checked_add(inst.dist(last, 0) as i128)?;
    }
    Some(Walk { cost, violation })
}

#[derive(Clone, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct Key {
    routes: Vec<Route>,
    pending: Route,
}

#[derive(Clone, Debug)]
struct Edit {
    slot: usize,
    placed: Option<(usize, usize)>,
    removed: Route,
}

#[derive(Clone)]
struct State {
    key: Key,
    walks: Vec<Walk>,
    history: Vec<Edit>,
}

struct Domain<'a> {
    inst: &'a Instance,
    start: &'a Start,
    editable: Option<&'a [usize]>,
    donor: usize,
    receiver: usize,
    frozen: bool,
    max_remove: usize,
}

impl Domain<'_> {
    fn removable(&self, id: usize) -> bool {
        !self.start.block.contains(&id) && self.editable.is_none_or(|ids| ids.contains(&id))
    }

    fn allowed(&self, slot: usize) -> bool {
        !self.frozen || slot != self.receiver
    }

    fn gap(&self, slot: usize, route: &[usize], gap: usize) -> bool {
        slot != self.receiver
            || gap == 0
            || gap == route.len()
            || !(self.start.block.contains(&route[gap - 1])
                && self.start.block.contains(&route[gap]))
    }

    fn delta(&self, route: &[usize], gap: usize, id: usize) -> i128 {
        let left = if gap == 0 { 0 } else { route[gap - 1] };
        let right = route.get(gap).copied().unwrap_or(0);
        let old = if route.is_empty() {
            0
        } else {
            self.inst.dist(left, right) as i128
        };
        self.inst.dist(left, id) as i128 + self.inst.dist(id, right) as i128 - old
    }

    fn rank(&self, state: &State, work: &mut Work) -> Option<(i128, usize)> {
        let mut cost: i128 = state.walks.iter().map(|r| r.cost).sum();
        for &id in &state.key.pending {
            let mut best = None;
            for (slot, route) in state.key.routes.iter().enumerate() {
                if !self.allowed(slot) {
                    continue;
                }
                for gap in 0..=route.len() {
                    if !work.alive() {
                        return None;
                    }
                    if self.gap(slot, route, gap) {
                        let delta = self.delta(route, gap, id);
                        best = Some(best.map_or(delta, |old: i128| old.min(delta)));
                    }
                }
            }
            cost += best.unwrap_or(0);
        }
        Some((
            cost,
            state.walks.iter().filter(|r| r.violation.is_some()).count(),
        ))
    }
}

fn changed(state: &State, slot: usize, route: Route, new_walk: Walk, edit: Edit) -> State {
    let mut next = state.clone();
    next.key.routes[slot] = route;
    next.walks[slot] = new_walk;
    if let Some((id, _)) = edit.placed {
        let index = next
            .key
            .pending
            .binary_search(&id)
            .expect("selected pending ID");
        next.key.pending.remove(index);
    }
    next.key.pending.extend(edit.removed.iter().copied());
    next.key.pending.sort_unstable();
    next.history.push(edit);
    next
}

type Ranked = ((i128, usize), State);

fn compare(a: &Ranked, b: &Ranked) -> std::cmp::Ordering {
    a.0.cmp(&b.0).then_with(|| a.1.key.cmp(&b.1.key))
}

fn closed(state: &State) -> bool {
    state.key.pending.is_empty() && state.walks.iter().all(|r| r.violation.is_none())
}

#[derive(Clone, Copy)]
struct Limits {
    width: usize,
    depth: usize,
    pending: usize,
    states: usize,
    per_slot: usize,
}
const BEAM: Limits = Limits {
    width: 16,
    depth: 6,
    pending: 6,
    states: 256,
    per_slot: 4,
};

fn keep(list: &mut Vec<Ranked>, entry: Ranked, cap: usize, work: &mut Work) {
    if list.iter().any(|(_, state)| state.key == entry.1.key) {
        work.duplicates += 1;
        return;
    }
    let index = list
        .binary_search_by(|item| compare(item, &entry))
        .unwrap_or_else(|i| i);
    if list.len() == cap {
        work.caps += 1;
        if index == cap {
            return;
        }
        list.pop();
    }
    list.insert(index, entry);
}

fn ordered_ids(routes: &[Route], pending: &[usize]) -> Route {
    let mut ids: Route = routes.iter().flatten().chain(pending).copied().collect();
    ids.sort_unstable();
    ids
}

fn emit_closed(
    domain: &Domain<'_>,
    state: State,
    expected: &[usize],
    work: &mut Work,
    emit: &mut impl FnMut(Vec<Route>, i64, String, &mut Work),
) {
    if ordered_ids(&state.key.routes, &[]) != expected {
        return;
    }
    let mut cost = 0i64;
    for route in state.key.routes.iter().filter(|r| !r.is_empty()) {
        if !work.alive() {
            return;
        }
        let Some(next_cost) = domain
            .inst
            .route_cost(route)
            .and_then(|c| cost.checked_add(c))
        else {
            return;
        };
        cost = next_cost;
    }
    let trace = state
        .history
        .iter()
        .map(|edit| {
            format!(
                "{}/{:?}/{:?}",
                domain.start.window[edit.slot], edit.placed, edit.removed
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    if work.alive() {
        emit(state.key.routes, cost, trace, work);
    }
}

fn expand(
    domain: &Domain<'_>,
    state: &State,
    immediate: bool,
    limits: Limits,
    work: &mut Work,
    seen: &HashSet<Key>,
    mut submit: impl FnMut(State, &mut Work),
) {
    let routes = &state.key.routes;
    if state.key.pending.is_empty() {
        let mut open = Vec::new();
        for (slot, route) in routes.iter().enumerate() {
            let mut successors = Vec::new();
            if !domain.allowed(slot)
                || (immediate && slot != domain.donor && slot != domain.receiver)
            {
                continue;
            }
            let bound = if immediate {
                route.len()
            } else {
                state.walks[slot].violation.unwrap_or(0)
            };
            for (index, &id) in route.iter().take(bound).enumerate() {
                if !work.alive() {
                    return;
                }
                if !domain.removable(id) {
                    continue;
                }
                let mut order = route.clone();
                order.remove(index);
                work.edits += 1;
                let Some(result) = work.evaluate(domain.inst, &order) else {
                    return;
                };
                let edit = Edit {
                    slot,
                    placed: None,
                    removed: vec![id],
                };
                let candidate = changed(state, slot, order, result, edit);
                if immediate {
                    keep(
                        &mut open,
                        ((result.cost - state.walks[slot].cost, 0), candidate),
                        2,
                        work,
                    );
                } else if seen.contains(&candidate.key) {
                    work.duplicates += 1;
                } else if let Some(rank) = domain.rank(&candidate, work) {
                    keep(&mut successors, (rank, candidate), limits.per_slot, work);
                }
            }
            for (_, candidate) in successors {
                submit(candidate, work);
            }
        }
        for (_, candidate) in open {
            submit(candidate, work);
        }
        return;
    }

    // Preserve every direct candidate for the selected pending ID. Other pending IDs
    // contribute only their legal insertion count and their first two cost deltas.
    let mut chosen = None;
    for &id in &state.key.pending {
        let mut direct = Vec::new();
        let mut least = i128::MAX;
        let mut second = i128::MAX;
        let mut legal = 0;
        for (slot, route) in routes.iter().enumerate() {
            if !domain.allowed(slot) {
                continue;
            }
            for gap in 0..=route.len() {
                if !work.alive() {
                    return;
                }
                if !domain.gap(slot, route, gap) {
                    continue;
                }
                let mut order = route.clone();
                order.insert(gap, id);
                work.edits += 1;
                let Some(result) = work.evaluate(domain.inst, &order) else {
                    return;
                };
                if result.violation.is_none() {
                    legal += 1;
                    let delta = result.cost - state.walks[slot].cost;
                    if delta < least {
                        second = least;
                        least = delta;
                    } else if delta < second {
                        second = delta;
                    }
                }
                direct.push((slot, gap, result));
            }
        }
        let regret = if legal >= 2 { second - least } else { 0 };
        let rank = (legal, -regret, id);
        if chosen.as_ref().is_none_or(|(old, _)| rank < *old) {
            chosen = Some((rank, direct));
        }
    }
    let Some(((_, _, id), direct)) = chosen else {
        return;
    };

    for (slot, route) in routes.iter().enumerate() {
        if !domain.allowed(slot) {
            continue;
        }
        let mut successors = Vec::new();
        let mut reserved = None;
        let mut offer = |candidate: State, direct: bool, work: &mut Work| {
            if seen.contains(&candidate.key) {
                work.duplicates += 1;
                return;
            }
            if candidate.key.pending.len() > limits.pending {
                work.caps += 1;
                return;
            }
            if closed(&candidate) {
                submit(candidate, work);
                return;
            }
            if let Some(rank) = domain.rank(&candidate, work) {
                let ranked = (rank, candidate);
                if direct
                    && reserved
                        .as_ref()
                        .is_none_or(|old| compare(&ranked, old).is_lt())
                {
                    reserved = Some(ranked.clone());
                }
                keep(&mut successors, ranked, limits.per_slot, work);
            }
        };
        for (_, gap, result) in direct.iter().filter(|(s, ..)| *s == slot) {
            let edit = Edit {
                slot,
                placed: Some((id, *gap)),
                removed: Vec::new(),
            };
            let mut order = route.clone();
            order.insert(*gap, id);
            offer(
                changed(state, slot, order, *result, edit),
                result.violation.is_none(),
                work,
            );
        }
        for removed_count in 1..=domain.max_remove.min(route.len()) {
            for index in 0..=route.len() - removed_count {
                if !work.alive() {
                    return;
                }
                let removed = &route[index..index + removed_count];
                if !removed.iter().all(|&id| domain.removable(id)) {
                    continue;
                }
                let mut shortened = route.clone();
                shortened.drain(index..index + removed_count);
                for gap in 0..=shortened.len() {
                    if !work.alive() {
                        return;
                    }
                    if !domain.gap(slot, &shortened, gap) {
                        continue;
                    }
                    let mut order = shortened.clone();
                    order.insert(gap, id);
                    work.edits += 1;
                    let Some(result) = work.evaluate(domain.inst, &order) else {
                        return;
                    };
                    let edit = Edit {
                        slot,
                        placed: Some((id, gap)),
                        removed: removed.to_vec(),
                    };
                    offer(changed(state, slot, order, result, edit), false, work);
                }
            }
        }
        if let Some(reserved) = reserved {
            if !successors.iter().any(|(_, s)| s.key == reserved.1.key) {
                successors.pop();
                successors.push(reserved);
            }
        }
        for (_, candidate) in successors {
            submit(candidate, work);
        }
    }
}

pub(super) fn repair(
    inst: &Instance,
    routes: &[Route],
    start: &Start,
    arm: &str,
    work: &mut Work,
    emit: impl FnMut(Vec<Route>, i64, String, &mut Work),
) {
    repair_restricted(inst, routes, start, arm, work, None, emit);
}

pub(super) fn repair_restricted(
    inst: &Instance,
    routes: &[Route],
    start: &Start,
    arm: &str,
    work: &mut Work,
    editable: Option<&[usize]>,
    emit: impl FnMut(Vec<Route>, i64, String, &mut Work),
) {
    run(inst, routes, start, arm, work, editable, BEAM, emit);
}

fn run(
    inst: &Instance,
    routes: &[Route],
    start: &Start,
    arm: &str,
    work: &mut Work,
    editable: Option<&[usize]>,
    limits: Limits,
    mut emit: impl FnMut(Vec<Route>, i64, String, &mut Work),
) {
    if !work.alive()
        || !matches!(arm, "j" | "f" | "l")
        || start.block.is_empty()
        || (arm == "l" && start.block.len() != 1)
        || start.window.len() > 4
        || start.window.windows(2).any(|p| p[0] >= p[1])
        || start.from == start.to
        || editable.is_some_and(|ids| {
            start
                .block
                .iter()
                .chain(&start.displaced)
                .any(|id| !ids.contains(id))
        })
    {
        return;
    }
    let Some(original) = start
        .window
        .iter()
        .map(|&slot| routes.get(slot).cloned())
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let Ok(donor) = start.window.binary_search(&start.from) else {
        return;
    };
    let Ok(receiver) = start.window.binary_search(&start.to) else {
        return;
    };
    let domain = Domain {
        inst,
        start,
        editable,
        donor,
        receiver,
        frozen: arm == "f",
        max_remove: if arm == "l" { 1 } else { 2 },
    };
    let expected = ordered_ids(&original, &[]);
    let mut key = Key {
        routes: original,
        pending: start.displaced.clone(),
    };
    key.pending.sort_unstable();
    key.routes[donor] = start.donor.clone();
    key.routes[receiver] = start.receiver.clone();
    if expected.windows(2).any(|p| p[0] == p[1])
        || ordered_ids(&key.routes, &key.pending) != expected
        || !key.routes[receiver]
            .windows(start.block.len())
            .any(|ids| ids == start.block)
    {
        return;
    }
    let Some(walks) = key
        .routes
        .iter()
        .map(|r| work.evaluate(inst, r))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    if walks[receiver].violation.is_some() {
        return;
    }
    let initial = State {
        key,
        walks,
        history: Vec::new(),
    };
    let immediate = closed(&initial);
    if immediate {
        emit_closed(&domain, initial.clone(), &expected, work, &mut emit);
    }
    let mut seen = HashSet::from([initial.key.clone()]);
    let mut closures = HashSet::new();
    let mut closure_bytes = 0usize;
    // Limit exact closure deduplication independently of the frontier. Beyond
    // this budget still stream verified closures to the package deduplicator.
    const CLOSURE_LEDGER_BYTES: usize = 4 * 1024 * 1024;
    let closure_key_bytes = 512usize.saturating_add(expected.len().saturating_mul(16));
    let mut beam = vec![initial];
    let mut expanded = 0;
    for depth in 0..limits.depth {
        let mut next = Vec::new();
        for state in beam {
            if !work.alive() || (work.max_states != 0 && work.states >= work.max_states) {
                work.stopped = true;
                return;
            }
            if expanded >= limits.states {
                work.caps += 1;
                return;
            }
            expanded += 1;
            work.states += 1;
            expand(
                &domain,
                &state,
                immediate && depth == 0,
                limits,
                work,
                &seen,
                |candidate, work| {
                    if !work.alive() {
                        return;
                    }
                    if seen.contains(&candidate.key) || closures.contains(&candidate.key) {
                        work.duplicates += 1;
                    } else if closed(&candidate) {
                        if closure_bytes.saturating_add(closure_key_bytes) <= CLOSURE_LEDGER_BYTES {
                            closures.insert(candidate.key.clone());
                            closure_bytes += closure_key_bytes;
                        } else {
                            work.caps += 1;
                        }
                        emit_closed(&domain, candidate, &expected, work, &mut emit);
                    } else if depth + 1 == limits.depth {
                        work.caps += 1;
                    } else if let Some(rank) = domain.rank(&candidate, work) {
                        keep(&mut next, (rank, candidate), limits.width, work);
                    }
                },
            );
        }
        if next.is_empty() {
            return;
        }
        beam = next
            .into_iter()
            .map(|(_, candidate)| {
                seen.insert(candidate.key.clone());
                candidate
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, VecDeque};

    type Orders = Vec<Route>;
    type Closure = (Orders, i64);

    fn independent_walk(inst: &Instance, route: &[usize]) -> (i128, Option<usize>) {
        let mut load: i128 = route
            .iter()
            .copied()
            .filter(|&id| id <= inst.n())
            .map(|id| i128::from(inst.demand(id)))
            .sum();
        let q = i128::from(inst.capacity());
        let mut bad = (load > q).then_some(route.len());
        let mut cost = 0;
        let mut prev = 0;
        for (i, &id) in route.iter().enumerate() {
            cost += i128::from(inst.dist(prev, id));
            if id <= inst.n() {
                load -= i128::from(inst.demand(id));
            } else {
                load += i128::from(inst.demand(id));
            }
            if bad.is_none() && (!(0..=q).contains(&load) || prev == id + inst.n()) {
                bad = Some(i + 1);
            }
            prev = id;
        }
        if prev != 0 {
            cost += i128::from(inst.dist(prev, 0));
        }
        (cost, bad)
    }

    fn exhaustive(
        inst: &Instance,
        original: &[Route],
        start: &Start,
        arm: &str,
        depth: usize,
    ) -> BTreeSet<Closure> {
        let mut orders = original.to_vec();
        orders[start.from] = start.donor.clone();
        orders[start.to] = start.receiver.clone();
        let mut pending = start.displaced.clone();
        pending.sort_unstable();
        let mut queue = VecDeque::from([(orders.clone(), pending.clone(), 0)]);
        let mut seen = BTreeSet::from([(orders, pending)]);
        let mut results = BTreeSet::new();
        let slots = || (0..original.len()).filter(|&slot| arm != "f" || slot != start.to);
        let protected = |route: &[usize], slot| {
            slot != start.to
                || route
                    .windows(start.block.len())
                    .any(|part| part == start.block)
        };

        while let Some((orders, pending, level)) = queue.pop_front() {
            let walks: Vec<_> = orders.iter().map(|r| independent_walk(inst, r)).collect();
            let valid = pending.is_empty() && walks.iter().all(|&(_, bad)| bad.is_none());
            if valid {
                let cost: i128 = walks.iter().map(|&(c, _)| c).sum();
                if let Ok(cost) = i64::try_from(cost) {
                    results.insert((orders.clone(), cost));
                }
            }
            if level == depth || (level > 0 && valid) {
                continue;
            }
            let mut push = |slot, order: Route, mut residual: Route| {
                residual.sort_unstable();
                let mut replacement = orders.clone();
                replacement[slot] = order;
                if seen.insert((replacement.clone(), residual.clone())) {
                    queue.push_back((replacement, residual, level + 1));
                }
            };
            if pending.is_empty() {
                let mut removals = Vec::new();
                for slot in slots() {
                    if valid && slot != start.from && slot != start.to {
                        continue;
                    }
                    let length = if valid {
                        orders[slot].len()
                    } else {
                        walks[slot].1.unwrap_or(0)
                    };
                    for i in 0..length {
                        let mut order = orders[slot].clone();
                        let id = order.remove(i);
                        if protected(&order, slot) {
                            let delta = independent_walk(inst, &order).0 - walks[slot].0;
                            let mut replacement = orders.clone();
                            replacement[slot] = order.clone();
                            removals.push((delta, replacement, id, slot, order));
                        }
                    }
                }
                removals.sort();
                let take = if valid { 2 } else { usize::MAX };
                for (_, _, id, slot, order) in removals.into_iter().take(take) {
                    push(slot, order, vec![id]);
                }
                continue;
            }
            let id = pending
                .iter()
                .copied()
                .min_by_key(|&id| {
                    let mut deltas = Vec::new();
                    for slot in slots() {
                        for gap in 0..=orders[slot].len() {
                            let mut order = orders[slot].clone();
                            order.insert(gap, id);
                            if protected(&order, slot) {
                                let (c, bad) = independent_walk(inst, &order);
                                if bad.is_none() {
                                    deltas.push(c - walks[slot].0);
                                }
                            }
                        }
                    }
                    deltas.sort_unstable();
                    let regret = if deltas.len() > 1 {
                        deltas[1] - deltas[0]
                    } else {
                        0
                    };
                    (deltas.len(), -regret, id)
                })
                .unwrap();
            for slot in slots() {
                let route = &orders[slot];
                for mask in 0usize..1 << route.len() {
                    if mask.count_ones() > (if arm == "l" { 1 } else { 2 })
                        || (mask.count_ones() == 2 && mask & (mask << 1) == 0)
                    {
                        continue;
                    }
                    let residual: Route = pending
                        .iter()
                        .copied()
                        .filter(|&i| i != id)
                        .chain(
                            route
                                .iter()
                                .copied()
                                .enumerate()
                                .filter_map(|(i, v)| (mask & (1 << i) != 0).then_some(v)),
                        )
                        .collect();
                    let backbone: Route = route
                        .iter()
                        .copied()
                        .enumerate()
                        .filter_map(|(i, v)| (mask & (1 << i) == 0).then_some(v))
                        .collect();
                    for gap in 0..=backbone.len() {
                        let mut next = backbone.clone();
                        next.insert(gap, id);
                        if protected(&next, slot) {
                            push(slot, next, residual.clone());
                        }
                    }
                }
            }
        }
        results
    }

    fn fixture(seed: usize) -> (Instance, Orders, Start) {
        let n = 3 + seed % 2;
        let mut x = (seed as u64).wrapping_add(530);
        let mut rng = || {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            (x >> 32) as i64
        };
        let delivery = (0..n).map(|_| rng() % 3).collect();
        let pickup = (0..n).map(|_| rng() % 3).collect();
        let mut matrix = vec![vec![0; n + 1]; n + 1];
        for i in 0..=n {
            for j in 0..=i {
                matrix[i][j] = rng() % 53;
                matrix[j][i] = matrix[i][j];
            }
        }
        let inst = Instance::new(4, delivery, pickup, matrix).unwrap();
        let (routes, start) = if seed % 4 == 1 {
            (
                vec![vec![n + 2, 1, 2], vec![3, n + 1], vec![4, n + 3, n + 4]],
                Start {
                    window: vec![0, 1, 2],
                    from: 0,
                    to: 1,
                    block: vec![1],
                    displaced: vec![],
                    donor: vec![n + 2, 2],
                    receiver: vec![1, 3, n + 1],
                },
            )
        } else {
            let mut routes = vec![vec![1, 2, n + 2], vec![3, n + 1], vec![n + 3]];
            if n == 4 {
                routes[2] = vec![4, n + 3, n + 4];
            }
            let (block, donor, receiver) = if seed % 4 == 2 {
                (vec![1, 2], vec![n + 2], vec![1, 2])
            } else {
                (vec![1], vec![2, n + 2], vec![1, 3])
            };
            let displaced = if block.len() == 2 {
                vec![3, n + 1]
            } else {
                vec![n + 1]
            };
            (
                routes,
                Start {
                    window: vec![0, 1, 2],
                    from: 0,
                    to: 1,
                    block,
                    displaced,
                    donor,
                    receiver,
                },
            )
        };
        (inst, routes, start)
    }

    #[test]
    fn independent_tiny_traversals() {
        for seed in 0..1024 {
            let (inst, routes, start) = fixture(seed);
            let arm = if seed % 4 == 2 {
                "j"
            } else {
                ["j", "f", "l"][seed % 3]
            };
            let depth = if seed % 32 == 0 { 4 } else { 3 };
            let limits = Limits {
                depth,
                width: usize::MAX,
                pending: usize::MAX,
                states: usize::MAX,
                per_slot: usize::MAX,
            };
            let want = exhaustive(&inst, &routes, &start, arm, depth);
            let mut actual = BTreeSet::new();
            run(
                &inst,
                &routes,
                &start,
                arm,
                &mut Work::default(),
                None,
                limits,
                |orders, cost, _, _| {
                    assert_eq!(
                        inst.evaluate(
                            &orders
                                .iter()
                                .filter(|r| !r.is_empty())
                                .cloned()
                                .collect::<Vec<_>>()
                        )
                        .unwrap()
                        .cost,
                        cost
                    );
                    actual.insert((orders, cost));
                },
            );
            assert_eq!(actual, want, "seed {seed} arm {arm}");
        }
    }

    #[test]
    fn editable_receiver_witness() {
        let (inst, routes, start) = fixture(5);
        assert_eq!(inst.evaluate(&routes).unwrap().cost, 181);
        assert_eq!(inst.route_cost(&start.donor), None);
        let best = |arm| {
            let mut answer = None;
            repair(
                &inst,
                &routes,
                &start,
                arm,
                &mut Work::default(),
                |r, c, trace, _| {
                    if answer.as_ref().is_none_or(|(_, old, _)| c < *old) {
                        answer = Some((r, c, trace));
                    }
                },
            );
            answer.unwrap()
        };
        let (orders, joint, trace) = best("j");
        let (fixed_orders, fixed, _) = best("f");
        assert_eq!(joint, 147);
        assert_eq!(fixed, 204);
        assert_eq!(orders, vec![vec![4], vec![3, 1, 5, 2], vec![6, 7, 8]]);
        assert_eq!(fixed_orders[1], start.receiver);
        assert_eq!(
            trace,
            "0/None/[6];2/Some((6, 0))/[4];0/Some((4, 0))/[2];1/Some((2, 2))/[3];1/Some((3, 0))/[]"
        );
    }

    #[test]
    fn full_assignment_minima_bound_repair_minima() {
        fn visit(inst: &Instance, ids: &mut [usize], at: usize, best: &mut i128) {
            if at < ids.len() {
                for i in at..ids.len() {
                    ids.swap(at, i);
                    visit(inst, ids, at + 1, best);
                    ids.swap(at, i);
                }
                return;
            }
            for first in 0..=ids.len() {
                for second in first..=ids.len() {
                    let walks = [&ids[..first], &ids[first..second], &ids[second..]]
                        .map(|r| independent_walk(inst, r));
                    if walks.iter().all(|&(_, bad)| bad.is_none()) {
                        *best = (*best).min(walks.iter().map(|&(c, _)| c).sum());
                    }
                }
            }
        }

        let mut strict = 0;
        for seed in (0..16).step_by(2) {
            let (inst, routes, start) = fixture(seed);
            let mut exact = i128::MAX;
            let mut ids: Route = (1..=2 * inst.n()).collect();
            visit(&inst, &mut ids, 0, &mut exact);
            let repaired = exhaustive(&inst, &routes, &start, "j", 4)
                .into_iter()
                .map(|(_, c)| i128::from(c))
                .min()
                .unwrap();
            assert!(exact <= repaired, "seed {seed}");
            strict += usize::from(exact < repaired);
        }
        assert!(strict > 0);
    }

    #[test]
    fn ordered_walk_matches_full_rebuild() {
        for seed in 0..2048 {
            let (inst, routes, start) = fixture(seed);
            for route in routes.iter().chain([&start.donor, &start.receiver]) {
                let mut check = route.clone();
                for position in 0..=route.len() {
                    for id in 1..=2 * inst.n() {
                        check.insert(position, id);
                        let actual = walk(&inst, &check).unwrap();
                        assert_eq!(
                            (actual.cost, actual.violation),
                            independent_walk(&inst, &check)
                        );
                        check.remove(position);
                    }
                }
            }
        }
        let overflow = Instance::new(
            1,
            vec![0, 0],
            vec![0, 0],
            vec![vec![0, 0, 0], vec![0, 0, i64::MAX], vec![0, i64::MAX, 0]],
        )
        .unwrap();
        assert_eq!(
            walk(&overflow, &[1, 2, 3]).unwrap().cost,
            2 * i128::from(i64::MAX)
        );
        assert_eq!(overflow.route_cost(&[1, 2, 3]), None);
    }

    #[test]
    fn stopped_or_invalid_attempt_preserves_input() {
        let (inst, routes, mut start) = fixture(0);
        let original = routes.clone();
        let mut expired = Work {
            end: Some(Instant::now()),
            ..Work::default()
        };
        repair(&inst, &routes, &start, "j", &mut expired, |_, _, _, _| {
            panic!("expired")
        });
        assert!(expired.stopped);
        assert_eq!(expired.evaluations, 0);
        let mut capped = Work {
            max_eval: 4,
            ..Work::default()
        };
        repair(&inst, &routes, &start, "j", &mut capped, |_, _, _, _| {
            panic!("partial")
        });
        assert!(capped.stopped);
        assert_eq!(capped.evaluations, 4);
        start.displaced.push(start.displaced[0]);
        let mut invalid = Work::default();
        repair(&inst, &routes, &start, "j", &mut invalid, |_, _, _, _| {
            panic!("invalid")
        });
        assert_eq!(invalid.evaluations, 0);
        assert_eq!(routes, original);
    }
}
