use std::time::Instant;

use super::*;

const NEIGHBORS: usize = 28;

pub(super) struct Engine {
    rng: u64,
    iteration: u64,
    neighbors: Vec<Vec<usize>>,
    positions: Vec<usize>,
    tabu_until: Vec<u64>,
    tenure: u64,
    last_descent: u64,
}

impl Engine {
    pub(super) fn new(inst: &Instance, seed: u64) -> Self {
        Self {
            rng: seed,
            iteration: 0,
            neighbors: vec![Vec::new(); inst.n + 1],
            positions: vec![0; inst.n * 2 + 1],
            tabu_until: vec![0; inst.n * 2 + 1],
            tenure: 9,
            last_descent: 0,
        }
    }

    fn prepare_neighbors(&mut self, inst: &Instance, customer: usize) {
        let nearest = &mut self.neighbors[customer];
        if !nearest.is_empty() || inst.n == 1 {
            return;
        }
        let mut others: Vec<_> = (1..=inst.n).filter(|&other| other != customer).collect();
        let key = |&other: &usize| (inst.dist(customer, other), other);
        if others.len() > NEIGHBORS {
            others.select_nth_unstable_by_key(NEIGHBORS, key);
            others.truncate(NEIGHBORS);
        }
        others.sort_unstable_by_key(key);
        *nearest = others;
    }

    fn sample(&mut self, bound: usize) -> usize {
        self.rng = self.rng.wrapping_add(0x9e3779b97f4a7c15);
        let mut bits = self.rng;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((bits ^ (bits >> 31)) % bound as u64) as usize
    }

    pub(super) fn step(
        &mut self,
        inst: &Instance,
        current: &mut Solution,
        best_cost: i64,
        level: usize,
        end: Option<Instant>,
    ) -> bool {
        if inst.n == 0 || expired(end) {
            return false;
        }
        self.iteration += 1;
        let level = level.min(4);
        for (index, route) in current.routes.iter().enumerate() {
            for &node in route {
                self.positions[node] = index;
            }
        }
        let node = 1 + self.sample(inst.n * 2);
        self.prepare_neighbors(inst, customer(inst, node));
        let a = self.positions[node];
        let route = &current.routes[a];
        let anchor = route.iter().position(|&id| id == node).unwrap();
        if level > 0 && self.sample(7) < level {
            if let Some(candidate) = self.ruin(inst, current, a, node, level, end) {
                self.remember(
                    [node, counterpart(inst, node)],
                    candidate.cost < current.cost,
                );
                *current = candidate;
                return true;
            }
        }

        let mut targets = Vec::with_capacity(13);
        add_target(&mut targets, a, self.positions[counterpart(inst, node)]);
        let goal = 5 + 2 * level;
        for &nearby in &self.neighbors[customer(inst, node)] {
            add_target(&mut targets, a, self.positions[nearby]);
            add_target(&mut targets, a, self.positions[nearby + inst.n]);
            if targets.len() >= goal - 1 {
                break;
            }
        }
        if current.routes.len() > 1 {
            let random = self.sample(current.routes.len() - 1);
            add_target(&mut targets, a, random + usize::from(random >= a));
        }

        let mut moves = Candidates {
            current_cost: current.cost,
            best_cost,
            level,
            tabu_until: &self.tabu_until,
            iteration: self.iteration,
            selected: None,
        };
        let source = Profile::new(inst, route);
        let fragments = fragments(inst, route, anchor);
        within_route(inst, &source, a, anchor, &fragments, &mut moves, end);
        for &b in &targets {
            if expired(end) {
                break;
            }
            let target = Profile::new(inst, &current.routes[b]);
            between_routes(inst, &source, &target, a, b, &fragments, &mut moves, end);
        }
        if !expired(end) {
            join_pair(
                inst,
                current,
                &self.positions,
                a,
                node,
                &targets,
                &mut moves,
                end,
            );
        }
        let selected = moves.selected;

        if level == 0 && self.iteration % 7 == 0 && !expired(end) {
            let target_index = self.sample(targets.len().max(1));
            if let Some(&b) = targets.get(target_index) {
                let target_cost = selected.map_or(current.cost, |candidate| candidate.cost);
                let mut indices = [a, b, a];
                let mut count = 2;
                if self.iteration % 28 == 0 && targets.len() > 1 {
                    let index = self.sample(targets.len() - 1);
                    let c = targets[index + usize::from(index >= target_index)];
                    if current.routes[a].len() + current.routes[b].len() + current.routes[c].len()
                        <= 9
                    {
                        indices[2] = c;
                        count = 3;
                    }
                }
                let indices = &indices[..count];
                if let Some((routes, cost)) = repair(inst, current, indices, target_cost, end) {
                    self.remember([node, current.routes[b][0]], true);
                    for (&index, route) in indices.iter().zip(routes) {
                        current.routes[index] = route;
                    }
                    current.routes.retain(|route| !route.is_empty());
                    current.cost = cost;
                    debug_assert_eq!(inst.evaluate(&current.routes).map(|s| s.cost), Ok(cost));
                    return true;
                }
            }
        }

        let Some(candidate) = selected else {
            return false;
        };
        self.remember(candidate.anchors, candidate.cost < current.cost);
        candidate.apply(current);
        debug_assert_eq!(
            inst.evaluate(&current.routes).map(|s| s.cost),
            Ok(current.cost)
        );
        true
    }

    fn remember(&mut self, anchors: [usize; 2], improving: bool) {
        if improving {
            self.last_descent = self.iteration;
            self.tenure = self.tenure.saturating_sub(1).max(5);
        } else if self.iteration - self.last_descent > 30 {
            self.tenure = (self.tenure + 1).min(21);
        }
        for node in anchors {
            self.tabu_until[node] = self.iteration + self.tenure + self.sample(4) as u64;
        }
    }

    fn ruin(
        &mut self,
        inst: &Instance,
        current: &Solution,
        a: usize,
        anchor: usize,
        level: usize,
        end: Option<Instant>,
    ) -> Option<Solution> {
        let mut routes = current.routes.clone();
        let mut removed = Vec::new();
        let limit = 3 + 2 * level;
        let mut marked = vec![false; inst.n * 2 + 1];
        if routes[a].len() <= limit && self.sample(3) != 0 {
            removed.append(&mut routes[a]);
            for &node in &removed {
                marked[node] = true;
            }
        }
        let nearby = &self.neighbors[customer(inst, anchor)];
        let candidates = std::iter::once(customer(inst, anchor))
            .chain(nearby.iter().copied())
            .take(limit * 2)
            .collect::<Vec<_>>();
        let offset = self.sample(candidates.len());
        for &id in candidates
            .iter()
            .cycle()
            .skip(offset)
            .take(candidates.len())
        {
            if removed.len() >= limit || expired(end) {
                break;
            }
            let first = id + self.sample(2) * inst.n;
            for node in [first, counterpart(inst, first)] {
                if marked[node] {
                    continue;
                }
                let route = &mut routes[self.positions[node]];
                let at = route.iter().position(|&value| value == node).unwrap();
                if at > 0 && at + 1 < route.len() && forbidden(inst, route[at - 1], route[at + 1]) {
                    continue;
                }
                let removed_node = route.remove(at);
                if route_cost_or_empty(inst, route).is_none() {
                    route.insert(at, removed_node);
                    continue;
                }
                removed.push(removed_node);
                marked[removed_node] = true;
                if removed.len() >= limit || level < 3 {
                    break;
                }
            }
        }
        if removed.is_empty() || expired(end) {
            return None;
        }
        let mut blocks = Vec::with_capacity(removed.len());
        for node in removed {
            if marked[node] {
                let mate = counterpart(inst, node);
                if marked[mate] && self.sample(4) != 0 {
                    let delivery = customer(inst, node);
                    blocks.push(vec![delivery, delivery + inst.n]);
                    marked[mate] = false;
                } else {
                    blocks.push(vec![node]);
                }
                marked[node] = false;
            }
        }
        blocks.sort_unstable_by_key(|block| {
            let largest = block.iter().map(|&id| inst.q[id]).max().unwrap();
            (std::cmp::Reverse(largest), std::cmp::Reverse(block.len()))
        });
        let mut position = self.positions.clone();
        for block in blocks {
            if expired(end) {
                return None;
            }
            let id = customer(inst, block[0]);
            self.prepare_neighbors(inst, id);
            let mut nearby_routes = Vec::new();
            add_target(&mut nearby_routes, a, position[counterpart(inst, block[0])]);
            for &neighbor in &self.neighbors[id] {
                add_target(&mut nearby_routes, a, position[neighbor]);
                add_target(&mut nearby_routes, a, position[neighbor + inst.n]);
            }
            let mut best = None;
            let mut second = None;
            let block_summary = summarize(inst, &block);
            for route_index in nearby_routes {
                if expired(end) {
                    return None;
                }
                let route = &routes[route_index];
                if route.is_empty() {
                    continue;
                }
                let profile = Profile::new(inst, route);
                let base = profile.prefix[route.len()].route_cost(inst).unwrap();
                for at in 0..=route.len() {
                    let joined = profile.prefix[at]
                        .then(inst, block_summary)
                        .then(inst, profile.suffix[at]);
                    if let Some(cost) = joined.route_cost(inst) {
                        let insertion = (cost - base, route_index, at);
                        if best.is_none_or(|other| insertion < other) {
                            second = best;
                            best = Some(insertion);
                        } else if second.is_none_or(|other| insertion < other) {
                            second = Some(insertion);
                        }
                    }
                }
            }
            if let Some((_, index, at)) = if level >= 3 && self.sample(5) == 0 {
                second.or(best)
            } else {
                best
            } {
                for &node in &block {
                    position[node] = index;
                }
                routes[index].splice(at..at, block);
            } else {
                for &node in &block {
                    position[node] = routes.len();
                }
                routes.push(block);
            }
        }
        routes.retain(|route| !route.is_empty());
        if routes == current.routes {
            return None;
        }
        inst.evaluate(&routes).ok()
    }
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

fn add_target(targets: &mut Vec<usize>, source: usize, target: usize) {
    if source != target && !targets.contains(&target) {
        targets.push(target);
    }
}

fn customer(inst: &Instance, node: usize) -> usize {
    if node > inst.n {
        node - inst.n
    } else {
        node
    }
}

fn counterpart(inst: &Instance, node: usize) -> usize {
    if node > inst.n {
        node - inst.n
    } else {
        node + inst.n
    }
}

fn forbidden(inst: &Instance, left: usize, right: usize) -> bool {
    left > inst.n && left - inst.n == right
}

fn route_cost_or_empty(inst: &Instance, route: &[usize]) -> Option<i64> {
    if route.is_empty() {
        Some(0)
    } else {
        inst.route_cost(route)
    }
}

#[derive(Clone, Copy, Default)]
struct Segment {
    first: usize,
    last: usize,
    delivery: i128,
    change: i128,
    peak: i128,
    distance: i128,
    forbidden: bool,
}

impl Segment {
    fn one(inst: &Instance, node: usize) -> Self {
        let quantity = i128::from(inst.q[node]);
        let delivery = if node <= inst.n { quantity } else { 0 };
        let pickup = quantity - delivery;
        Self {
            first: node,
            last: node,
            delivery,
            change: pickup - delivery,
            peak: pickup,
            ..Self::default()
        }
    }

    fn then(self, inst: &Instance, rhs: Self) -> Self {
        if self.last == 0 {
            return rhs;
        }
        // A prefix entering the right segment carries the left segment's net change.
        if rhs.first == 0 {
            return self;
        }
        Self {
            first: self.first,
            last: rhs.last,
            delivery: self.delivery + rhs.delivery,
            change: self.change + rhs.change,
            peak: self.peak.max(self.change + rhs.peak),
            distance: self.distance + i128::from(inst.dist(self.last, rhs.first)) + rhs.distance,
            forbidden: self.forbidden || rhs.forbidden || forbidden(inst, self.last, rhs.first),
        }
    }

    fn route_cost(self, inst: &Instance) -> Option<i64> {
        if self.forbidden || self.delivery + self.peak > i128::from(inst.capacity) {
            return None;
        }
        if self.first == 0 {
            return Some(0);
        }
        i64::try_from(
            self.distance
                + i128::from(inst.dist(0, self.first))
                + i128::from(inst.dist(self.last, 0)),
        )
        .ok()
    }
}

fn summarize(inst: &Instance, segment: &[usize]) -> Segment {
    segment.iter().fold(Segment::default(), |summary, &node| {
        summary.then(inst, Segment::one(inst, node))
    })
}

struct Profile<'a> {
    nodes: &'a [usize],
    prefix: Vec<Segment>,
    suffix: Vec<Segment>,
}

impl<'a> Profile<'a> {
    fn new(inst: &Instance, nodes: &'a [usize]) -> Self {
        let mut prefix = Vec::with_capacity(nodes.len() + 1);
        prefix.push(Segment::default());
        let mut suffix = vec![Segment::default(); nodes.len() + 1];
        for (i, &node) in nodes.iter().enumerate() {
            prefix.push(prefix[i].then(inst, Segment::one(inst, node)));
        }
        for (i, &node) in nodes.iter().enumerate().rev() {
            suffix[i] = Segment::one(inst, node).then(inst, suffix[i + 1]);
        }
        Self {
            nodes,
            prefix,
            suffix,
        }
    }

    fn replace(&self, inst: &Instance, at: usize, length: usize, block: Segment) -> Segment {
        self.prefix[at]
            .then(inst, block)
            .then(inst, self.suffix[at + length])
    }

    fn cost(&self, inst: &Instance) -> i64 {
        self.prefix[self.nodes.len()].route_cost(inst).unwrap()
    }
}

#[derive(Clone, Copy)]
enum Movement {
    Exchange {
        from: usize,
        to: usize,
        start: usize,
        at: usize,
        outgoing: usize,
        incoming: usize,
    },
    Tail {
        first_route: usize,
        second_route: usize,
        first_cut: usize,
        second_cut: usize,
    },
    Reverse {
        route: usize,
        start: usize,
        end: usize,
    },
    Relocate {
        route: usize,
        start: usize,
        length: usize,
        at: usize,
    },
    Swap {
        route: usize,
        left: usize,
        right: usize,
    },
    Join {
        delivery_route: usize,
        pickup_route: usize,
        delivery_at: usize,
        pickup_at: usize,
        destination: usize,
        at: usize,
    },
}

#[derive(Clone, Copy)]
struct Candidate {
    cost: i64,
    anchors: [usize; 2],
    movement: Movement,
}

impl Candidate {
    fn apply(self, solution: &mut Solution) {
        let routes = &mut solution.routes;
        match self.movement {
            Movement::Exchange {
                from,
                to,
                start,
                at,
                outgoing,
                incoming,
            } => {
                let outgoing: Vec<_> = routes[from].drain(start..start + outgoing).collect();
                let incoming: Vec<_> = routes[to].splice(at..at + incoming, outgoing).collect();
                routes[from].splice(start..start, incoming);
            }
            Movement::Tail {
                first_route,
                second_route,
                first_cut,
                second_cut,
            } => {
                let first = routes[first_route].split_off(first_cut);
                let second = routes[second_route].split_off(second_cut);
                routes[first_route].extend(second);
                routes[second_route].extend(first);
            }
            Movement::Reverse { route, start, end } => routes[route][start..end].reverse(),
            Movement::Relocate {
                route,
                start,
                length,
                at,
            } => {
                let nodes: Vec<_> = routes[route].drain(start..start + length).collect();
                routes[route].splice(at..at, nodes);
            }
            Movement::Swap { route, left, right } => routes[route].swap(left, right),
            Movement::Join {
                delivery_route,
                pickup_route,
                delivery_at,
                pickup_at,
                destination,
                at,
            } => {
                let pickup_first = delivery_route == pickup_route && pickup_at > delivery_at;
                let (delivery, pickup) = if pickup_first {
                    let pickup = routes[pickup_route].remove(pickup_at);
                    (routes[delivery_route].remove(delivery_at), pickup)
                } else {
                    let delivery = routes[delivery_route].remove(delivery_at);
                    (delivery, routes[pickup_route].remove(pickup_at))
                };
                routes[destination].splice(at..at, [delivery, pickup]);
            }
        }
        routes.retain(|route| !route.is_empty());
        solution.cost = self.cost;
    }
}

struct Candidates<'a> {
    current_cost: i64,
    best_cost: i64,
    level: usize,
    tabu_until: &'a [u64],
    iteration: u64,
    selected: Option<Candidate>,
}

impl Candidates<'_> {
    fn consider(&mut self, delta: i128, anchors: [usize; 2], movement: Movement) {
        let Ok(cost) = i64::try_from(i128::from(self.current_cost) + delta) else {
            return;
        };
        if self.level == 0 && cost >= self.current_cost {
            return;
        }
        if self
            .selected
            .is_some_and(|candidate| cost >= candidate.cost)
        {
            return;
        }
        if self.level > 0
            && cost >= self.best_cost
            && anchors
                .iter()
                .any(|&node| self.tabu_until[node] > self.iteration)
        {
            return;
        }
        self.selected = Some(Candidate {
            cost,
            anchors,
            movement,
        });
    }
}

#[derive(Clone, Copy)]
struct Fragment {
    start: usize,
    length: usize,
    segment: Segment,
}

fn fragments(inst: &Instance, route: &[usize], anchor: usize) -> Vec<Fragment> {
    let mut fragments = Vec::with_capacity(6);
    for length in 1..=3 {
        if length > route.len() {
            break;
        }
        for start in anchor.saturating_sub(length - 1)..=anchor.min(route.len() - length) {
            if length == 3 && start != anchor && start + 2 != anchor {
                continue;
            }
            fragments.push(Fragment {
                start,
                length,
                segment: summarize(inst, &route[start..start + length]),
            });
        }
    }
    fragments
}

#[allow(clippy::too_many_arguments)]
fn within_route(
    inst: &Instance,
    profile: &Profile<'_>,
    route: usize,
    anchor: usize,
    fragments: &[Fragment],
    moves: &mut Candidates<'_>,
    end: Option<Instant>,
) {
    let nodes = profile.nodes;
    if nodes.len() < 2 {
        return;
    }
    let old = i128::from(profile.cost(inst));
    let single = Segment::one(inst, nodes[anchor]);
    for preceding in [true, false] {
        let length = if preceding {
            anchor
        } else {
            nodes.len() - anchor - 1
        };
        let mut reversed = single;
        let mut middle = Segment::default();
        for gap in 1..=length {
            if gap % 32 == 0 && expired(end) {
                return;
            }
            let i = if preceding {
                anchor - gap
            } else {
                anchor + gap
            };
            let start = i.min(anchor);
            let finish = i.max(anchor) + 1;
            let other = Segment::one(inst, nodes[i]);
            let (left, right) = if preceding {
                (single, other)
            } else {
                (other, single)
            };
            reversed = if preceding {
                reversed.then(inst, other)
            } else {
                other.then(inst, reversed)
            };
            if let Some(cost) = profile
                .replace(inst, start, finish - start, reversed)
                .route_cost(inst)
            {
                moves.consider(
                    i128::from(cost) - old,
                    [nodes[start], nodes[finish - 1]],
                    Movement::Reverse {
                        route,
                        start,
                        end: finish,
                    },
                );
            }
            if gap > 1 {
                let exchanged = left.then(inst, middle).then(inst, right);
                if let Some(cost) = profile
                    .replace(inst, start, finish - start, exchanged)
                    .route_cost(inst)
                {
                    moves.consider(
                        i128::from(cost) - old,
                        [nodes[anchor], nodes[i]],
                        Movement::Swap {
                            route,
                            left: anchor,
                            right: i,
                        },
                    );
                }
            }
            middle = if preceding {
                other.then(inst, middle)
            } else {
                middle.then(inst, other)
            };
        }
    }

    let mut scratch = Vec::with_capacity(nodes.len());
    for &block in fragments {
        let Fragment {
            start,
            length,
            segment,
        } = block;
        scratch.clear();
        scratch.extend_from_slice(&nodes[..start]);
        scratch.extend_from_slice(&nodes[start + length..]);
        let reduced = Profile::new(inst, &scratch);
        for at in 0..=reduced.nodes.len() {
            if at % 32 == 0 && expired(end) {
                return;
            }
            if at != start {
                if let Some(cost) = reduced.replace(inst, at, 0, segment).route_cost(inst) {
                    moves.consider(
                        i128::from(cost) - old,
                        [nodes[start], nodes[start + length - 1]],
                        Movement::Relocate {
                            route,
                            start,
                            length,
                            at,
                        },
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn between_routes(
    inst: &Instance,
    source: &Profile<'_>,
    target: &Profile<'_>,
    from: usize,
    to: usize,
    fragments: &[Fragment],
    moves: &mut Candidates<'_>,
    end: Option<Instant>,
) {
    let old = i128::from(source.cost(inst)) + i128::from(target.cost(inst));
    for &Fragment {
        start,
        length,
        segment,
    } in fragments
    {
        let reduced = source
            .replace(inst, start, length, Segment::default())
            .route_cost(inst);
        for at in 0..=target.nodes.len() {
            if at % 32 == 0 && expired(end) {
                return;
            }
            if let Some(base) = reduced {
                if let Some(other) = target.replace(inst, at, 0, segment).route_cost(inst) {
                    moves.consider(
                        i128::from(base) + i128::from(other) - old,
                        [segment.first, segment.last],
                        Movement::Exchange {
                            from,
                            to,
                            start,
                            at,
                            outgoing: length,
                            incoming: 0,
                        },
                    );
                }
            }
            for incoming in 1..=2.min(target.nodes.len() - at) {
                let block = summarize(inst, &target.nodes[at..at + incoming]);
                let new_source = source.replace(inst, start, length, block).route_cost(inst);
                let new_target = target.replace(inst, at, incoming, segment).route_cost(inst);
                if let (Some(left), Some(right)) = (new_source, new_target) {
                    moves.consider(
                        i128::from(left) + i128::from(right) - old,
                        [segment.first, block.first],
                        Movement::Exchange {
                            from,
                            to,
                            start,
                            at,
                            outgoing: length,
                            incoming,
                        },
                    );
                }
            }
            if length == 1 && (start != 0 || at != 0) {
                let left = source.prefix[start]
                    .then(inst, target.suffix[at])
                    .route_cost(inst);
                let right = target.prefix[at]
                    .then(inst, source.suffix[start])
                    .route_cost(inst);
                if let (Some(left), Some(right)) = (left, right) {
                    moves.consider(
                        i128::from(left) + i128::from(right) - old,
                        [
                            source.nodes[start],
                            target.nodes[at.min(target.nodes.len() - 1)],
                        ],
                        Movement::Tail {
                            first_route: from,
                            second_route: to,
                            first_cut: start,
                            second_cut: at,
                        },
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn join_pair(
    inst: &Instance,
    solution: &Solution,
    positions: &[usize],
    source: usize,
    anchor: usize,
    targets: &[usize],
    moves: &mut Candidates<'_>,
    end: Option<Instant>,
) {
    let delivery = customer(inst, anchor);
    let pickup = delivery + inst.n;
    let delivery_route = positions[delivery];
    let pickup_route = positions[pickup];
    let delivery_nodes = &solution.routes[delivery_route];
    let pickup_nodes = &solution.routes[pickup_route];
    let delivery_at = delivery_nodes
        .iter()
        .position(|&id| id == delivery)
        .unwrap();
    let pickup_at = pickup_nodes.iter().position(|&id| id == pickup).unwrap();
    let same_route = delivery_route == pickup_route;
    if same_route && delivery_at + 1 == pickup_at {
        return;
    }
    let old_delivery = i128::from(inst.route_cost(delivery_nodes).unwrap());
    let old_pickup = if same_route {
        0
    } else {
        i128::from(inst.route_cost(pickup_nodes).unwrap())
    };
    let delivery_without: Route = delivery_nodes
        .iter()
        .copied()
        .filter(|&id| id != delivery && id != pickup)
        .collect();
    let pickup_without: Route = if same_route {
        Vec::new()
    } else {
        pickup_nodes
            .iter()
            .copied()
            .filter(|&id| id != pickup)
            .collect()
    };
    let delivery_cost = route_cost_or_empty(inst, &delivery_without);
    let pickup_cost = route_cost_or_empty(inst, &pickup_without);
    let pair = summarize(inst, &[delivery, pickup]);
    for destination in std::iter::once(source).chain(targets.iter().copied()) {
        if expired(end) {
            return;
        }
        let (nodes, left, right, base) = if destination == delivery_route {
            (delivery_without.as_slice(), Some(0), pickup_cost, 0)
        } else if destination == pickup_route {
            (pickup_without.as_slice(), delivery_cost, Some(0), 0)
        } else {
            let route = &solution.routes[destination];
            (
                route.as_slice(),
                delivery_cost,
                pickup_cost,
                i128::from(inst.route_cost(route).unwrap()),
            )
        };
        let (Some(left), Some(right)) = (left, right) else {
            continue;
        };
        let offset = i128::from(left) + i128::from(right) - old_delivery - old_pickup - base;
        let profile = Profile::new(inst, nodes);
        for at in 0..=nodes.len() {
            if at % 32 == 0 && expired(end) {
                return;
            }
            if let Some(cost) = profile.replace(inst, at, 0, pair).route_cost(inst) {
                moves.consider(
                    i128::from(cost) + offset,
                    [delivery, pickup],
                    Movement::Join {
                        delivery_route,
                        pickup_route,
                        delivery_at,
                        pickup_at,
                        destination,
                        at,
                    },
                );
            }
        }
    }
}

fn repair(
    inst: &Instance,
    current: &Solution,
    indices: &[usize],
    threshold: i64,
    end: Option<Instant>,
) -> Option<(Vec<Route>, i64)> {
    let width: usize = indices
        .iter()
        .map(|&index| current.routes[index].len())
        .sum();
    if width > 6 + indices.len() {
        return None;
    }
    let nodes: Route = indices
        .iter()
        .flat_map(|&index| current.routes[index].iter().copied())
        .collect();
    let unchanged = i128::from(current.cost)
        - indices
            .iter()
            .map(|&index| i128::from(inst.route_cost(&current.routes[index]).unwrap()))
            .sum::<i128>();
    let capacity = i128::from(inst.capacity);
    let size = 1 << width;
    let full = size - 1;
    let mut loads = vec![(0i128, 0i128); size];
    for mask in 1..size {
        let i = mask.trailing_zeros() as usize;
        let previous = mask & (mask - 1);
        let quantity = i128::from(inst.q[nodes[i]]);
        let (delivery, pickup) = loads[previous];
        loads[mask] = if nodes[i] <= inst.n {
            (delivery + quantity, pickup)
        } else {
            (delivery, pickup + quantity)
        };
    }
    let mut costs = vec![i128::MAX; size * width];
    let mut previous = vec![u8::MAX; size * width];
    let mut bound = i128::from(threshold);
    let mut tours = vec![None; size];
    tours[0] = Some((Vec::new(), 0));
    for mask in 1..size {
        if expired(end) {
            return None;
        }
        let (delivery, pickup) = loads[mask];
        let (other_delivery, other_pickup) = loads[full ^ mask];
        let remaining_capacity = (indices.len() as i128 - 1) * capacity;
        if delivery.max(pickup) > capacity || other_delivery.max(other_pickup) > remaining_capacity
        {
            continue;
        }
        tours[mask] = optimal_tour(inst, &nodes, mask, &loads, &mut costs, &mut previous)
            .filter(|(_, cost)| unchanged + cost < bound);
    }
    let mut best = None;
    // Fix the first service in the left tour to visit each unordered partition once.
    for left in (1..size).step_by(2) {
        let Some((_, left_cost)) = tours[left] else {
            continue;
        };
        let remaining = full ^ left;
        let mut middle = remaining;
        let first_remaining = remaining & remaining.wrapping_neg();
        loop {
            let right = remaining ^ middle;
            if middle == remaining || middle & first_remaining != 0 {
                if let (Some((_, middle_cost)), Some((_, right_cost))) =
                    (&tours[middle], &tours[right])
                {
                    let cost = unchanged + left_cost + middle_cost + right_cost;
                    if cost < bound {
                        bound = cost;
                        best = Some([left, middle, right]);
                    }
                }
            }
            if indices.len() == 2 || middle == 0 {
                break;
            }
            middle = (middle - 1) & remaining;
        }
    }
    let routes = best?[..indices.len()]
        .iter()
        .map(|&mask| tours[mask].take().map_or_else(Vec::new, |(route, _)| route))
        .collect();
    Some((routes, i64::try_from(bound).unwrap()))
}

fn optimal_tour(
    inst: &Instance,
    nodes: &[usize],
    target: usize,
    loads: &[(i128, i128)],
    costs: &mut [i128],
    previous: &mut [u8],
) -> Option<(Route, i128)> {
    if target == 0 {
        return Some((Vec::new(), 0));
    }
    let width = nodes.len();
    let capacity = i128::from(inst.capacity);
    let initial = loads[target].0;
    let subsets = || {
        std::iter::successors(Some(target), |&subset| {
            (subset > 0).then(|| (subset - 1) & target)
        })
    };
    for subset in subsets() {
        costs[subset * width..(subset + 1) * width].fill(i128::MAX);
    }
    for i in bits(target) {
        let mask = 1 << i;
        if initial - loads[mask].0 + loads[mask].1 <= capacity {
            costs[mask * width + i] = i128::from(inst.dist(0, nodes[i]));
            previous[mask * width + i] = u8::MAX;
        }
    }
    for visited in 1..target {
        if visited & target != visited {
            continue;
        }
        for next in bits(target ^ visited) {
            let next_mask = visited | (1 << next);
            // For a fixed service set, the current load depends only on visited IDs.
            if initial - loads[next_mask].0 + loads[next_mask].1 > capacity {
                continue;
            }
            for last in bits(visited) {
                let base = costs[visited * width + last];
                if base == i128::MAX || forbidden(inst, nodes[last], nodes[next]) {
                    continue;
                }
                let cost = base + i128::from(inst.dist(nodes[last], nodes[next]));
                let index = next_mask * width + next;
                if cost < costs[index] {
                    costs[index] = cost;
                    previous[index] = last as u8;
                }
            }
        }
    }
    let (cost, mut last) = bits(target)
        .filter(|&i| costs[target * width + i] != i128::MAX)
        .map(|i| {
            (
                costs[target * width + i] + i128::from(inst.dist(nodes[i], 0)),
                i,
            )
        })
        .min()?;
    let mut route = Vec::with_capacity(target.count_ones() as usize);
    let mut visited = target;
    loop {
        route.push(nodes[last]);
        let prior = previous[visited * width + last];
        if prior == u8::MAX {
            break;
        }
        visited ^= 1 << last;
        last = usize::from(prior);
    }
    route.reverse();
    Some((route, cost))
}

fn bits(mut mask: usize) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let i = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(i)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Instance {
        Instance::new(
            12,
            vec![7, 2, 4, 8],
            vec![3, 8, 6, 2],
            vec![
                vec![0, 7, 6, 7, 3],
                vec![7, 0, 1, 8, 7],
                vec![6, 1, 0, 7, 6],
                vec![7, 8, 7, 0, 1],
                vec![3, 7, 6, 1, 0],
            ],
        )
        .unwrap()
    }

    #[test]
    fn segments_match_direct_evaluation_for_every_split() {
        let instance = example();
        fn check(instance: &Instance, nodes: &mut [usize], at: usize) {
            if at == nodes.len() {
                for length in 0..=nodes.len() {
                    for split in 0..=length {
                        let left = summarize(instance, &nodes[..split]);
                        let right = summarize(instance, &nodes[split..length]);
                        assert_eq!(
                            left.then(instance, right).route_cost(instance),
                            route_cost_or_empty(instance, &nodes[..length])
                        );
                    }
                }
                return;
            }
            for index in at..nodes.len() {
                nodes.swap(at, index);
                check(instance, nodes, at + 1);
                nodes.swap(at, index);
            }
        }
        check(&instance, &mut [1, 2, 3, 5, 6, 7], 0);
    }

    #[test]
    fn search_moves_maintain_feasibility_across_perturbations() {
        let instance = example();
        for seed in 0..5 {
            let mut engine = Engine::new(&instance, seed);
            let mut solution = instance.fallback();
            let mut best = solution.cost;
            for i in 0..70 {
                let level = i % 5;
                let old = solution.cost;
                let changed = engine.step(&instance, &mut solution, best, level, None);
                assert_eq!(instance.evaluate(&solution.routes).unwrap(), solution);
                if level == 0 && changed {
                    assert!(solution.cost < old);
                }
                best = best.min(solution.cost);
            }
            assert!(best < instance.fallback().cost);
        }
    }

    #[test]
    fn three_route_repair_matches_exhaustive_repartition() {
        fn enumerate(instance: &Instance, nodes: &mut [usize], at: usize, best: &mut i64) {
            if at < nodes.len() {
                for index in at..nodes.len() {
                    nodes.swap(at, index);
                    enumerate(instance, nodes, at + 1, best);
                    nodes.swap(at, index);
                }
                return;
            }
            for first in 0..=nodes.len() {
                for second in first..=nodes.len() {
                    if let (Some(left), Some(middle), Some(right)) = (
                        route_cost_or_empty(instance, &nodes[..first]),
                        route_cost_or_empty(instance, &nodes[first..second]),
                        route_cost_or_empty(instance, &nodes[second..]),
                    ) {
                        *best = (*best).min(left + middle + right);
                    }
                }
            }
        }

        let instance = example();
        let initial = instance.fallback();
        let mut nodes: Route = initial.routes[..3].iter().flatten().copied().collect();
        let mut expected = i64::MAX;
        enumerate(&instance, &mut nodes, 0, &mut expected);
        expected += instance.route_cost(&initial.routes[3]).unwrap();
        let (mut routes, cost) = repair(&instance, &initial, &[0, 1, 2], i64::MAX, None).unwrap();
        routes.retain(|route| !route.is_empty());
        routes.push(initial.routes[3].clone());
        assert_eq!(cost, expected);
        assert_eq!(instance.evaluate(&routes).unwrap().cost, expected);
    }
}
