//! Incumbent offspring proposals for the assignment benchmark.
use crate::vrpddp::{
    ils::{
        local::Local,
        rng::Rng,
        state::{Model, Profile, State},
    },
    IlsMode, IlsTrace, Instance, Route, Solution,
};
use std::cmp::Reverse;
use std::time::Instant;

const PROPOSALS: usize = 4;
const PENALTY: f64 = 100_000.0;

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

// The P10 assignment/hgs.rs exchange, mutation and reinsertion operators,
// with additional deadline checks for use inside an incumbent intervention.
fn forbidden(n: usize, left: usize, right: usize) -> bool {
    left > n && left - n == right
}

/// Insert displaced activities into exact prefix/suffix load profiles. Each
/// activity can use a separate vehicle from its counterpart.
fn reinsert(
    model: &Model<'_>,
    routes: Vec<Route>,
    mut pending: Route,
    protected: usize,
    penalty: f64,
    rng: &mut Rng,
    end: Option<Instant>,
) -> Option<Vec<Route>> {
    if expired(end) {
        return None;
    }
    if pending.is_empty() {
        return Some(routes);
    }
    let n = model.inst.n();
    rng.shuffle(&mut pending);
    let mut profiles: Vec<_> = routes
        .into_iter()
        .map(|route| Profile::new(route, model))
        .collect();
    for node in pending {
        if expired(end) {
            return None;
        }
        let mut best = None;
        if profiles.len() < n {
            let singleton = model.atoms[node].score(model).penalized(penalty);
            best = Some((singleton, profiles.len(), 0));
        }
        for (r, profile) in profiles.iter().enumerate().skip(protected) {
            if expired(end) {
                return None;
            }
            let old = profile.score.penalized(penalty);
            let route = &profile.nodes;
            for gap in 0..=route.len() {
                let left = gap.checked_sub(1).map_or(0, |i| route[i]);
                let right = route.get(gap).copied().unwrap_or(0);
                if forbidden(n, left, node) || forbidden(n, node, right) {
                    continue;
                }
                let score = profile.prefix[gap]
                    .then(model.atoms[node], model)
                    .then(profile.suffix[gap], model)
                    .score(model)
                    .penalized(penalty);
                let key = (score - old, r, gap);
                if best.is_none_or(|best| key < best) {
                    best = Some(key);
                }
            }
        }
        // Protected inherited routes cannot occupy every vehicle when pending
        // activities remain. The one-route case leaves the inherited segment editable.
        let (_, r, gap) = best?;
        if r == profiles.len() {
            profiles.push(Profile::new(vec![node], model));
        } else {
            let mut route = std::mem::take(&mut profiles[r].nodes);
            route.insert(gap, node);
            profiles[r] = Profile::new(route, model);
        }
    }
    if expired(end) {
        return None;
    }
    Some(profiles.into_iter().map(|profile| profile.nodes).collect())
}

/// Replace a recipient route group with nearby donor routes. Match the
/// groups by activity overlap to limit the number of displaced activities.
fn exchange(
    model: &Model<'_>,
    recipient: &[Route],
    donor: &[Route],
    penalty: f64,
    rng: &mut Rng,
    end: Option<Instant>,
) -> Option<Vec<Route>> {
    if expired(end) {
        return None;
    }
    let route_limit = recipient.len().min(donor.len()).div_ceil(2).min(4);
    let count = 1 + rng.index(route_limit);
    let center = rng.index(donor.len());
    let anchor = donor[center][rng.index(donor[center].len())];
    let mut nearby = Vec::with_capacity(donor.len() - 1);
    for (i, route) in donor.iter().enumerate().filter(|(i, _)| *i != center) {
        if expired(end) {
            return None;
        }
        let distance = route
            .iter()
            .map(|&node| model.inst.dist(anchor, node))
            .min()
            .unwrap();
        nearby.push((distance, i));
    }
    nearby.sort_unstable();
    let source = std::iter::once(center)
        .chain(nearby.into_iter().map(|(_, i)| i))
        .take(count);
    let mut routes: Vec<_> = source.map(|i| donor[i].clone()).collect();
    // A partial block is the exchange unit if one parent has just one route.
    // Keep the rest of the recipient available for insertion.
    let partial = recipient.len().min(donor.len()) == 1 && routes[0].len() > 1;
    if partial {
        let route = &mut routes[0];
        let length = route.len().div_ceil(2);
        let start = rng.index(route.len() - length + 1);
        *route = route[start..start + length].to_vec();
    }

    let mut inherited = vec![false; model.activities + 1];
    for &node in routes.iter().flatten() {
        inherited[node] = true;
    }
    let mut matches: Vec<_> = recipient
        .iter()
        .enumerate()
        .map(|(i, route)| {
            let overlap = route.iter().filter(|&&node| inherited[node]).count();
            (Reverse(overlap), route.len() - overlap, i)
        })
        .collect();
    matches.sort_unstable();
    let mut removed = vec![false; recipient.len()];
    if !partial {
        for &(_, _, i) in matches.iter().take(count) {
            removed[i] = true;
        }
    }
    let mut block = partial.then(|| routes.pop().unwrap());
    let mut pending = Vec::new();
    for (i, route) in recipient.iter().enumerate() {
        if expired(end) {
            return None;
        }
        let residual = route.iter().copied().filter(|&node| !inherited[node]);
        if removed[i] {
            pending.extend(residual);
        } else if partial && i == matches[0].2 {
            let best_gap = route.iter().position(|&node| inherited[node]).unwrap_or(0);
            let mut host: Route = residual.collect();
            host.splice(best_gap..best_gap, block.take().unwrap());
            routes.push(model.expand(&host));
        } else {
            let kept: Route = residual.collect();
            if !kept.is_empty() {
                routes.push(model.expand(&kept));
            }
        }
    }
    let protected = if partial || routes.len() == count && routes.len() == model.inst.n() {
        0
    } else {
        count
    };
    reinsert(model, routes, pending, protected, penalty, rng, end)
}

fn mutate(
    model: &Model<'_>,
    parent: &[Route],
    penalty: f64,
    broad: bool,
    rng: &mut Rng,
    end: Option<Instant>,
) -> Option<Vec<Route>> {
    if expired(end) {
        return None;
    }
    let inst = model.inst;
    let anchor = 1 + rng.index(model.activities);
    let mut nearby: Vec<_> = (1..=model.activities)
        .filter(|&node| node != anchor)
        .map(|node| (inst.dist(anchor, node), rng.index(1 << 16), node))
        .collect();
    if expired(end) {
        return None;
    }
    nearby.sort_unstable();
    let width = if broad {
        model.activities / 4
    } else {
        model.activities / 10
    };
    let count = 1 + rng.index(width.clamp(2, 32).min(model.activities - 1));
    let mut pending = vec![anchor];
    pending.extend(nearby.into_iter().take(count).map(|(_, _, node)| node));
    let mut removed = vec![false; model.activities + 1];
    for &node in &pending {
        removed[node] = true;
    }
    let mut routes = Vec::new();
    for route in parent {
        if expired(end) {
            return None;
        }
        let kept: Route = route
            .iter()
            .copied()
            .filter(|&node| !removed[node])
            .collect();
        if !kept.is_empty() {
            routes.push(model.expand(&kept));
        }
    }

    // Reassemble one shuffled group before reinserting the remaining services.
    // This seeds new adjacencies even when greedy insertion would undo the ruin.
    rng.shuffle(&mut pending);
    let block: Route = pending.drain(..2).collect();
    if routes.len() < inst.n() && rng.index(3) == 0 {
        routes.push(model.expand(&block));
    } else if !routes.is_empty() {
        let slot = rng.index(routes.len());
        let gap = rng.index(routes[slot].len() + 1);
        routes[slot].splice(gap..gap, block);
        routes[slot] = model.expand(&routes[slot]);
    } else {
        routes.push(model.expand(&block));
    }
    reinsert(model, routes, pending, 0, penalty, rng, end)
}

/// Directed arcs in expanded activity IDs, independent of vehicle ordering.
/// Each activity records its incoming predecessor, including the depot.
fn directed_edges(activities: usize, routes: &[Route], end: Option<Instant>) -> Option<Vec<usize>> {
    let mut predecessors = vec![usize::MAX; activities + 1];
    let mut visited = 0;
    for route in routes {
        if expired(end) || route.is_empty() {
            return None;
        }
        let mut previous = 0;
        for &node in route {
            if node == 0 || *predecessors.get(node)? != usize::MAX {
                return None;
            }
            predecessors[node] = previous;
            previous = node;
            visited += 1;
        }
    }
    // An activity with no successor goes to the depot. Full coverage ensures
    // that the predecessors uniquely determine these outgoing arcs as well.
    (visited == activities && !expired(end)).then_some(predecessors)
}

/// Generate four proposals from the original parents and return the least
/// costly verified child, with counts of attempted and parent-distinct proposals.
pub(in crate::vrpddp) fn propose(
    inst: &Instance,
    best: &Solution,
    donor: &Solution,
    seed: u64,
    mutation: bool,
    end: Option<Instant>,
) -> (Option<Solution>, usize, usize) {
    if inst.n() == 0 || expired(end) {
        return (None, 0, 0);
    }
    let activities = 2 * inst.n();
    let Some(best_edges) = directed_edges(activities, &best.routes, end) else {
        return (None, 0, 0);
    };
    let Some(donor_edges) = directed_edges(activities, &donor.routes, end) else {
        return (None, 0, 0);
    };
    let model = Model::new(inst, IlsMode::Separate);
    let mut winner: Option<Solution> = None;
    let mut attempted = 0;
    let mut feasible = 0;
    for proposal in 0..PROPOSALS {
        if expired(end) {
            break;
        }
        attempted += 1;
        let key = seed.wrapping_add((proposal as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut rng = Rng::new(key);
        let routes = if mutation {
            mutate(
                &model,
                &best.routes,
                PENALTY,
                proposal % 2 == 0,
                &mut rng,
                end,
            )
        } else {
            exchange(&model, &best.routes, &donor.routes, PENALTY, &mut rng, end)
        };
        let Some(routes) = routes.filter(|routes| routes.len() <= inst.n()) else {
            continue;
        };
        // Local shuffles its internal order in place, so give each proposal
        // a fresh Local to keep education independent of previous proposals.
        let Some(mut local) = Local::new(&model, end) else {
            break;
        };
        if expired(end) {
            break;
        }
        let mut state = State::new(&model, routes);
        if !local.improve(
            &model,
            &mut state,
            PENALTY,
            true,
            &mut rng,
            end,
            &mut IlsTrace::default(),
        ) || expired(end)
        {
            break;
        }
        let routes: Vec<_> = state
            .routes
            .iter()
            .filter(|profile| !profile.nodes.is_empty())
            .map(|profile| model.expand(&profile.nodes))
            .collect();
        let Some(edges) = directed_edges(activities, &routes, end) else {
            continue;
        };
        if edges == best_edges || edges == donor_edges {
            continue;
        }
        let checked = inst.evaluate(&routes);
        if expired(end) {
            break;
        }
        let Ok(child) = checked else {
            continue;
        };
        feasible += 1;
        if winner.as_ref().is_none_or(|old| child.cost < old.cost) {
            winner = Some(child);
        }
    }
    (winner, attempted, feasible)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(n: usize) -> Instance {
        Instance::new(
            2 * n.max(1) as i64,
            vec![1; n],
            vec![1; n],
            vec![vec![0; n + 1]; n + 1],
        )
        .unwrap()
    }

    #[test]
    fn directed_edges_include_depot_boundary_and_ignore_route_order() {
        let a = vec![vec![1, 2], vec![3, 4]];
        let reordered = vec![vec![3, 4], vec![1, 2]];
        let reversed = vec![vec![2, 1], vec![3, 4]];
        let joined = vec![vec![1, 2, 3, 4]];
        let edges = directed_edges(4, &a, None);
        assert!(edges.is_some());
        assert_eq!(edges, directed_edges(4, &reordered, None));
        assert_ne!(edges, directed_edges(4, &reversed, None));
        assert_ne!(edges, directed_edges(4, &joined, None));
    }

    #[test]
    fn crossover_and_mutation_return_verified_deterministic_offspring() {
        let inst = fixture(8);
        let best = inst.fallback();
        let donor = inst
            .evaluate(&[(1..=16).step_by(2).collect(), (2..=16).step_by(2).collect()])
            .unwrap();
        let best_edges = directed_edges(16, &best.routes, None);
        let donor_edges = directed_edges(16, &donor.routes, None);
        for (recipient, donor) in [(&best, &donor), (&donor, &best)] {
            for mutation in [false, true] {
                let result = propose(&inst, recipient, donor, 13, mutation, None);
                assert_eq!(result, propose(&inst, recipient, donor, 13, mutation, None));
                assert_eq!(result.1, PROPOSALS);
                assert!(
                    (1..=PROPOSALS).contains(&result.2),
                    "mutation={mutation} recipient routes={}",
                    recipient.routes.len()
                );
                let child = result.0.unwrap();
                assert_eq!(inst.evaluate(&child.routes), Ok(child.clone()));
                assert!(child.routes.len() <= inst.n());
                let edges = directed_edges(16, &child.routes, None);
                assert_ne!(edges, best_edges);
                assert_ne!(edges, donor_edges);
            }
        }
    }

    #[test]
    fn crossover_can_keep_a_partial_block_from_a_single_donor_route() {
        let inst = fixture(8);
        let best = inst.fallback();
        let donor = inst.evaluate(&[(1..=16).collect()]).unwrap();
        let (child, attempted, feasible) = propose(&inst, &best, &donor, 13, false, None);
        assert_eq!(attempted, PROPOSALS);
        assert!(feasible > 0);
        let child = child.unwrap();
        assert_eq!(inst.evaluate(&child.routes), Ok(child));
    }

    #[test]
    fn expiry_and_empty_instance_attempt_no_proposals() {
        let inst = fixture(2);
        let parent = inst.fallback();
        for mutation in [false, true] {
            assert_eq!(
                propose(&inst, &parent, &parent, 13, mutation, Some(Instant::now())),
                (None, 0, 0)
            );
            let empty = fixture(0);
            let parent = empty.fallback();
            assert_eq!(
                propose(&empty, &parent, &parent, 13, mutation, None),
                (None, 0, 0)
            );
        }
    }

    #[test]
    fn identical_parents_and_single_legal_tour_produce_no_distinct_child() {
        let inst = fixture(1);
        let parent = inst.fallback();
        for mutation in [false, true] {
            assert_eq!(
                propose(&inst, &parent, &parent, 13, mutation, None),
                (None, PROPOSALS, 0)
            );
        }
    }
}
