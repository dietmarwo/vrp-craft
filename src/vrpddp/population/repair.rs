//! Exact replacement of a small incumbent region using elementary route labels.
//!
//! The neighborhood allows arbitrary routes on the selected services and arbitrary
//! reassignments to the selected gaps in incumbent routes. Each gap's incumbent
//! prefix and suffix remain on the same route. Routes outside the region are fixed.

use std::ops::Range;
use std::time::Instant;

use crate::vrpddp::{Instance, Route, Solution};

const MAX_SERVICES: usize = 10;
const MAX_GAPS: usize = 2;
const WINDOW: usize = MAX_SERVICES / MAX_GAPS;

struct Region {
    route: usize,
    services: Range<usize>,
}

fn window(route: usize, size: usize, center: usize, width: usize) -> Region {
    let start = center.saturating_sub(width / 2).min(size - width);
    Region {
        route,
        services: start..start + width,
    }
}

fn neighbors(solution: &Solution, count: usize, until: Instant) -> Option<Vec<[usize; 2]>> {
    let mut links = vec![[0; 2]; count + 1];
    for route in &solution.routes {
        let mut previous = 0;
        for (index, &service) in route.iter().enumerate() {
            if index % 256 == 0 && Instant::now() >= until {
                return None;
            }
            let next = route.get(index + 1).copied().unwrap_or(0);
            *links.get_mut(service)? = [previous, next];
            previous = service;
        }
    }
    Some(links)
}

fn seed_order(seed: u64, node: usize) -> u64 {
    let value = seed.wrapping_add((node as u64).wrapping_mul(0x9e3779b97f4a7c15));
    let value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

fn select_region(
    inst: &Instance,
    incumbent: &Solution,
    guide: &Solution,
    seed: u64,
    until: Instant,
) -> Option<Vec<Region>> {
    let count = 2 * inst.n();
    if count <= MAX_SERVICES {
        return Some(
            incumbent
                .routes
                .iter()
                .enumerate()
                .map(|(route, nodes)| Region {
                    route,
                    services: 0..nodes.len(),
                })
                .collect(),
        );
    }

    let incumbent_links = neighbors(incumbent, count, until)?;
    let guide_links = neighbors(guide, count, until)?;
    let mut disagreement = vec![0; count + 1];
    let mut anchor = (0, 0, 0);
    for node in 1..=count {
        if node % 256 == 0 && Instant::now() >= until {
            return None;
        }
        let [prev, next] = incumbent_links[node];
        disagreement[node] =
            u8::from(prev != guide_links[node][0]) + u8::from(next != guide_links[node][1]);
        anchor = anchor.max((disagreement[node], seed_order(seed, node), node));
    }
    let center = anchor.2;
    let mut selected = Vec::<Region>::new();
    let mut remaining = MAX_SERVICES;
    let mut gaps = 0;
    while remaining > 0 {
        let mut best = None;
        for (route_index, route) in incumbent.routes.iter().enumerate() {
            if Instant::now() >= until {
                return None;
            }
            if selected.iter().any(|region| region.route == route_index) {
                continue;
            }
            let width =
                if route.len() <= remaining && (!selected.is_empty() || route.len() <= WINDOW) {
                    route.len()
                } else if gaps < MAX_GAPS {
                    remaining.min(WINDOW).min(route.len())
                } else {
                    continue;
                };
            for (index, &node) in route.iter().enumerate() {
                if index % 256 == 0 && Instant::now() >= until {
                    return None;
                }
                let candidate = (
                    node != center,
                    !guide_links[center].contains(&node),
                    inst.dist(center, node),
                    std::cmp::Reverse(disagreement[node]),
                    seed_order(seed, node),
                    route_index,
                    index,
                    width,
                );
                best = Some(best.map_or(candidate, |previous| candidate.min(previous)));
            }
        }
        let Some((_, _, _, _, _, route, index, width)) = best else {
            break;
        };
        let size = incumbent.routes[route].len();
        selected.push(window(route, size, index, width));
        gaps += usize::from(width < size);
        remaining -= width;
    }
    Some(selected)
}

#[derive(Clone, Copy, Default)]
struct Load {
    delivery: i64,
    pickup: i64,
    peak: i64,
}

impl Load {
    fn add_demand(self, inst: &Instance, node: usize) -> Option<Self> {
        let mut load = self;
        if node <= inst.n() {
            load.delivery = load.delivery.checked_add(inst.demand(node))?;
        } else {
            load.pickup = load.pickup.checked_add(inst.demand(node))?;
        }
        if load.delivery > inst.capacity() || load.pickup > inst.capacity() {
            return None;
        }
        Some(load)
    }

    fn can_append(self, tail: Self, capacity: i64) -> bool {
        let (Some(delivery), Some(pickup)) = (
            self.delivery.checked_add(tail.delivery),
            self.pickup.checked_add(tail.pickup),
        ) else {
            return false;
        };
        delivery <= capacity
            && pickup <= capacity
            && self.peak.max(self.pickup - self.delivery + tail.peak) <= capacity - delivery
    }
}

#[derive(Clone, Copy, Default)]
struct End {
    node: usize,
    cost: i64,
    load: Load,
}

#[derive(Clone, Copy, Default)]
struct Anchor {
    prefix: End,
    suffix: End,
}

fn fixed_end(inst: &Instance, nodes: &[usize], prefix: bool, until: Instant) -> Option<End> {
    let mut end = End::default();
    let mut previous = if prefix {
        0
    } else {
        nodes.first().copied().unwrap_or(0)
    };
    for (index, &node) in nodes.iter().enumerate() {
        if index % 256 == 0 && Instant::now() >= until {
            return None;
        }
        if prefix || index != 0 {
            end.cost = end.cost.checked_add(inst.dist(previous, node))?;
        }
        end.load = end.load.add_demand(inst, node)?;
        end.load.peak = end.load.peak.max(end.load.pickup - end.load.delivery);
        previous = node;
    }
    if !nodes.is_empty() {
        if prefix {
            end.node = previous;
        } else {
            end.node = nodes[0];
            end.cost = end.cost.checked_add(inst.dist(previous, 0))?;
        }
    }
    Some(end)
}

fn allowed(inst: &Instance, from: usize, to: usize) -> bool {
    from <= inst.n() || from - inst.n() != to
}

impl Anchor {
    fn close(self, inst: &Instance, last: usize, load: Load, cost: i64) -> Option<i64> {
        let first = self.suffix.node;
        if !allowed(inst, last, first) || !load.can_append(self.suffix.load, inst.capacity()) {
            return None;
        }
        if last == 0 && first == 0 {
            return Some(0);
        }
        cost.checked_add(inst.dist(last, first))?
            .checked_add(self.suffix.cost)
    }
}

#[derive(Clone, Copy)]
struct Label {
    cost: i64,
    peak: i64,
    parent: Option<(usize, usize)>,
}

#[derive(Clone, Copy)]
struct RouteChoice {
    cost: i64,
    end: Option<(usize, usize)>,
}

struct RouteTable {
    paths: Vec<Vec<Label>>,
    best: Vec<Option<RouteChoice>>,
    width: usize,
}

impl RouteTable {
    fn order(&self, nodes: &[usize], mut mask: usize) -> Route {
        let mut route = Vec::with_capacity(mask.count_ones() as usize);
        let mut end = self.best[mask].unwrap().end;
        while let Some((last, index)) = end {
            route.push(nodes[last]);
            end = self.paths[mask * self.width + last][index].parent;
            mask ^= 1 << last;
        }
        route.reverse();
        route
    }
}

fn insert_label(labels: &mut Vec<Label>, candidate: Label) {
    if labels
        .iter()
        .any(|old| old.cost <= candidate.cost && old.peak <= candidate.peak)
    {
        return;
    }
    labels.retain(|old| old.cost < candidate.cost || old.peak < candidate.peak);
    labels.push(candidate);
}

fn bits(mut mask: usize) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let bit = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(bit)
    })
}

fn route_table(
    inst: &Instance,
    nodes: &[usize],
    anchor: Anchor,
    until: Instant,
) -> Option<RouteTable> {
    let width = nodes.len();
    let size = 1 << width;
    let mut table = RouteTable {
        paths: vec![Vec::new(); size * width],
        best: vec![None; size],
        width,
    };
    table.best[0] = anchor
        .close(
            inst,
            anchor.prefix.node,
            anchor.prefix.load,
            anchor.prefix.cost,
        )
        .map(|cost| RouteChoice { cost, end: None });
    // Service totals depend only on the mask. The ordering determines the
    // highest net pickup along the path, so each state keeps Pareto labels.
    let mut loads = vec![None; size];
    loads[0] = Some(anchor.prefix.load);
    for mask in 1..size {
        if Instant::now() >= until {
            return None;
        }
        let first = mask.trailing_zeros() as usize;
        let mut load =
            match loads[mask & (mask - 1)].and_then(|load| load.add_demand(inst, nodes[first])) {
                Some(load) => load,
                None => continue,
            };
        loads[mask] = Some(load);
        let max_peak = inst.capacity() - load.delivery;
        let net = load.pickup - load.delivery;
        for last in bits(mask) {
            let last_node = nodes[last];
            let previous = mask ^ (1 << last);
            let offset = mask * width;
            let (built, current) = table.paths.split_at_mut(offset);
            let labels = &mut current[last];
            if previous == 0 {
                let peak = anchor.prefix.load.peak.max(net);
                if peak <= max_peak && allowed(inst, anchor.prefix.node, last_node) {
                    if let Some(cost) = anchor
                        .prefix
                        .cost
                        .checked_add(inst.dist(anchor.prefix.node, last_node))
                    {
                        labels.push(Label {
                            cost,
                            peak,
                            parent: None,
                        });
                    }
                }
            } else {
                for prior in bits(previous) {
                    if !allowed(inst, nodes[prior], last_node) {
                        continue;
                    }
                    let arc = inst.dist(nodes[prior], last_node);
                    for (index, label) in built[previous * width + prior].iter().enumerate() {
                        if index % 64 == 63 && Instant::now() >= until {
                            return None;
                        }
                        let peak = label.peak.max(net);
                        if peak <= max_peak {
                            if let Some(cost) = label.cost.checked_add(arc) {
                                insert_label(
                                    labels,
                                    Label {
                                        cost,
                                        peak,
                                        parent: Some((prior, index)),
                                    },
                                );
                            }
                        }
                    }
                }
            }
            for (index, label) in labels.iter().enumerate() {
                if index % 64 == 63 && Instant::now() >= until {
                    return None;
                }
                load.peak = label.peak;
                if let Some(cost) = anchor.close(inst, last_node, load, label.cost) {
                    let best = &mut table.best[mask];
                    if best.is_none_or(|choice| cost < choice.cost) {
                        *best = Some(RouteChoice {
                            cost,
                            end: Some((last, index)),
                        });
                    }
                }
            }
        }
    }
    Some(table)
}

#[derive(Clone, Copy)]
struct Partition {
    cost: i64,
    subset: usize,
}

fn subsets(mask: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(mask), move |&set| (set != 0).then(|| (set - 1) & mask))
}

fn partition(
    routes: &RouteTable,
    previous: Option<&[Option<Partition>]>,
    until: Instant,
) -> Option<Vec<Option<Partition>>> {
    let mut result = vec![None; routes.best.len()];
    for mask in 0..result.len() {
        if Instant::now() >= until {
            return None;
        }
        let required = if previous.is_none() && mask != 0 {
            1 << mask.trailing_zeros()
        } else {
            0
        };
        let mut best: Option<Partition> = None;
        for (index, subset) in subsets(mask ^ required).enumerate() {
            if index % 256 == 255 && Instant::now() >= until {
                return None;
            }
            let subset = subset | required;
            let rest = mask ^ subset;
            let earlier = match previous {
                Some(table) => table[rest],
                None if mask == 0 => Some(Partition { cost: 0, subset: 0 }),
                None => result[rest],
            };
            let cost = routes.best[subset]
                .zip(earlier)
                .and_then(|(route, earlier)| route.cost.checked_add(earlier.cost));
            if let Some(cost) = cost {
                if best.is_none_or(|choice| cost < choice.cost) {
                    best = Some(Partition { cost, subset });
                }
            }
        }
        result[mask] = best;
    }
    Some(result)
}

/// Returns a validated strict improvement and whether this neighborhood was solved.
pub(super) fn repair(
    inst: &Instance,
    incumbent: &Solution,
    guide: &Solution,
    seed: u64,
    until: Instant,
) -> (Option<Solution>, bool) {
    run(inst, incumbent, guide, seed, until).map_or((None, false), |solution| (solution, true))
}

fn run(
    inst: &Instance,
    incumbent: &Solution,
    guide: &Solution,
    seed: u64,
    until: Instant,
) -> Option<Option<Solution>> {
    if Instant::now() >= until {
        return None;
    }
    let region = select_region(inst, incumbent, guide, seed, until)?;
    let mut nodes = Vec::new();
    let mut fixed = Vec::new();
    let mut gaps = Vec::new();
    for (index, route) in incumbent.routes.iter().enumerate() {
        if Instant::now() >= until {
            return None;
        }
        if let Some(region) = region.iter().find(|region| region.route == index) {
            nodes.extend_from_slice(&route[region.services.clone()]);
            let prefix = &route[..region.services.start];
            let suffix = &route[region.services.end..];
            if !prefix.is_empty() || !suffix.is_empty() {
                gaps.push((prefix, suffix));
            }
        } else {
            fixed.push(route);
        }
    }

    let free = route_table(inst, &nodes, Anchor::default(), until)?;
    let mut partitions = vec![partition(&free, None, until)?];
    let mut anchored = Vec::new();
    for &(prefix, suffix) in &gaps {
        let anchor = Anchor {
            prefix: fixed_end(inst, prefix, true, until)?,
            suffix: fixed_end(inst, suffix, false, until)?,
        };
        let table = route_table(inst, &nodes, anchor, until)?;
        partitions.push(partition(
            &table,
            partitions.last().map(Vec::as_slice),
            until,
        )?);
        anchored.push(table);
    }

    let mut remaining = (1 << nodes.len()) - 1;
    let mut routes = Vec::new();
    for ((prefix, suffix), (table, partitions)) in gaps
        .into_iter()
        .zip(anchored.iter().zip(partitions.iter().skip(1)))
        .rev()
    {
        let subset = partitions[remaining]?.subset;
        let mut route = prefix.to_vec();
        route.extend(table.order(&nodes, subset));
        route.extend_from_slice(suffix);
        routes.push(route);
        remaining ^= subset;
    }
    while remaining != 0 {
        let subset = partitions[0][remaining]?.subset;
        routes.push(free.order(&nodes, subset));
        remaining ^= subset;
    }
    routes.extend(fixed.into_iter().cloned());
    if Instant::now() >= until {
        return None;
    }
    let candidate = inst.evaluate(&routes).ok()?;
    if Instant::now() >= until {
        return None;
    }
    Some((candidate.cost < incumbent.cost).then_some(candidate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn tiny() -> Instance {
        Instance::new(
            8,
            vec![1, 5, 2],
            vec![7, 2, 2],
            vec![
                vec![0, 3, 2, 3],
                vec![3, 1, 13, 1],
                vec![2, 13, 1, 2],
                vec![3, 1, 2, 1],
            ],
        )
        .unwrap()
    }

    fn test_deadline() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    fn permutations(nodes: &mut [usize], start: usize, visit: &mut impl FnMut(&[usize])) {
        if start == nodes.len() {
            visit(nodes);
        }
        for index in start..nodes.len() {
            nodes.swap(start, index);
            permutations(nodes, start + 1, visit);
            nodes.swap(start, index);
        }
    }

    fn brute_solution(inst: &Instance) -> i64 {
        let mut services: Vec<_> = (1..=2 * inst.n()).collect();
        let mut cost = i64::MAX;
        permutations(&mut services, 0, &mut |order| {
            for cuts in 0..1 << (order.len() - 1) {
                let mut routes = Vec::new();
                let mut start = 0;
                for end in 1..order.len() {
                    if cuts & (1 << (end - 1)) != 0 {
                        routes.push(order[start..end].to_vec());
                        start = end;
                    }
                }
                routes.push(order[start..].to_vec());
                if let Ok(solution) = inst.evaluate(&routes) {
                    cost = cost.min(solution.cost);
                }
            }
        });
        cost
    }

    #[test]
    fn complete_repair_matches_independent_permutation_and_partition_search() {
        let inst = tiny();
        let baseline = inst.fallback();
        let optimum = brute_solution(&inst);
        assert!(optimum < baseline.cost);
        let (candidate, complete) = repair(&inst, &baseline, &baseline, 42, test_deadline());
        assert!(complete);
        let candidate = candidate.unwrap();
        assert_eq!(candidate.cost, optimum);
        assert_eq!(inst.evaluate(&candidate.routes), Ok(candidate.clone()));
        assert_eq!(
            repair(&inst, &candidate, &baseline, 17, test_deadline()),
            (None, true)
        );
    }

    #[test]
    fn anchored_route_tables_match_independent_permutations() {
        let inst = tiny();
        let until = test_deadline();
        for (prefix, suffix) in [
            (&[3][..], &[5][..]),
            (&[4][..], &[1][..]),
            (&[][..], &[6, 5][..]),
            (&[1, 4][..], &[][..]),
        ] {
            let nodes: Vec<_> = (1..=6)
                .filter(|node| !prefix.contains(node) && !suffix.contains(node))
                .collect();
            let anchor = Anchor {
                prefix: fixed_end(&inst, prefix, true, until).unwrap(),
                suffix: fixed_end(&inst, suffix, false, until).unwrap(),
            };
            let table = route_table(&inst, &nodes, anchor, until).unwrap();
            for mask in 0..1 << nodes.len() {
                let mut movable: Vec<_> = (0..nodes.len())
                    .filter(|&bit| mask & (1 << bit) != 0)
                    .map(|bit| nodes[bit])
                    .collect();
                let mut brute = None;
                permutations(&mut movable, 0, &mut |order| {
                    let route = [prefix, order, suffix].concat();
                    if let Some(cost) = inst.route_cost(&route) {
                        brute = Some(brute.map_or(cost, |best: i64| best.min(cost)));
                    }
                });
                assert_eq!(table.best[mask].map(|choice| choice.cost), brute);
                if let Some(cost) = brute {
                    let order = table.order(&nodes, mask);
                    let route = [prefix, &order, suffix].concat();
                    assert_eq!(inst.route_cost(&route), Some(cost));
                }
            }
        }
    }

    #[test]
    fn repair_reassigns_services_between_two_gaps_and_preserves_their_ends() {
        let n = 8;
        let mut distance = vec![vec![1; n + 1]; n + 1];
        for (index, row) in distance.iter_mut().enumerate() {
            row[index] = 0;
        }
        let inst = Instance::new(1, vec![0; n], vec![0; n], distance).unwrap();
        let incumbent = inst
            .evaluate(&[(1..=n).collect(), (n + 1..=2 * n).collect()])
            .unwrap();
        let until = test_deadline();
        let regions = select_region(&inst, &incumbent, &incumbent, 42, until).unwrap();
        assert_eq!(regions.len(), 2);
        let (candidate, complete) = repair(&inst, &incumbent, &incumbent, 42, until);
        assert!(complete);
        let candidate = candidate.unwrap();
        assert_eq!(inst.evaluate(&candidate.routes), Ok(candidate.clone()));
        assert!(candidate.cost < incumbent.cost);
        for region in regions {
            let route = &incumbent.routes[region.route];
            let prefix = &route[..region.services.start];
            let suffix = &route[region.services.end..];
            assert!(candidate
                .routes
                .iter()
                .any(|route| route.starts_with(prefix) && route.ends_with(suffix)));
        }
    }

    #[test]
    fn overflow_and_deadline_do_not_produce_invalid_solutions_or_proofs() {
        let inst = Instance::new(
            i64::MAX,
            vec![i64::MAX, 0],
            vec![0, i64::MAX],
            vec![vec![0, 1, 1], vec![1, 0, i64::MAX], vec![1, i64::MAX, 0]],
        )
        .unwrap();
        let baseline = inst.fallback();
        assert_eq!(
            repair(&inst, &baseline, &baseline, 0, test_deadline()),
            (None, true)
        );
        let expired = Instant::now();
        assert_eq!(
            repair(&inst, &baseline, &baseline, 0, expired),
            (None, false)
        );
        assert!(route_table(&inst, &[1, 2, 3, 4], Anchor::default(), expired).is_none());
        let free = route_table(&inst, &[1, 2, 3, 4], Anchor::default(), test_deadline()).unwrap();
        assert!(partition(&free, None, expired).is_none());
    }
}
