//! Granular first-improvement search adapted from PyVRP search/{LocalSearch,
//! SearchSpace, PerturbationManager, Solution, Relocate, Swap, SwapTails}.

use std::time::Instant;

use super::rng::Rng;
use super::state::{trunc_penalty, Arcs, Loads, Model, Position, State};
use super::IlsTrace;
use crate::vrpddp::Route;

#[derive(Clone, Copy)]
enum Operator {
    RelocateOne,
    RelocateTwo,
    Swap11,
    Swap21,
    Swap22,
    SwapTails,
}

#[derive(Clone, Copy, Default)]
struct Part {
    route: usize,
    begin: usize,
    end: usize,
}

impl Part {
    fn new(route: usize, begin: usize, end: usize) -> Self {
        Self { route, begin, end }
    }
}

struct Patch {
    route: usize,
    parts: [Part; 5],
}

impl Patch {
    fn new<const N: usize>(route: usize, parts: [Part; N]) -> Self {
        let mut filled = [Part::default(); 5];
        filled[..N].copy_from_slice(&parts);
        Self {
            route,
            parts: filled,
        }
    }

    fn apply(&self, state: &State) -> Route {
        let mut nodes = Vec::with_capacity(self.parts.iter().map(|p| p.end - p.begin).sum());
        for p in self.parts.iter().filter(|p| p.begin != p.end) {
            nodes.extend_from_slice(&state.routes[p.route].nodes[p.begin..p.end]);
        }
        nodes
    }

    #[inline]
    fn penalty(
        &self,
        state: &State,
        model: &Model,
        coefficient: f64,
        trace: &mut IlsTrace,
    ) -> i128 {
        let mut summary = Loads::default();
        for p in self.parts.iter().filter(|p| p.begin != p.end) {
            let loads = state.routes[p.route].loads(p.begin, p.end, model);
            trace.fragment_queries += 1;
            trace.cached_fragments += 1;
            summary = summary.then(loads);
        }
        trunc_penalty(summary.excess(model), coefficient)
    }

    #[inline]
    fn distance_delta(&self, state: &State, model: &Model) -> i128 {
        let mut change = 0;
        let mut previous = 0;
        for p in self.parts.iter().filter(|p| p.begin != p.end) {
            let nodes = &state.routes[p.route].nodes;
            let old_previous = if p.begin == 0 { 0 } else { nodes[p.begin - 1] };
            if old_previous != previous {
                let first = nodes[p.begin];
                change += i128::from(model.inst.dist(previous, first))
                    - i128::from(model.inst.dist(old_previous, first));
            }
            previous = nodes[p.end - 1];
        }
        let old_last = state.routes[self.route].nodes.last().copied().unwrap_or(0);
        let return_arc = |last| {
            if last == 0 {
                0
            } else {
                i128::from(model.inst.dist(last, 0))
            }
        };
        change + return_arc(previous) - return_arc(old_last)
    }

    fn old_penalty(&self, state: &State, coefficient: f64) -> i128 {
        trunc_penalty(state.routes[self.route].score.excess, coefficient)
    }
}

struct Move {
    first: Patch,
    second: Option<Patch>,
}

impl Move {
    fn within(first: Patch) -> Self {
        Self {
            first,
            second: None,
        }
    }

    fn between(first: Patch, second: Patch) -> Self {
        Self {
            first,
            second: Some(second),
        }
    }

    #[inline]
    fn delta(&self, state: &State, model: &Model, coefficient: f64, trace: &mut IlsTrace) -> i128 {
        // Every activity and interior fragment arc is retained. Only the
        // boundaries change. If the change cannot improve even with both
        // proposed routes feasible, skip their load queries.
        let mut delta =
            self.first.distance_delta(state, model) - self.first.old_penalty(state, coefficient);
        if let Some(second) = &self.second {
            delta += second.distance_delta(state, model) - second.old_penalty(state, coefficient);
        }
        if delta < 0 {
            delta += self.first.penalty(state, model, coefficient, trace);
            if delta < 0 {
                if let Some(second) = &self.second {
                    delta += second.penalty(state, model, coefficient, trace);
                }
            }
        }
        delta
    }

    fn apply(&self, state: &mut State, model: &Model) {
        let first = self.first.apply(state);
        let second = self
            .second
            .as_ref()
            .map(|second| (second.route, second.apply(state)));
        state.set_routes(self.first.route, first, second, model);
    }
}

impl Operator {
    fn plan(self, state: &State, u: Position, vr: usize, v: usize) -> Option<Move> {
        match self {
            Self::RelocateOne => relocate(state, u, vr, v, 1),
            Self::RelocateTwo => relocate(state, u, vr, v, 2),
            Self::Swap11 => swap(state, u, vr, v, 1, 1),
            Self::Swap21 => swap(state, u, vr, v, 2, 1),
            Self::Swap22 => swap(state, u, vr, v, 2, 2),
            Self::SwapTails => swap_tails(state, u, vr, v),
        }
    }
}

// u is a zero-based node index. v counts the activities through the anchor,
// so v = 0 denotes the start depot.
#[inline]
fn relocate(state: &State, (ur, u): Position, vr: usize, v: usize, length: usize) -> Option<Move> {
    let ul = state.routes[ur].nodes.len();
    let vl = state.routes[vr].nodes.len();
    let end = u + length;
    if end > ul {
        return None;
    }
    let block = Part::new(ur, u, end);
    if ur != vr {
        return Some(Move::between(
            Patch::new(ur, [Part::new(ur, 0, u), Part::new(ur, end, ul)]),
            Patch::new(vr, [Part::new(vr, 0, v), block, Part::new(vr, v, vl)]),
        ));
    }

    let parts = if v < u {
        [
            Part::new(ur, 0, v),
            block,
            Part::new(ur, v, u),
            Part::new(ur, end, ul),
        ]
    } else if v > end {
        [
            Part::new(ur, 0, u),
            Part::new(ur, end, v),
            block,
            Part::new(ur, v, ul),
        ]
    } else {
        return None;
    };
    Some(Move::within(Patch::new(ur, parts)))
}

#[inline]
fn swap(
    state: &State,
    (ur, u): Position,
    vr: usize,
    v: usize,
    un: usize,
    vn: usize,
) -> Option<Move> {
    let v = v.checked_sub(1)?; // depot anchors cannot be swapped
    let source = &state.routes[ur].nodes;
    let target = &state.routes[vr].nodes;
    let ue = u + un;
    let ve = v + vn;
    if ue > source.len() || ve > target.len() || (un == vn && source[u] >= target[v]) {
        return None;
    }
    let ub = Part::new(ur, u, ue);
    let vb = Part::new(vr, v, ve);
    if ur != vr {
        return Some(Move::between(
            Patch::new(
                ur,
                [Part::new(ur, 0, u), vb, Part::new(ur, ue, source.len())],
            ),
            Patch::new(
                vr,
                [Part::new(vr, 0, v), ub, Part::new(vr, ve, target.len())],
            ),
        ));
    }
    // Overlapping and adjacent blocks are skipped by the pinned swap operators.
    let parts = if ue < v {
        [
            Part::new(ur, 0, u),
            vb,
            Part::new(ur, ue, v),
            ub,
            Part::new(ur, ve, source.len()),
        ]
    } else if ve < u {
        [
            Part::new(ur, 0, v),
            ub,
            Part::new(ur, ve, u),
            vb,
            Part::new(ur, ue, source.len()),
        ]
    } else {
        return None;
    };
    Some(Move::within(Patch::new(ur, parts)))
}

#[inline]
fn swap_tails(state: &State, (ur, u): Position, vr: usize, v: usize) -> Option<Move> {
    let ul = state.routes[ur].nodes.len();
    let vl = state.routes[vr].nodes.len();
    let end = u + 1;
    if ur == vr || (ur > vr && vl != 0) || (end == ul && v == vl) {
        return None;
    }
    Some(Move::between(
        Patch::new(ur, [Part::new(ur, 0, end), Part::new(vr, v, vl)]),
        Patch::new(vr, [Part::new(vr, 0, v), Part::new(ur, end, ul)]),
    ))
}

pub(super) struct Local {
    neighbours: Vec<Vec<usize>>,
    order: Vec<usize>,
    operators: Vec<Operator>,
    promising: Vec<bool>,
    last_test: Vec<u64>,
    last_update: Vec<u64>,
    stamp: u64,
    #[cfg(test)]
    cross_check: bool,
}

/// Marks an operator that `Operator::plan` would not build.
const NO_MOVE: i64 = i64::MAX;

/// The exact distance change of every operator for one candidate position,
/// indexed by `Operator`, or `NO_MOVE`.
///
/// `u` is the node index in route `ur`, and `v` counts the activities of
/// route `vr` through the anchor, as in `Operator::plan`. The closed forms
/// hold in one route too: `plan` only builds a move there when the changed
/// arcs are disjoint.
#[inline(always)]
fn distance_deltas(arcs: &Arcs, state: &State, (ur, u): Position, vr: usize, v: usize) -> [i64; 6] {
    let source = &state.routes[ur];
    let target = &state.routes[vr];
    let a = &source.padded[u + 1..u + 5];
    let b = &target.padded[v..v + 4];
    // pu x0 x1 n2 are the predecessor of u, u and its two successors.
    let (pu, x0, x1, n2) = (a[0], a[1], a[2], a[3]);
    // y0 is the anchor before the insertion gap, y1 and y2 follow it.
    let (ppv, y0, y1, y2) = (b[0], b[1], b[2], b[3]);
    let d = |from, to| arcs.get(from, to);

    let pu_x0 = d(pu, x0);
    let x0_x1 = d(x0, x1);
    let x1_n2 = d(x1, n2);
    let y0_y1 = d(y0, y1);
    let x0_y1 = d(x0, y1);
    let x1_y1 = d(x1, y1);
    let y0_x1 = d(y0, x1);
    let insert = d(y0, x0) - y0_y1;
    let exchange = d(pu, y0) - pu_x0 + d(ppv, x0) - d(ppv, y0);

    let same = ur == vr;
    let two = x1 != 0;
    let anchor = y0 != 0;
    let ordered = x0 < y0;
    let before = v < u;
    let pick = |valid: bool, delta: i64| if valid { delta } else { NO_MOVE };
    [
        pick(
            !same | before | (v > u + 1),
            d(pu, x1) - pu_x0 - x0_x1 + insert + x0_y1,
        ),
        pick(
            two & (!same | before | (v > u + 2)),
            d(pu, n2) - pu_x0 - x1_n2 + insert + x1_y1,
        ),
        pick(
            anchor & ordered & (!same | before | (v > u + 2)),
            exchange + y0_x1 - x0_x1 + x0_y1 - y0_y1,
        ),
        pick(
            anchor & two & (!same | before | (v > u + 3)),
            exchange + d(y0, n2) - x1_n2 + x1_y1 - y0_y1,
        ),
        pick(
            anchor & two & ordered & (y1 != 0) & (!same | (v + 1 < u) | (v > u + 3)),
            exchange + d(y1, n2) - x1_n2 + d(x1, y2) - d(y1, y2),
        ),
        pick(
            !same & !(ur > vr && !target.nodes.is_empty()) & ((x1 != 0) | (y1 != 0)),
            x0_y1 + y0_x1 - x0_x1 - y0_y1,
        ),
    ]
}

pub(super) fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|end| Instant::now() >= end)
}

impl Local {
    pub fn new(model: &Model, end: Option<Instant>) -> Option<Self> {
        Self::with_limit(model, end, 50)
    }

    pub fn with_limit(model: &Model, end: Option<Instant>, limit: usize) -> Option<Self> {
        let neighbours = neighbours(model, limit, end)?;
        let mut operators = vec![
            Operator::RelocateOne,
            Operator::RelocateTwo,
            Operator::Swap11,
            Operator::Swap21,
            Operator::Swap22,
        ];
        if model.inst.n() > 1 {
            operators.push(Operator::SwapTails);
        }
        Some(Self {
            neighbours,
            order: (1..=model.activities).collect(),
            operators,
            promising: vec![false; model.activities + 1],
            last_test: vec![0; model.activities + 1],
            last_update: vec![1; model.inst.n()],
            stamp: 1,
            #[cfg(test)]
            cross_check: false,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn improve(
        &mut self,
        model: &Model,
        state: &mut State,
        coefficient: f64,
        exhaustive: bool,
        rng: &mut Rng,
        end: Option<Instant>,
        trace: &mut IlsTrace,
    ) -> bool {
        if expired(end) {
            return false;
        }
        let count = 1 + rng.index(25);
        rng.shuffle(&mut self.order);
        rng.shuffle(&mut self.operators);
        state.compact();
        self.last_test.fill(0);
        self.last_update.fill(1);
        self.stamp = 1;
        self.promising.fill(exhaustive);

        if exhaustive {
            trace.full_scans += 1;
        } else {
            trace.restricted_scans += 1;
            self.perturb(model, state, coefficient, count);
        }

        loop {
            let start_stamp = self.stamp;
            for i in 0..self.order.len() {
                if expired(end) {
                    return false;
                }
                let u = self.order[i];
                if !self.promising[u] {
                    continue;
                }
                let tested = self.last_test[u];
                self.last_test[u] = self.stamp;
                for k in 0..self.neighbours[u].len() {
                    let v = self.neighbours[u][k];
                    let ur = state.positions[u].unwrap().0;
                    let (vr, pos) = state.positions[v].unwrap();
                    if self.last_update[ur] <= tested && self.last_update[vr] <= tested {
                        continue;
                    }
                    if self.try_moves(model, state, u, (vr, pos + 1), coefficient, trace) {
                        continue;
                    }
                    if pos == 0 {
                        self.try_moves(model, state, u, (vr, 0), coefficient, trace);
                    }
                }
                if let Some(route) = state.empty {
                    self.try_moves(model, state, u, (route, 0), coefficient, trace);
                }
            }
            if start_stamp == self.stamp {
                return true;
            }
        }
    }

    /// Whether any operator can still be accepted at this position. The
    /// load penalty of a proposed route is never negative, so a move whose
    /// distance change does not beat the current penalties cannot improve.
    #[inline(always)]
    fn promising(
        &self,
        arcs: &Arcs,
        state: &State,
        source: Position,
        (vr, v): Position,
        coefficient: f64,
    ) -> bool {
        let mut deltas = distance_deltas(arcs, state, source, vr, v);
        if self.operators.len() < deltas.len() {
            deltas[Operator::SwapTails as usize] = NO_MOVE;
        }
        let best = deltas.into_iter().fold(NO_MOVE, i64::min);
        let mut old = trunc_penalty(state.routes[source.0].score.excess, coefficient);
        if source.0 != vr {
            old += trunc_penalty(state.routes[vr].score.excess, coefficient);
        }
        best != NO_MOVE && i128::from(best) < old
    }

    #[inline]
    fn try_moves(
        &mut self,
        model: &Model,
        state: &mut State,
        u: usize,
        (vr, v): Position,
        coefficient: f64,
        trace: &mut IlsTrace,
    ) -> bool {
        trace.candidate_positions += 1;
        let source = state.positions[u].unwrap();
        if let Some(arcs) = &model.arcs {
            let promising = self.promising(arcs, state, source, (vr, v), coefficient);
            #[cfg(test)]
            if self.cross_check {
                let accepted = self.try_each(model, state, u, source, (vr, v), coefficient, trace);
                assert!(promising || !accepted, "the screen hid an improving move");
                return accepted;
            }
            if !promising {
                // Count what the operator loop would have attempted.
                for &operator in &self.operators {
                    trace.attempted_moves[operator as usize] += 1;
                }
                return false;
            }
        }
        self.try_each(model, state, u, source, (vr, v), coefficient, trace)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_each(
        &mut self,
        model: &Model,
        state: &mut State,
        #[cfg_attr(not(test), allow(unused_variables))] u: usize,
        source: Position,
        (vr, v): Position,
        coefficient: f64,
        trace: &mut IlsTrace,
    ) -> bool {
        for &operator in &self.operators {
            trace.attempted_moves[operator as usize] += 1;
            let Some(movement) = operator.plan(state, source, vr, v) else {
                continue;
            };
            let delta = movement.delta(state, model, coefficient, trace);
            if delta < 0 {
                trace.accepted_moves[operator as usize] += 1;
                #[cfg(test)]
                trace.events.push((
                    operator as usize,
                    u,
                    if v == 0 {
                        0
                    } else {
                        state.routes[vr].nodes[v - 1]
                    },
                    delta,
                ));
                self.mark(state, source.0, source.1 + 1);
                self.mark(state, vr, v);
                movement.apply(state, model);
                self.update(source.0, vr);
                return true;
            }
        }
        false
    }

    fn update(&mut self, first: usize, second: usize) {
        self.stamp += 1;
        self.last_update[first] = self.stamp;
        self.last_update[second] = self.stamp;
    }

    fn mark(&mut self, state: &State, route: usize, pos: usize) {
        let nodes = &state.routes[route].nodes;
        let start = pos.saturating_sub(2);
        let end = (pos + 1).min(nodes.len());
        for &node in &nodes[start..end] {
            self.promising[node] = true;
        }
    }

    fn perturb(&mut self, model: &Model, state: &mut State, coefficient: f64, count: usize) {
        let remove = self.removal_order(state, count);
        for node in remove {
            let (route, pos) = state.positions[node].unwrap();
            self.mark(state, route, pos + 1);
            let mut nodes = state.routes[route].nodes.clone();
            nodes.remove(pos);
            state.set(route, nodes, model);
        }

        for i in 0..self.order.len() {
            let node = self.order[i];
            if state.positions[node].is_some() {
                continue;
            }

            let (route, pos) = self.insertion(model, state, node, coefficient);
            let mut nodes = state.routes[route].nodes.clone();
            nodes.insert(pos, node);
            state.set(route, nodes, model);
            self.update(route, route);
            self.mark(state, route, pos + 1);
        }
    }

    fn removal_order(&self, state: &State, count: usize) -> Vec<usize> {
        let mut seen = vec![false; self.order.len() + 1];
        let mut remove = Vec::with_capacity(count);
        let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
        for &anchor in &self.order {
            groups.clear();
            for node in std::iter::once(anchor).chain(self.neighbours[anchor].iter().copied()) {
                if std::mem::replace(&mut seen[node], true) {
                    continue;
                }
                let route = state.positions[node].unwrap().0;
                if let Some((_, nodes)) = groups.iter_mut().find(|(group, _)| *group == route) {
                    nodes.push(node);
                } else {
                    groups.push((route, vec![node]));
                }
            }
            for (_, nodes) in groups.drain(..) {
                for node in nodes {
                    remove.push(node);
                    if remove.len() == count {
                        return remove;
                    }
                }
            }
        }
        remove
    }

    fn insertion(&self, model: &Model, state: &State, node: usize, coefficient: f64) -> Position {
        let delta = |(route, pos): Position| {
            let route = &state.routes[route];
            let proposed = route.prefix[pos]
                .then(model.atoms[node], model)
                .then(route.suffix[pos], model)
                .score(model);
            proposed.penalized(coefficient) - route.score.penalized(coefficient)
        };
        // This is the upstream order, with strict comparisons preserving the
        // first minimum: route zero's depot, neighbour anchors, empty route.
        let mut best = (0, 0);
        let mut cost = delta(best);
        for &other in &self.neighbours[node] {
            if let Some((route, pos)) = state.positions[other] {
                let candidate = (route, pos + 1);
                let new_cost = delta(candidate);
                if new_cost < cost {
                    best = candidate;
                    cost = new_cost;
                }
            }
        }
        if let Some(empty) = state.empty {
            if delta((empty, 0)) < cost {
                best = (empty, 0);
            }
        }
        best
    }
}

fn neighbours(model: &Model, limit: usize, end: Option<Instant>) -> Option<Vec<Vec<usize>>> {
    let mut result = Vec::with_capacity(model.activities + 1);
    result.push(Vec::new());
    let mut by_proximity = Vec::with_capacity(model.activities);
    for u in 1..=model.activities {
        if expired(end) {
            return None;
        }
        by_proximity.clear();
        by_proximity.extend((1..=model.activities).filter(|&v| u != v).map(|v| {
            // With zero duration cost and no time windows, proximity reduces
            // to the distance converted to double. The ID breaks ties in the
            // same order as PyVRP's stable sort of its original client IDs.
            (model.inst.dist(u, v) as f64, v)
        }));
        let by_cost = |left: &(f64, usize), right: &(f64, usize)| {
            left.0.total_cmp(&right.0).then(left.1.cmp(&right.1))
        };
        if by_proximity.len() > limit {
            by_proximity.select_nth_unstable_by(limit, by_cost);
            by_proximity.truncate(limit);
        }
        by_proximity.sort_unstable_by(by_cost);
        result.push(by_proximity.iter().map(|&(_, node)| node).collect());
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrpddp::{IlsMode, Instance};

    fn trace_instance() -> Instance {
        Instance::new(
            10,
            vec![2, 6, 3, 7, 5, 8, 4, 9, 1],
            vec![9, 2, 5, 1, 8, 3, 7, 4, 6],
            (0usize..=9)
                .map(|i| {
                    (0usize..=9)
                        .map(|j| {
                            if i == j {
                                0
                            } else {
                                (3 + (i * j * 7 + (i + j) * 13 + i.abs_diff(j) * 5) % 53) as i64
                            }
                        })
                        .collect()
                })
                .collect(),
        )
        .unwrap()
    }

    #[test]
    fn pinned_reference_initial_trace() {
        // Reference: PyVRP 0.14.1, default supported operators, Xorshift128
        // seed 530, the same distance matrix, and exhaustive max-penalty search.
        for (mode, random, expected, trials, placements) in [
            (
                IlsMode::Joint,
                vec![
                    vec![1],
                    vec![6],
                    vec![4],
                    vec![3],
                    vec![8],
                    vec![7],
                    vec![2],
                    vec![5],
                    vec![9],
                ],
                vec![
                    vec![4, 1],
                    vec![2, 3],
                    vec![8],
                    vec![7],
                    vec![5],
                    vec![6, 9],
                ],
                1101,
                3,
            ),
            (
                IlsMode::Separate,
                vec![
                    vec![1, 13],
                    vec![12, 15],
                    vec![11, 5],
                    vec![8, 14],
                    vec![7, 6],
                    vec![4, 18],
                    vec![10, 16],
                    vec![2, 17],
                    vec![3, 9],
                ],
                vec![
                    vec![4, 13, 10],
                    vec![6, 15],
                    vec![8, 17, 9, 18],
                    vec![3, 5, 14],
                    vec![7, 16],
                    vec![1, 2, 11, 12],
                ],
                7440,
                21,
            ),
        ] {
            let instance = trace_instance();
            let model = Model::new(&instance, mode);
            let mut rng = Rng::new(530);
            let mut search = Local::new(&model, None).unwrap();
            let mut state = State::random(&model, &mut rng);
            let routes = |state: &State| -> Vec<Route> {
                state
                    .routes
                    .iter()
                    .filter(|p| !p.nodes.is_empty())
                    .map(|p| p.nodes.clone())
                    .collect()
            };
            assert_eq!(routes(&state), random);
            let mut trace = IlsTrace::default();
            assert!(search.improve(&model, &mut state, 100_000.0, true, &mut rng, None, &mut trace));
            assert_eq!(routes(&state), expected, "{mode:?} {:?}", trace.events);
            assert_eq!(
                trace.attempted_moves.iter().sum::<u64>(),
                trials,
                "{mode:?}"
            );
            assert_eq!(
                trace.accepted_moves.iter().sum::<u64>(),
                placements,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn pinned_reference_controller_trace() {
        // Initial best, later feasible best events, and first penalty batch
        // from the reference controller's callbacks at a fixed work budget.
        let instance = trace_instance();
        for (mode, best, events) in [
            (IlsMode::Joint, 327, vec![(0, 327)]),
            (IlsMode::Separate, 274, vec![(0, 291), (2, 274)]),
        ] {
            let outcome =
                super::super::run(&instance, mode, 530, 510, None, &instance.fallback(), 0)
                    .unwrap();
            assert_eq!(outcome.best.cost, best);
            let actual = outcome
                .trace
                .best_events
                .iter()
                .map(|&(iter, _, cost)| (iter, cost))
                .collect::<Vec<_>>();
            assert_eq!(actual, events);
            assert_eq!(
                outcome.trace.penalty_updates,
                vec![(500, (0.1 + (100_000.0 - 0.1) / 2.0) * 0.90, 500)]
            );
        }
    }

    #[test]
    fn granular_neighbours_preserve_colocation_and_id_ties() {
        let n = 31;
        let instance =
            Instance::new(4, vec![1; n], vec![1; n], vec![vec![0; n + 1]; n + 1]).unwrap();
        let model = Model::new(&instance, IlsMode::Separate);
        let neighbours = neighbours(&model, 50, None).unwrap();
        assert_eq!(neighbours[1], (2..=51).collect::<Vec<_>>());
        assert_eq!(
            neighbours[32],
            (1..=51).filter(|&v| v != 32).collect::<Vec<_>>()
        );
        assert_eq!(neighbours[62], (1..=50).collect::<Vec<_>>());
    }

    fn scattered(customers: usize, seed: u64) -> Instance {
        let mut rng = Rng::new(seed);
        let points: Vec<(i64, i64)> = (0..=customers)
            .map(|_| (rng.index(200) as i64, rng.index(200) as i64))
            .collect();
        let distance = points
            .iter()
            .map(|a| {
                points
                    .iter()
                    .map(|b| (a.0 - b.0).abs() + (a.1 - b.1).abs())
                    .collect()
            })
            .collect();
        let demand = |rng: &mut Rng| (0..customers).map(|_| 1 + rng.index(5) as i64).collect();
        Instance::new(14, demand(&mut rng), demand(&mut rng), distance).unwrap()
    }

    const ALL: [Operator; 6] = [
        Operator::RelocateOne,
        Operator::RelocateTwo,
        Operator::Swap11,
        Operator::Swap21,
        Operator::Swap22,
        Operator::SwapTails,
    ];

    #[test]
    fn screen_distances_match_every_planned_move() {
        let mut rng = Rng::new(4127);
        let mut planned = [0usize; 6];
        let mut refused = [0usize; 6];
        for (instance, mode) in [
            (trace_instance(), IlsMode::Joint),
            (trace_instance(), IlsMode::Separate),
            (scattered(23, 5), IlsMode::Joint),
            (scattered(23, 6), IlsMode::Separate),
        ] {
            let model = Model::new(&instance, mode);
            let arcs = model.arcs.as_ref().unwrap();
            let mut ids = (1..=model.activities).collect::<Vec<_>>();
            for _ in 0..120 {
                rng.shuffle(&mut ids);
                let route_len = 2 + rng.index(8);
                let routes = ids.chunks(route_len).map(<[usize]>::to_vec).collect();
                let state = State::new(&model, routes);
                for _ in 0..2_000 {
                    let u = state.positions[1 + rng.index(model.activities)].unwrap();
                    // Half of the samples stay in the source route.
                    let vr = if rng.index(2) == 0 {
                        u.0
                    } else {
                        rng.index(instance.n())
                    };
                    let v = rng.index(state.routes[vr].nodes.len() + 1);
                    let deltas = distance_deltas(arcs, &state, u, vr, v);
                    for operator in ALL {
                        let Some(movement) = operator.plan(&state, u, vr, v) else {
                            assert_eq!(deltas[operator as usize], NO_MOVE);
                            refused[operator as usize] += 1;
                            continue;
                        };
                        let expected = movement.first.distance_delta(&state, &model)
                            + movement
                                .second
                                .as_ref()
                                .map_or(0, |patch| patch.distance_delta(&state, &model));
                        assert_eq!(i128::from(deltas[operator as usize]), expected);
                        planned[operator as usize] += 1;
                    }
                }
            }
        }
        assert!(planned.iter().all(|&count| count >= 10_000), "{planned:?}");
        assert!(refused.iter().all(|&count| count >= 10_000), "{refused:?}");
    }

    #[test]
    fn screen_distances_hold_for_loops_and_tiny_instances() {
        // Nonzero diagonal entries are the arc between the two services of
        // one customer in the separate encoding. The depot loop is never
        // travelled. Every position of every small state is enumerated.
        let mut rng = Rng::new(86243);
        let mut planned = 0usize;
        for customers in 1..=6 {
            for _ in 0..12 {
                let size = customers + 1;
                let mut distance = vec![vec![0i64; size]; size];
                for from in 0..size {
                    for to in from..size {
                        let length = 1 + rng.index(60) as i64;
                        distance[from][to] = length;
                        distance[to][from] = length;
                    }
                }
                let demand =
                    |rng: &mut Rng| (0..customers).map(|_| 1 + rng.index(3) as i64).collect();
                let instance =
                    Instance::new(4, demand(&mut rng), demand(&mut rng), distance).unwrap();
                for mode in [IlsMode::Joint, IlsMode::Separate] {
                    let model = Model::new(&instance, mode);
                    let arcs = model.arcs.as_ref().unwrap();
                    let mut ids = (1..=model.activities).collect::<Vec<_>>();
                    for _ in 0..6 {
                        rng.shuffle(&mut ids);
                        let per_route = model.activities.div_ceil(customers);
                        let route_len = per_route + rng.index(model.activities);
                        let routes = ids.chunks(route_len).map(<[usize]>::to_vec).collect();
                        let state = State::new(&model, routes);
                        for node in 1..=model.activities {
                            let u = state.positions[node].unwrap();
                            for vr in 0..instance.n() {
                                for v in 0..=state.routes[vr].nodes.len() {
                                    let deltas = distance_deltas(arcs, &state, u, vr, v);
                                    for operator in ALL {
                                        let expected =
                                            operator.plan(&state, u, vr, v).map(|movement| {
                                                movement.first.distance_delta(&state, &model)
                                                    + movement.second.as_ref().map_or(0, |patch| {
                                                        patch.distance_delta(&state, &model)
                                                    })
                                            });
                                        let actual = deltas[operator as usize];
                                        assert_eq!(
                                            expected,
                                            (actual != NO_MOVE).then_some(i128::from(actual)),
                                        );
                                        planned += usize::from(expected.is_some());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(planned >= 20_000, "{planned}");
    }

    fn descend(
        model: &Model,
        seed: u64,
        cross_check: bool,
    ) -> (Vec<Vec<Route>>, [u64; 6], [u64; 6], u64, u64) {
        let mut rng = Rng::new(seed);
        let mut search = Local::new(model, None).unwrap();
        search.cross_check = cross_check;
        let mut state = State::random(model, &mut rng);
        let mut trace = IlsTrace::default();
        let mut visited = Vec::new();
        // Low coefficients keep overloaded routes, which exercises the old
        // penalty terms of the screen.
        for (round, coefficient) in [100_000.0, 0.1, 1.25, 7.5, 100_000.0, 0.4, 40.0, 3.0]
            .into_iter()
            .cycle()
            .take(400)
            .enumerate()
        {
            assert!(search.improve(
                model,
                &mut state,
                coefficient,
                round % 8 == 0,
                &mut rng,
                None,
                &mut trace,
            ));
            visited.push(
                state
                    .routes
                    .iter()
                    .filter(|profile| !profile.nodes.is_empty())
                    .map(|profile| profile.nodes.clone())
                    .collect(),
            );
        }
        (
            visited,
            trace.attempted_moves,
            trace.accepted_moves,
            trace.candidate_positions,
            trace.fragment_queries,
        )
    }

    #[test]
    fn screen_never_hides_an_improving_move() {
        for (instance, mode, seed) in [
            (scattered(31, 11), IlsMode::Separate, 530),
            (scattered(47, 12), IlsMode::Joint, 71),
            (trace_instance(), IlsMode::Separate, 1279),
        ] {
            let model = Model::new(&instance, mode);
            assert!(model.arcs.is_some());
            let (_, _, accepted, ..) = descend(&model, seed, true);
            assert!(accepted.iter().sum::<u64>() > 1_000);
        }
    }

    #[test]
    fn screen_leaves_states_and_counters_unchanged() {
        for (instance, mode, seed) in [
            (scattered(31, 21), IlsMode::Separate, 530),
            (scattered(47, 22), IlsMode::Joint, 71),
            (scattered(2, 23), IlsMode::Separate, 9),
            (trace_instance(), IlsMode::Joint, 1279),
        ] {
            let screened = Model::new(&instance, mode);
            let mut plain = Model::new(&instance, mode);
            plain.arcs = None;
            assert_eq!(
                descend(&screened, seed, false),
                descend(&plain, seed, false)
            );
        }
    }

    #[test]
    fn screen_is_withheld_when_a_sum_could_overflow() {
        let wide = |distance: i64| {
            Instance::new(
                2,
                vec![1, 1],
                vec![1, 1],
                vec![vec![0, 1, 1], vec![1, 0, distance], vec![1, distance, 0]],
            )
            .unwrap()
        };
        let near = wide((1 << 58) - 1);
        let far = wide(1 << 58);
        assert!(Model::new(&near, IlsMode::Separate).arcs.is_some());
        assert!(Model::new(&far, IlsMode::Separate).arcs.is_none());
        // 2,047 customers fill the largest table that is still built.
        assert_eq!(Arcs::MAX_CELLS, 2_048 * 2_048);
        let outcome =
            super::super::run(&far, IlsMode::Separate, 13, 50, None, &far.fallback(), 0).unwrap();
        assert_eq!(outcome.best, far.evaluate(&outcome.best.routes).unwrap());
    }

    #[test]
    fn sampled_moves_match_load_and_distance_replay() {
        use super::super::tests::replay;

        let instance = trace_instance();
        let mut rng = Rng::new(1279);
        let mut checked = [0usize; 6];
        let operators = [
            Operator::RelocateOne,
            Operator::RelocateTwo,
            Operator::Swap11,
            Operator::Swap21,
            Operator::Swap22,
            Operator::SwapTails,
        ];
        let mut trace = IlsTrace::default();
        for mode in [IlsMode::Joint, IlsMode::Separate] {
            let model = Model::new(&instance, mode);
            let mut ids = (1..=model.activities).collect::<Vec<_>>();
            for _ in 0..200 {
                rng.shuffle(&mut ids);
                let route_len = 2 + rng.index(6);
                let routes = ids.chunks(route_len).map(<[usize]>::to_vec).collect();
                let state = State::new(&model, routes);
                for trial in 0..1_000 {
                    let u = state.positions[1 + rng.index(model.activities)].unwrap();
                    let vr = rng.index(instance.n());
                    let v = rng.index(state.routes[vr].nodes.len() + 1);
                    let i = rng.index(operators.len());
                    let Some(movement) = operators[i].plan(&state, u, vr, v) else {
                        continue;
                    };
                    checked[i] += 1;
                    let coefficient =
                        [0.1, 0.49999999999999, 1.25, 50_000.045, 100_000.0][trial % 5];
                    let mut predicted_distance = 0;
                    let mut direct_distance = 0;
                    let mut direct_delta = 0;
                    for patch in std::iter::once(&movement.first).chain(movement.second.iter()) {
                        let original = replay(&instance, mode, &state.routes[patch.route].nodes);
                        let proposed = replay(&instance, mode, &patch.apply(&state));
                        predicted_distance += patch.distance_delta(&state, &model);
                        direct_distance += proposed.distance - original.distance;
                        direct_delta +=
                            proposed.penalized(coefficient) - original.penalized(coefficient);
                    }
                    assert_eq!(predicted_distance, direct_distance);
                    let delta = movement.delta(&state, &model, coefficient, &mut trace);
                    assert_eq!(delta < 0, direct_delta < 0);
                    if delta < 0 {
                        assert_eq!(delta, direct_delta);
                        let mut moved = state.clone();
                        movement.apply(&mut moved, &model);
                        let score_change = moved.score().penalized(coefficient)
                            - state.score().penalized(coefficient);
                        assert_eq!(score_change, direct_delta);
                        for (route, profile) in moved.routes.iter().enumerate() {
                            for (pos, &node) in profile.nodes.iter().enumerate() {
                                assert_eq!(moved.positions[node], Some((route, pos)));
                            }
                        }
                    }
                }
            }
        }
        assert!(checked.iter().sum::<usize>() >= 100_000, "{checked:?}");
        assert!(checked.iter().all(|&count| count >= 1_000), "{checked:?}");
    }
}
