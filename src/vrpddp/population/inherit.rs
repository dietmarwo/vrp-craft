use std::time::Instant;

use crate::vrpddp::{Instance, Route, Solution};

const MAX_INHERITED_ROUTES: usize = 4;
const MAX_EJECTIONS: usize = 4;

struct Rng(u64);

impl Rng {
    fn index(&mut self, upper: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((bits ^ (bits >> 31)) % upper as u64) as usize
    }
}

pub(super) fn inherit(
    inst: &Instance,
    a: &Solution,
    b: &Solution,
    seed: u64,
    until: Instant,
) -> Option<Solution> {
    let search = Repair { inst, until };
    if search.expired() || a.routes.is_empty() || b.routes.is_empty() {
        return None;
    }
    let mut rng = Rng(seed);
    let mut routes = search.inherited_routes(a, &mut rng)?;
    let protected = routes.len();
    let mut pending = search.residual(b, &mut routes, &mut rng)?;

    // Alternate which members of broken pairs get placed first.
    for index in (1..pending.len()).rev() {
        pending.swap(index, rng.index(index + 1));
    }
    for mut block in pending {
        if search.expired() {
            return None;
        }
        if block.len() == 1 {
            search.insert(&mut routes, &block, protected)?;
            continue;
        }
        let mut joint = routes.clone();
        let joint_cost = search.insert(&mut joint, &block, protected);
        if rng.index(2) == 0 {
            block.swap(0, 1);
        }
        let mut separate = routes.clone();
        let separate_cost = search
            .insert(&mut separate, &block[..1], protected)
            .and_then(|first| {
                search
                    .insert(&mut separate, &block[1..], protected)
                    .map(|second| first + second)
            });
        routes = match (joint_cost, separate_cost) {
            (Some(joint_cost), Some(separate_cost)) if separate_cost < joint_cost => separate,
            (Some(_), _) => joint,
            (_, Some(_)) => separate,
            _ => return None,
        };
    }

    if rng.index(3) == 0 || same_routes(&routes, &a.routes) || same_routes(&routes, &b.routes) {
        if let Some(mutated) = search.mutate(&routes, &mut rng) {
            if let Some(child) = search.checked_solution(&mutated) {
                return Some(child);
            }
        }
    }
    search.checked_solution(&routes)
}

fn same_routes(a: &[Route], b: &[Route]) -> bool {
    a.len() == b.len() && a.iter().all(|route| b.contains(route))
}

struct Repair<'a> {
    inst: &'a Instance,
    until: Instant,
}

struct Placement {
    index: usize,
    route: Route,
    delta: i128,
}

impl Placement {
    fn apply(self, routes: &mut Vec<Route>) -> i128 {
        if self.index == routes.len() {
            routes.push(self.route);
        } else {
            routes[self.index] = self.route;
        }
        self.delta
    }
}

impl Repair<'_> {
    fn expired(&self) -> bool {
        Instant::now() >= self.until
    }

    fn checked_solution(&self, routes: &[Route]) -> Option<Solution> {
        if self.expired() {
            return None;
        }
        let evaluated = self.inst.evaluate(routes).ok()?;
        (!self.expired()).then_some(evaluated)
    }

    fn inherited_routes(&self, parent: &Solution, rng: &mut Rng) -> Option<Vec<Route>> {
        let center = rng.index(parent.routes.len());
        let anchor = *parent.routes[center].get(rng.index(parent.routes[center].len().max(1)))?;
        let mut nearby = Vec::with_capacity(parent.routes.len() - 1);
        for (index, route) in parent.routes.iter().enumerate() {
            if self.expired() {
                return None;
            }
            if index != center {
                let distance = route
                    .iter()
                    .map(|&node| self.inst.dist(anchor, node))
                    .min()?;
                nearby.push((distance, index));
            }
        }
        nearby.sort_unstable();
        let limit = parent.routes.len().div_ceil(2).min(MAX_INHERITED_ROUTES);
        let count = rng.index(limit);
        let mut routes = vec![parent.routes[center].clone()];
        routes.extend(
            nearby
                .into_iter()
                .take(count)
                .map(|(_, index)| parent.routes[index].clone()),
        );
        Some(routes)
    }

    fn residual(
        &self,
        parent: &Solution,
        routes: &mut Vec<Route>,
        rng: &mut Rng,
    ) -> Option<Vec<Route>> {
        let n = self.inst.n;
        let mut inherited = vec![false; 2 * n + 1];
        for &node in routes.iter().flatten() {
            inherited[node] = true;
        }
        let mut pending = vec![false; 2 * n + 1];
        for delivery in 1..=n {
            let pickup = delivery + n;
            pending[delivery] = !inherited[delivery] && inherited[pickup];
            pending[pickup] = !inherited[pickup] && inherited[delivery];
        }

        // Try a different placement for an intact pair at the edge of the inherited area.
        let mut boundary = Vec::new();
        for route in &parent.routes {
            if self.expired() {
                return None;
            }
            for pair in route.windows(2) {
                if inherited[pair[0]] == inherited[pair[1]] {
                    continue;
                }
                let node = if inherited[pair[0]] { pair[1] } else { pair[0] };
                let delivery = if node > n { node - n } else { node };
                if !inherited[delivery] && !inherited[delivery + n] {
                    boundary.push(delivery);
                }
            }
        }
        if !boundary.is_empty() {
            let delivery = boundary[rng.index(boundary.len())];
            pending[delivery] = true;
            pending[delivery + n] = true;
        }

        for route in &parent.routes {
            if self.expired() {
                return None;
            }
            let fragment: Route = route
                .iter()
                .copied()
                .filter(|&node| !inherited[node] && !pending[node])
                .collect();
            let fragment = self.remove_forbidden_arcs(fragment, &mut pending);
            if fragment.is_empty() {
                continue;
            }
            if self.inst.route_cost(&fragment).is_some() {
                routes.push(fragment);
            } else {
                // Removing visits may introduce expensive arcs on a nonmetric matrix.
                for node in fragment {
                    pending[node] = true;
                }
            }
        }

        let mut blocks = Vec::new();
        for node in 1..=n {
            match (pending[node], pending[node + n]) {
                (true, true) => blocks.push(vec![node, node + n]),
                (true, false) => blocks.push(vec![node]),
                (false, true) => blocks.push(vec![node + n]),
                _ => {}
            }
        }
        Some(blocks)
    }

    fn remove_forbidden_arcs(&self, route: Route, pending: &mut [bool]) -> Route {
        let mut result = Vec::with_capacity(route.len());
        for node in route {
            if node <= self.inst.n && result.last() == Some(&(node + self.inst.n)) {
                pending[node] = true;
            } else {
                result.push(node);
            }
        }
        result
    }

    fn place_in_route(&self, route: &[usize], block: &[usize]) -> Option<(Route, i64)> {
        let mut best = None;
        let mut joined = Vec::with_capacity(route.len() + block.len());
        for position in 0..=route.len() {
            if self.expired() {
                return None;
            }
            joined.clear();
            joined.extend_from_slice(&route[..position]);
            joined.extend_from_slice(block);
            joined.extend_from_slice(&route[position..]);
            if let Some(cost) = self.inst.route_cost(&joined) {
                if best.as_ref().is_none_or(|&(_, incumbent)| cost < incumbent) {
                    best = Some((joined.clone(), cost));
                }
            }
        }
        best
    }

    fn placement(
        &self,
        routes: &[Route],
        block: &[usize],
        protected: usize,
        excluded: Option<usize>,
    ) -> Option<Placement> {
        let mut best = Placement {
            index: routes.len(),
            route: block.to_vec(),
            delta: i128::from(self.inst.route_cost(block)?),
        };
        for (index, route) in routes.iter().enumerate().skip(protected) {
            if self.expired() {
                return None;
            }
            if excluded == Some(index) {
                continue;
            }
            let old_cost = self.inst.route_cost(route)?;
            if let Some((route, cost)) = self.place_in_route(route, block) {
                let delta = i128::from(cost) - i128::from(old_cost);
                if delta <= best.delta {
                    best = Placement {
                        index,
                        route,
                        delta,
                    };
                }
            }
        }
        (!self.expired()).then_some(best)
    }

    fn insert(&self, routes: &mut Vec<Route>, block: &[usize], protected: usize) -> Option<i128> {
        let placement = self.placement(routes, block, protected, None)?;
        if placement.index == routes.len() {
            if let Some((replacement, delta)) =
                self.eject(routes, block, protected, placement.delta)
            {
                *routes = replacement;
                return Some(delta);
            }
        }
        (!self.expired()).then(|| placement.apply(routes))
    }

    fn eject(
        &self,
        routes: &[Route],
        block: &[usize],
        protected: usize,
        mut threshold: i128,
    ) -> Option<(Vec<Route>, i128)> {
        let mut neighbors = Vec::new();
        for (index, route) in routes.iter().enumerate().skip(protected) {
            if self.expired() {
                return None;
            }
            if route.len() > 1 {
                neighbors.extend(
                    route
                        .iter()
                        .enumerate()
                        .map(|(position, &node)| (self.inst.dist(block[0], node), index, position)),
                );
            }
        }
        neighbors.sort_unstable();
        let mut best = None;
        for (_, index, position) in neighbors.into_iter().take(MAX_EJECTIONS) {
            if self.expired() {
                return None;
            }
            let route = &routes[index];
            let mut reduced = route.clone();
            let displaced = reduced.remove(position);
            let Some((replacement, cost)) = self.place_in_route(&reduced, block) else {
                continue;
            };
            let placement = self.placement(routes, &[displaced], protected, Some(index))?;
            let delta =
                i128::from(cost) - i128::from(self.inst.route_cost(route)?) + placement.delta;
            if delta < threshold {
                let mut modified = routes.to_vec();
                modified[index] = replacement;
                placement.apply(&mut modified);
                threshold = delta;
                best = Some((modified, delta));
            }
        }
        best
    }

    fn mutate(&self, routes: &[Route], rng: &mut Rng) -> Option<Vec<Route>> {
        let n = self.inst.n;
        let offset = rng.index(n);
        let split_first = rng.index(2) == 0;
        for split in [split_first, !split_first] {
            for k in 0..n.min(8) {
                if self.expired() {
                    return None;
                }
                let delivery = 1 + (offset + k) % n;
                let pickup = delivery + n;
                let a = routes.iter().position(|route| route.contains(&delivery))?;
                let b = routes.iter().position(|route| route.contains(&pickup))?;
                if split && a == b {
                    let nodes = if rng.index(2) == 0 {
                        [delivery, pickup]
                    } else {
                        [pickup, delivery]
                    };
                    for node in nodes {
                        let mut edited = routes.to_vec();
                        edited[a].retain(|&other| other != node);
                        if self.inst.route_cost(&edited[a]).is_none() {
                            continue;
                        }
                        if let Some(placement) = self.placement(&edited, &[node], 0, Some(a)) {
                            placement.apply(&mut edited);
                            return Some(edited);
                        }
                    }
                }
                if !split && !routes[a].windows(2).any(|pair| pair == [delivery, pickup]) {
                    let mut edited = routes.to_vec();
                    edited[a].retain(|&node| node != delivery);
                    edited[b].retain(|&node| node != pickup);
                    edited.retain(|route| !route.is_empty());
                    if edited
                        .iter()
                        .any(|route| self.inst.route_cost(route).is_none())
                    {
                        continue;
                    }
                    if self.insert(&mut edited, &[delivery, pickup], 0).is_some() {
                        return Some(edited);
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn line(capacity: i64, positions: &[i64], delivery: Vec<i64>, pickup: Vec<i64>) -> Instance {
        let distance = positions
            .iter()
            .map(|&from| {
                positions
                    .iter()
                    .map(|&to| from.abs_diff(to) as i64)
                    .collect()
            })
            .collect();
        Instance::new(capacity, delivery, pickup, distance).unwrap()
    }

    fn repair(inst: &Instance) -> Repair<'_> {
        Repair {
            inst,
            until: Instant::now() + Duration::from_secs(10),
        }
    }

    #[test]
    fn geographically_adjacent_routes_are_copied_whole() {
        let places: Vec<_> = (0..=12).collect();
        let inst = line(1, &places, vec![1; 12], vec![1; 12]);
        let parent = inst.fallback();
        let search = repair(&inst);
        let mut copied_multiple = false;
        for seed in 0..32 {
            let mut rng = Rng(seed);
            let center = rng.index(parent.routes.len());
            let anchor = parent.routes[center][rng.index(2)];
            let copied = search.inherited_routes(&parent, &mut Rng(seed)).unwrap();
            copied_multiple |= copied.len() > 1;
            assert_eq!(copied[0], parent.routes[center]);
            let mut neighbors: Vec<_> = (0..parent.routes.len())
                .filter(|&index| index != center)
                .map(|index| (inst.dist(anchor, parent.routes[index][0]), index))
                .collect();
            neighbors.sort_unstable();
            for (route, (_, index)) in copied.iter().skip(1).zip(neighbors) {
                assert_eq!(*route, parent.routes[index]);
            }
        }
        assert!(copied_multiple);
    }

    #[test]
    fn deleting_services_recovers_new_forbidden_arcs() {
        let inst = line(10, &[0, 1, 2, 3], vec![1; 3], vec![1; 3]);
        let parent = inst.evaluate(&[vec![4, 2, 1, 5, 3, 6]]).unwrap();
        for seed in 0..8 {
            let search = repair(&inst);
            let mut routes = vec![vec![2, 5]];
            let pending = search
                .residual(&parent, &mut routes, &mut Rng(seed))
                .unwrap();
            assert!(pending.iter().flatten().any(|&node| node == 1));
            for block in pending {
                search.insert(&mut routes, &block, 1).unwrap();
            }
            assert!(inst.evaluate(&routes).is_ok());
            assert_eq!(routes[0], [2, 5]);
        }
    }

    #[test]
    fn ejection_can_place_the_displaced_service_in_a_second_route() {
        let inst = line(10, &[0, 8, 11, 10, 6], vec![6, 4, 6, 4], vec![0; 4]);
        let search = repair(&inst);
        let routes = vec![vec![1, 2], vec![4]];
        let direct = search.placement(&routes, &[3], 0, None).unwrap();
        let (repaired, delta) = search.eject(&routes, &[3], 0, direct.delta).unwrap();
        assert!(delta < direct.delta);
        assert!(repaired[0].contains(&3));
        assert!(repaired[1].contains(&1));
    }

    #[test]
    fn mutation_splits_and_rejoins_even_when_split_costs_more() {
        let inst = line(1, &[0, 10], vec![1], vec![1]);
        let paired = inst.fallback();
        let search = repair(&inst);
        let split = inherit(&inst, &paired, &paired, 5, search.until).unwrap();
        assert_eq!(split.routes.len(), 2);
        assert!(split.cost > paired.cost);
        let rejoined = search.mutate(&split.routes, &mut Rng(5)).unwrap();
        assert_eq!(inst.evaluate(&rejoined).unwrap(), paired);
    }

    #[test]
    fn children_are_reproducible_and_vary_by_seed() {
        let inst = line(5, &[0, 9, 8, 5, 3, 6, 1], vec![1; 6], vec![2; 6]);
        let a = inst
            .evaluate(&[vec![1, 7, 2, 8], vec![3, 9, 4, 10], vec![5, 11, 6, 12]])
            .unwrap();
        let b = inst
            .evaluate(&[vec![1, 2, 9, 8], vec![3, 5, 7, 11], vec![4, 6, 10, 12]])
            .unwrap();
        let search = repair(&inst);
        let mut distinct = Vec::new();
        for seed in 0..32 {
            let child = inherit(&inst, &a, &b, seed, search.until).unwrap();
            assert_eq!(
                inherit(&inst, &a, &b, seed, search.until),
                Some(child.clone())
            );
            assert_eq!(child, inst.evaluate(&child.routes).unwrap());
            if distinct
                .iter()
                .all(|previous: &Solution| !same_routes(&child.routes, &previous.routes))
            {
                distinct.push(child);
            }
        }
        assert!(distinct.len() >= 4);
    }

    #[test]
    fn deadline_and_cost_overflow_are_checked() {
        let inst = line(1, &[0, i64::MAX / 2], vec![1], vec![1]);
        let paired = inst.fallback();
        assert!(inherit(&inst, &paired, &paired, 0, Instant::now()).is_none());
        // Two individual depot tours exceed i64, so keep the checked paired child.
        let child = inherit(&inst, &paired, &paired, 0, repair(&inst).until).unwrap();
        assert_eq!(child, paired);
    }
}
