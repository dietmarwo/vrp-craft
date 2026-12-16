use std::cmp::Reverse;
use std::time::Instant;

use crate::vrpddp::{Instance, Route, Solution};

pub(super) fn rebuild(
    inst: &Instance,
    base: &Solution,
    seed: u64,
    effort: usize,
    end: Option<Instant>,
) -> Option<Solution> {
    let n = inst.n();
    if effort == 0 || n < 2 || base.routes.len() > n || expired(end) {
        return None;
    }
    let (count, depth) = if effort == 1 {
        ((n / 12).clamp(3, 14).min(n), 2)
    } else {
        ((n / 8).clamp(5, 25).min(n), 3)
    };
    let removed = select_customers(inst, seed, count);
    let mut pending = Vec::with_capacity(2 * count);
    let mut routes = Vec::with_capacity(base.routes.len());
    for route in &base.routes {
        if expired(end) {
            return None;
        }
        let mut retained = Vec::with_capacity(route.len());
        for &node in route {
            let customer = customer(n, node);
            let previous = retained.last().copied().unwrap_or(0);
            // Removing intervening services can expose a reversed pair. Reinsert
            // its delivery along with the other pending services.
            if *removed.get(customer)? || reversed_pair(n, previous, node) {
                pending.push(node);
            } else {
                retained.push(node);
            }
        }
        if !retained.is_empty() {
            routes.push(Profile::new(inst, retained)?);
        }
    }
    pending.sort_unstable_by_key(|&node| (mix(seed ^ node as u64), node));

    while !pending.is_empty() {
        let mut selected = None;
        for (index, &node) in pending.iter().enumerate() {
            if expired(end) {
                return None;
            }
            let choices = placements(inst, &routes, node, depth);
            if let Some(first) = choices.best[0] {
                let regret: i128 = choices.best[1..depth]
                    .iter()
                    .flatten()
                    .map(|option| option.delta - first.delta)
                    .sum();
                let key = (depth - choices.len, regret, Reverse(first.delta));
                if selected.as_ref().is_none_or(|&(best, _, _)| key > best) {
                    selected = Some((key, index, first));
                }
            }
        }
        let (_, index, placement) = selected?;
        let node = pending.remove(index);
        if placement.route == routes.len() {
            routes.push(Profile::new(inst, vec![node])?);
        } else {
            let route = &mut routes[placement.route];
            route.nodes.insert(placement.gap, node);
            route.refresh(inst)?;
        }
    }

    let routes: Vec<_> = routes.into_iter().map(|route| route.nodes).collect();
    if expired(end)
        || (routes.len() == base.routes.len() && routes.iter().all(|r| base.routes.contains(r)))
    {
        return None;
    }
    let checked = inst.evaluate(&routes).ok()?;
    (!expired(end)).then_some(checked)
}

fn select_customers(inst: &Instance, seed: u64, count: usize) -> Vec<bool> {
    let n = inst.n();
    let mut candidates: Vec<_> = (1..=n).collect();
    let anchor = 1 + (mix(seed) % n as u64) as usize;
    let nearby = mix(seed.wrapping_add(1)) & 1 == 0;
    candidates.sort_unstable_by_key(|&node| {
        let distance = if nearby && node != anchor {
            inst.dist(anchor, node)
        } else {
            0
        };
        (distance, mix(seed.wrapping_add(node as u64)), node)
    });
    let mut selected = vec![false; n + 1];
    for node in candidates.into_iter().take(count) {
        selected[node] = true;
    }
    selected
}

fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

fn customer(n: usize, node: usize) -> usize {
    if node > n {
        node - n
    } else {
        node
    }
}

#[inline]
fn reversed_pair(n: usize, from: usize, to: usize) -> bool {
    from > n && from - n == to
}

#[derive(Clone, Copy)]
struct Gap {
    before: usize,
    after: usize,
    arc: i64,
    prefix_peak: i64,
    suffix_peak: i64,
}

struct Profile {
    nodes: Route,
    gaps: Vec<Gap>,
    cost: i128,
}

impl Profile {
    fn new(inst: &Instance, nodes: Route) -> Option<Self> {
        let mut profile = Self {
            gaps: Vec::with_capacity(nodes.len() + 1),
            nodes,
            cost: 0,
        };
        profile.refresh(inst)?;
        Some(profile)
    }

    fn refresh(&mut self, inst: &Instance) -> Option<()> {
        let n = inst.n();
        let capacity = inst.capacity();
        let mut load = 0i64;
        for &node in &self.nodes {
            if node == 0 || node > 2 * n {
                return None;
            }
            if node <= n {
                load = load.checked_add(inst.demand(node))?;
            }
        }
        self.gaps.clear();
        self.cost = 0;
        let mut prefix_peak = load;
        let mut before = 0;
        for after in self.nodes.iter().copied().chain([0]) {
            if load > capacity || reversed_pair(n, before, after) {
                return None;
            }
            prefix_peak = prefix_peak.max(load);
            let arc = inst.dist(before, after);
            self.cost += i128::from(arc);
            self.gaps.push(Gap {
                before,
                after,
                arc,
                prefix_peak,
                suffix_peak: load,
            });
            if after <= n {
                load -= inst.demand(after);
            } else {
                load = load.checked_add(inst.demand(after))?;
            }
            before = after;
        }
        let mut suffix_peak = 0;
        for gap in self.gaps.iter_mut().rev() {
            suffix_peak = suffix_peak.max(gap.suffix_peak);
            gap.suffix_peak = suffix_peak;
        }
        Some(())
    }
}

#[derive(Clone, Copy)]
struct Placement {
    route: usize,
    gap: usize,
    delta: i128,
}

#[derive(Default)]
struct Choices {
    best: [Option<Placement>; 3],
    len: usize,
}

impl Choices {
    fn insert(&mut self, mut placement: Placement, depth: usize) {
        for entry in &mut self.best[..depth] {
            match entry {
                Some(other) if other.delta > placement.delta => {
                    std::mem::swap(other, &mut placement);
                }
                Some(_) => {}
                None => {
                    *entry = Some(placement);
                    self.len += 1;
                    break;
                }
            }
        }
    }
}

fn placements(inst: &Instance, routes: &[Profile], node: usize, depth: usize) -> Choices {
    let n = inst.n();
    let is_delivery = node <= n;
    let mate = if is_delivery { node + n } else { node - n };
    let limit = inst.capacity() - inst.demand(node);
    let mut choices = Choices::default();
    for (route, profile) in routes.iter().enumerate() {
        for (gap, edge) in profile.gaps.iter().enumerate() {
            let (peak, adjacent) = if is_delivery {
                (edge.prefix_peak, edge.before)
            } else {
                (edge.suffix_peak, edge.after)
            };
            if peak <= limit && adjacent != mate {
                let delta = i128::from(inst.dist(edge.before, node))
                    + i128::from(inst.dist(node, edge.after))
                    - i128::from(edge.arc);
                if profile.cost + delta <= i128::from(i64::MAX) {
                    choices.insert(Placement { route, gap, delta }, depth);
                }
            }
        }
    }
    if routes.len() < n {
        // An unopened route has no depot-to-depot arc to replace.
        let delta = i128::from(inst.dist(0, node)) + i128::from(inst.dist(node, 0));
        choices.insert(
            Placement {
                route: routes.len(),
                gap: 0,
                delta,
            },
            depth,
        );
    }
    choices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split_instance() -> Instance {
        Instance::new(
            1,
            vec![1; 3],
            vec![1; 3],
            vec![
                vec![17, 4, 4, 4],
                vec![4, 20, 1, 1],
                vec![4, 1, 20, 1],
                vec![4, 1, 1, 20],
            ],
        )
        .unwrap()
    }

    #[test]
    fn reconstructs_independent_services_on_different_vehicles() {
        let inst = split_instance();
        let base = inst.fallback();
        let first = rebuild(&inst, &base, 7, 2, None).unwrap();
        assert_eq!(rebuild(&inst, &base, 7, 2, None), Some(first.clone()));
        assert_eq!(inst.evaluate(&first.routes), Ok(first.clone()));
        assert!(first.routes.len() <= inst.n());
        assert!(first.cost < base.cost);
        assert!(first.routes.iter().any(|route| {
            route
                .iter()
                .any(|&node| node <= inst.n() && !route.contains(&(node + inst.n())))
        }));
    }

    #[test]
    fn respects_expired_deadline() {
        let inst = split_instance();
        assert!(rebuild(&inst, &inst.fallback(), 7, 2, Some(Instant::now())).is_none());
    }

    #[test]
    fn repairs_an_expensive_arc_from_destruction() {
        let inst = Instance::new(
            10,
            vec![1; 3],
            vec![1; 3],
            vec![
                vec![17, 1, 1, 1],
                vec![1, 2, i64::MAX, 1],
                vec![1, i64::MAX, 2, 1],
                vec![1, 1, 1, 2],
            ],
        )
        .unwrap();
        assert_eq!(inst.route_cost(&[1, 2]), None);
        let profile = Profile::new(&inst, vec![1, 2]).unwrap();
        let choices = placements(&inst, &[profile], 3, 3);
        let best = choices.best[0].unwrap();
        assert_eq!((best.route, best.gap), (0, 1));
        assert_eq!(choices.len, 2);
        assert_eq!(inst.route_cost(&[1, 3, 2]), Some(4));
    }
}
