use std::ops::Range;
use std::time::Instant;

use crate::vrpddp::{Instance, Route, Solution};

const MAX_STEPS: usize = 24;
const MAX_TARGETS_PER_STEP: usize = 24;
const MAX_NONIMPROVING_STEPS: usize = 6;

#[derive(Clone, Copy, Default)]
struct Position {
    slot: usize,
    index: usize,
}

impl Position {
    fn after(self) -> Self {
        Self {
            index: self.index + 1,
            ..self
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Split {
    Adjacent,
    SameRoute,
    DifferentRoutes,
}

fn split_label(delivery: Position, pickup: Position) -> Split {
    if delivery.slot != pickup.slot {
        Split::DifferentRoutes
    } else if delivery.index + 1 == pickup.index {
        Split::Adjacent
    } else {
        Split::SameRoute
    }
}

struct Shape {
    previous: Vec<usize>,
    next: Vec<usize>,
    splits: Vec<Split>,
}

#[derive(Clone, Copy)]
enum Target {
    Start(usize),
    Next(usize),
    Split(usize),
}

struct State {
    routes: Vec<Route>,
    costs: Vec<i64>,
    positions: Vec<Position>,
    cost: i64,
}

impl State {
    fn new(inst: &Instance, solution: &Solution) -> Option<Self> {
        let mut positions = vec![None; 2 * inst.n + 1];
        let mut costs = Vec::with_capacity(solution.routes.len());
        for (slot, route) in solution.routes.iter().enumerate() {
            costs.push(inst.route_cost(route)?);
            for (index, &node) in route.iter().enumerate() {
                if positions[node].replace(Position { slot, index }).is_some() {
                    return None;
                }
            }
        }
        positions[0] = Some(Position::default());
        let cost = costs
            .iter()
            .try_fold(0i64, |total, &cost| total.checked_add(cost))?;
        Some(Self {
            routes: solution.routes.clone(),
            costs,
            positions: positions.into_iter().collect::<Option<_>>()?,
            cost,
        })
    }

    fn shape(&self, n: usize) -> Shape {
        let mut previous = vec![0; 2 * n + 1];
        let mut next = vec![0; 2 * n + 1];
        for route in &self.routes {
            for pair in route.windows(2) {
                next[pair[0]] = pair[1];
                previous[pair[1]] = pair[0];
            }
        }
        let splits = (1..=n)
            .map(|delivery| split_label(self.positions[delivery], self.positions[delivery + n]))
            .collect();
        Shape {
            previous,
            next,
            splits,
        }
    }

    fn conflicts(&self, guide: &Shape, n: usize) -> Vec<Target> {
        let mut targets = Vec::new();
        for route in &self.routes {
            for (index, &node) in route.iter().enumerate() {
                if index != 0 && guide.previous[node] == 0 {
                    targets.push(Target::Start(node));
                }
                if route.get(index + 1).copied().unwrap_or(0) != guide.next[node] {
                    targets.push(Target::Next(node));
                }
            }
        }
        for delivery in 1..=n {
            if split_label(self.positions[delivery], self.positions[delivery + n])
                != guide.splits[delivery - 1]
            {
                targets.push(Target::Split(delivery));
            }
        }
        targets
    }

    fn apply(&mut self, candidate: Candidate) {
        self.cost = candidate.cost;
        for (edit, cost) in candidate.edits.into_iter().zip(candidate.route_costs) {
            for (index, &node) in edit.route.iter().enumerate() {
                self.positions[node] = Position {
                    slot: edit.slot,
                    index,
                };
            }
            // Keep existing slots stable, including routes emptied by an edit.
            if edit.slot == self.routes.len() {
                self.routes.push(edit.route);
                self.costs.push(cost);
            } else {
                self.routes[edit.slot] = edit.route;
                self.costs[edit.slot] = cost;
            }
        }
    }

    fn solution(&self) -> Solution {
        Solution {
            routes: self
                .routes
                .iter()
                .filter(|route| !route.is_empty())
                .cloned()
                .collect(),
            cost: self.cost,
        }
    }
}

struct Edit {
    slot: usize,
    route: Route,
}

struct Candidate {
    edits: Vec<Edit>,
    route_costs: Vec<i64>,
    cost: i64,
    reduction: usize,
}

struct Search<'a> {
    inst: &'a Instance,
    state: State,
    guide: Shape,
    projected: Vec<Option<Position>>,
    until: Instant,
}

impl Search<'_> {
    fn arc_disagreement(&self, route: &[usize]) -> usize {
        let start = route
            .first()
            .is_some_and(|&node| self.guide.previous[node] != 0);
        usize::from(start)
            + route
                .iter()
                .enumerate()
                .filter(|&(index, &node)| {
                    route.get(index + 1).copied().unwrap_or(0) != self.guide.next[node]
                })
                .count()
    }

    fn consider(&mut self, edits: Vec<Edit>, best: &mut Option<Candidate>) {
        if Instant::now() >= self.until {
            return;
        }
        let mut route_costs = Vec::with_capacity(edits.len());
        let mut cost = self.state.cost;
        for edit in &edits {
            cost -= self.state.costs.get(edit.slot).copied().unwrap_or(0);
        }
        for edit in &edits {
            let route_cost = if edit.route.is_empty() {
                0
            } else if let Some(route_cost) = self.inst.route_cost(&edit.route) {
                route_cost
            } else {
                return;
            };
            let Some(total) = cost.checked_add(route_cost) else {
                return;
            };
            cost = total;
            route_costs.push(route_cost);
        }
        if best.as_ref().is_some_and(|best| cost > best.cost) {
            return;
        }

        // Every changed arc belongs to a replaced route. A split label can
        // change only if at least one of its services lies in such a route.
        let mut before = 0;
        let mut after = 0;
        for edit in &edits {
            if let Some(old) = self.state.routes.get(edit.slot) {
                before += self.arc_disagreement(old);
            }
            after += self.arc_disagreement(&edit.route);
            for (index, &node) in edit.route.iter().enumerate() {
                self.projected[node] = Some(Position {
                    slot: edit.slot,
                    index,
                });
            }
        }
        let n = self.inst.n;
        for node in edits.iter().flat_map(|edit| edit.route.iter()).copied() {
            let delivery = if node <= n {
                node
            } else if self.projected[node - n].is_none() {
                node - n
            } else {
                continue;
            };
            let pickup = delivery + n;
            let old_delivery = self.state.positions[delivery];
            let old_pickup = self.state.positions[pickup];
            let guide_split = self.guide.splits[delivery - 1];
            before += usize::from(split_label(old_delivery, old_pickup) != guide_split);
            after += usize::from(
                split_label(
                    self.projected[delivery].unwrap_or(old_delivery),
                    self.projected[pickup].unwrap_or(old_pickup),
                ) != guide_split,
            );
        }
        for &node in edits.iter().flat_map(|edit| edit.route.iter()) {
            self.projected[node] = None;
        }
        if before <= after {
            return;
        }
        let reduction = before - after;
        if best
            .as_ref()
            .is_none_or(|best| cost < best.cost || reduction > best.reduction)
        {
            *best = Some(Candidate {
                edits,
                route_costs,
                cost,
                reduction,
            });
        }
    }

    fn relocate(
        &mut self,
        source: usize,
        block: Range<usize>,
        destination: Position,
        best: &mut Option<Candidate>,
    ) {
        if Instant::now() >= self.until {
            return;
        }
        let original = &self.state.routes[source];
        if source == destination.slot {
            if (block.start..=block.end).contains(&destination.index) {
                return;
            }
            let mut route = original.clone();
            let moved: Route = route.drain(block.clone()).collect();
            let index = if destination.index > block.end {
                destination.index - block.len()
            } else {
                destination.index
            };
            route.splice(index..index, moved);
            self.consider(
                vec![Edit {
                    slot: source,
                    route,
                }],
                best,
            );
        } else {
            let mut route = original.clone();
            let mut target = self
                .state
                .routes
                .get(destination.slot)
                .cloned()
                .unwrap_or_default();
            target.splice(destination.index..destination.index, route.drain(block));
            self.consider(
                vec![
                    Edit {
                        slot: source,
                        route,
                    },
                    Edit {
                        slot: destination.slot,
                        route: target,
                    },
                ],
                best,
            );
        }
    }

    fn move_service(&mut self, node: usize, destination: Position, best: &mut Option<Candidate>) {
        let source = self.state.positions[node];
        self.relocate(
            source.slot,
            source.index..source.index + 1,
            destination,
            best,
        );
    }

    fn move_guide_block(
        &mut self,
        node: usize,
        use_pickup_as_end: bool,
        destination: Position,
        best: &mut Option<Candidate>,
    ) {
        let n = self.inst.n;
        let delivery = match (use_pickup_as_end, node > n) {
            (true, true) => node - n,
            (false, false) => node,
            _ => return,
        };
        let start = self.state.positions[delivery];
        if self.guide.splits[delivery - 1] == Split::Adjacent
            && split_label(start, self.state.positions[delivery + n]) == Split::Adjacent
        {
            self.relocate(start.slot, start.index..start.index + 2, destination, best);
        }
    }

    fn exchange(&mut self, node: usize, other: Position, best: &mut Option<Candidate>) {
        if Instant::now() >= self.until {
            return;
        }
        let source = self.state.positions[node];
        let target = &self.state.routes[other.slot];
        if source.slot == other.slot || other.index >= target.len() {
            return;
        }
        let mut left = self.state.routes[source.slot].clone();
        let mut right = target.clone();
        std::mem::swap(&mut left[source.index], &mut right[other.index]);
        self.consider(
            vec![
                Edit {
                    slot: source.slot,
                    route: left,
                },
                Edit {
                    slot: other.slot,
                    route: right,
                },
            ],
            best,
        );
    }

    fn new_route(&self) -> Position {
        Position {
            slot: self.state.routes.len(),
            index: 0,
        }
    }

    fn cut(&mut self, at: Position, best: &mut Option<Candidate>) {
        let route = &self.state.routes[at.slot];
        if at.index == 0 || at.index == route.len() || Instant::now() >= self.until {
            return;
        }
        self.consider(
            vec![
                Edit {
                    slot: at.slot,
                    route: route[..at.index].to_vec(),
                },
                Edit {
                    slot: self.new_route().slot,
                    route: route[at.index..].to_vec(),
                },
            ],
            best,
        );
    }

    fn edge(&mut self, node: usize, next: usize, best: &mut Option<Candidate>) {
        let source = self.state.positions[node];
        if next == 0 {
            let end = Position {
                index: self.state.routes[source.slot].len(),
                ..source
            };
            self.move_service(node, end, best);
            self.move_guide_block(node, true, end, best);
            self.cut(source.after(), best);
            self.move_service(node, self.new_route(), best);
            return;
        }
        let target = self.state.positions[next];
        self.move_service(node, target, best);
        self.move_service(next, source.after(), best);
        self.move_guide_block(node, true, target, best);
        self.move_guide_block(next, false, source.after(), best);
        if target.index > 0 {
            self.exchange(
                node,
                Position {
                    index: target.index - 1,
                    ..target
                },
                best,
            );
        }
        self.exchange(next, source.after(), best);
    }

    fn start(&mut self, node: usize, best: &mut Option<Candidate>) {
        let source = self.state.positions[node];
        let start = Position { index: 0, ..source };
        self.move_service(node, start, best);
        self.move_guide_block(node, false, start, best);
        self.cut(source, best);
        self.move_service(node, self.new_route(), best);
    }

    fn align_split(&mut self, delivery: usize, best: &mut Option<Candidate>) {
        let pickup = delivery + self.inst.n;
        let d = self.state.positions[delivery];
        let p = self.state.positions[pickup];
        match self.guide.splits[delivery - 1] {
            Split::Adjacent => self.edge(delivery, pickup, best),
            Split::SameRoute => {
                // Try both route ends and one position on each side of the mate.
                for (node, mate) in [(delivery, p), (pickup, d)] {
                    let len = self.state.routes[mate.slot].len();
                    for index in [
                        0,
                        len,
                        mate.index.saturating_sub(1),
                        (mate.index + 2).min(len),
                    ] {
                        self.move_service(node, Position { index, ..mate }, best);
                    }
                }
            }
            Split::DifferentRoutes => {
                for (node, mate) in [(delivery, p), (pickup, d)] {
                    self.move_service(node, self.new_route(), best);
                    let previous = self.guide.previous[node];
                    let next = self.guide.next[node];
                    if previous != 0 && self.state.positions[previous].slot != mate.slot {
                        self.edge(previous, node, best);
                    }
                    if next != 0 && self.state.positions[next].slot != mate.slot {
                        self.edge(node, next, best);
                    }
                }
                self.cut(
                    Position {
                        index: d.index.max(p.index),
                        ..d
                    },
                    best,
                );
            }
        }
    }
}

fn sample(seed: &mut u64, bound: usize) -> usize {
    *seed = seed.wrapping_add(0x9e3779b97f4a7c15);
    let mut bits = *seed;
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((bits ^ (bits >> 31)) % bound as u64) as usize
}

pub(super) fn relink(
    inst: &Instance,
    from: &Solution,
    guide: &Solution,
    mut seed: u64,
    until: Instant,
) -> (Option<Solution>, usize) {
    if Instant::now() >= until || inst.n == 0 {
        return (None, 0);
    }
    let (Some(state), Some(guide_state)) = (State::new(inst, from), State::new(inst, guide)) else {
        return (None, 0);
    };
    let guide = guide_state.shape(inst.n);
    let mut disagreement = search_disagreement(&state, &guide, inst.n);
    let mut search = Search {
        inst,
        state,
        guide,
        projected: vec![None; 2 * inst.n + 1],
        until,
    };
    let mut steps = 0;
    let mut nonimproving = 0;
    let mut best: Option<Solution> = None;
    while steps < MAX_STEPS
        && nonimproving < MAX_NONIMPROVING_STEPS
        && disagreement > 0
        && Instant::now() < until
    {
        let mut targets = search.state.conflicts(&search.guide, inst.n);
        let mut selected = None;
        for _ in 0..targets.len().min(MAX_TARGETS_PER_STEP) {
            if Instant::now() >= until {
                break;
            }
            let index = sample(&mut seed, targets.len());
            match targets.swap_remove(index) {
                Target::Start(node) => search.start(node, &mut selected),
                Target::Next(node) => search.edge(node, search.guide.next[node], &mut selected),
                Target::Split(delivery) => search.align_split(delivery, &mut selected),
            }
        }
        if Instant::now() >= until {
            break;
        }
        let Some(selected) = selected else {
            break;
        };
        nonimproving = if selected.cost < search.state.cost {
            0
        } else {
            nonimproving + 1
        };
        disagreement -= selected.reduction;
        search.state.apply(selected);
        steps += 1;
        if disagreement > 0
            && best
                .as_ref()
                .is_none_or(|best| search.state.cost < best.cost)
        {
            best = Some(search.state.solution());
        }
    }
    (best, steps)
}

fn search_disagreement(state: &State, guide: &Shape, n: usize) -> usize {
    let current = state.shape(n);
    let extra_starts = (1..=2 * n)
        .filter(|&node| current.previous[node] == 0 && guide.previous[node] != 0)
        .count();
    let differing_successors = (1..=2 * n)
        .filter(|&node| current.next[node] != guide.next[node])
        .count();
    let differing_splits = (0..n)
        .filter(|&delivery| current.splits[delivery] != guide.splits[delivery])
        .count();
    extra_starts + differing_successors + differing_splits
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn instance() -> Instance {
        Instance::new(
            8,
            vec![2; 3],
            vec![2; 3],
            vec![
                vec![0, 2, 2, 2],
                vec![2, 0, 5, 5],
                vec![2, 5, 0, 5],
                vec![2, 5, 5, 0],
            ],
        )
        .unwrap()
    }

    #[test]
    fn records_a_feasible_intermediate_even_when_start_is_cheaper() {
        let inst = instance();
        let from = inst.fallback();
        let guide = inst
            .evaluate(&[vec![1, 5], vec![2, 6], vec![3, 4]])
            .unwrap();
        let (best, steps) = relink(
            &inst,
            &from,
            &guide,
            7,
            Instant::now() + Duration::from_secs(1),
        );
        let best = best.expect("a distinct feasible intermediate");
        assert!(steps >= 2);
        assert!(best.cost > from.cost);
        assert_eq!(inst.evaluate(&best.routes).unwrap(), best);
        let guide_shape = State::new(&inst, &guide).unwrap().shape(inst.n);
        let from_distance =
            search_disagreement(&State::new(&inst, &from).unwrap(), &guide_shape, inst.n);
        let best_distance =
            search_disagreement(&State::new(&inst, &best).unwrap(), &guide_shape, inst.n);
        assert!((1..from_distance).contains(&best_distance));
    }

    #[test]
    fn skips_overflowing_exchanges_and_can_continue_relinking() {
        let expensive = i64::MAX / 2 + 1;
        let inst = Instance::new(
            8,
            vec![2; 3],
            vec![2; 3],
            vec![
                vec![0, 1, 1, 1],
                vec![1, 0, expensive, 1],
                vec![1, expensive, 0, 1],
                vec![1, 1, 1, 0],
            ],
        )
        .unwrap();
        let from = inst
            .evaluate(&[vec![1, 2], vec![4], vec![5], vec![3, 6]])
            .unwrap();
        let guide = inst
            .evaluate(&[vec![1], vec![2], vec![4, 5], vec![3, 6]])
            .unwrap();
        let until = Instant::now() + Duration::from_secs(1);
        let mut search = Search {
            inst: &inst,
            state: State::new(&inst, &from).unwrap(),
            guide: State::new(&inst, &guide).unwrap().shape(inst.n),
            projected: vec![None; 2 * inst.n + 1],
            until,
        };
        let mut selected = None;
        search.edge(4, 5, &mut selected);
        assert!(selected.is_none());

        let (best, steps) = relink(&inst, &from, &guide, 7, until);
        let best = best.expect("relinking can drop the expensive edge before adding another");
        assert!(steps >= 2);
        assert!(best.cost < from.cost);
        assert_eq!(inst.evaluate(&best.routes).unwrap(), best);
    }

    #[test]
    fn route_order_and_expiration_do_not_create_steps() {
        let inst = instance();
        let from = inst.fallback();
        let mut guide = from.clone();
        guide.routes.reverse();
        let until = Instant::now() + Duration::from_secs(1);
        assert_eq!(relink(&inst, &from, &guide, 7, until), (None, 0));
        let guide = inst
            .evaluate(&[vec![1, 5], vec![2, 6], vec![3, 4]])
            .unwrap();
        assert_eq!(relink(&inst, &from, &guide, 7, Instant::now()), (None, 0));
    }
}
