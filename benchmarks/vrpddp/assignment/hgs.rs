//! Single-worker HGS for independently assignable delivery and pickup activities.
use crate::vrpddp::{
    ils::{
        local::Local,
        rng::Rng,
        state::{Fragment, Model, Profile, State},
    },
    IlsMode, IlsTrace, Instance, Route, Solution,
};
use std::cmp::Reverse;
use std::time::Instant;

const POOL_SIZE: usize = 16;
const ELITES: usize = 2;
const CLOSEST: usize = 3;
const PENALTY_INTERVAL: usize = 16;
const STAGNATION: usize = 48;

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

fn forbidden(n: usize, left: usize, right: usize) -> bool {
    left > n && left - n == right
}

#[derive(PartialEq, Eq)]
struct Signature {
    edges: Vec<[usize; 2]>,
    split: Vec<bool>,
}

impl Signature {
    fn new(n: usize, routes: &[Route]) -> Self {
        let mut edges = vec![[0; 2]; 2 * n + 1];
        let mut vehicle = vec![usize::MAX; edges.len()];
        for (index, route) in routes.iter().enumerate() {
            let mut previous = 0;
            for &node in route {
                vehicle[node] = index;
                edges[node][0] = previous;
                if previous != 0 {
                    edges[previous][1] = node;
                }
                previous = node;
            }
        }
        let split = (1..=n)
            .map(|node| vehicle[node] != vehicle[node + n])
            .collect();
        Self { edges, split }
    }

    fn distance(&self, other: &Self) -> usize {
        self.edges
            .iter()
            .zip(&other.edges)
            .map(|(a, b)| usize::from(a[0] != b[0]) + usize::from(a[1] != b[1]))
            .sum::<usize>()
            + 2 * self
                .split
                .iter()
                .zip(&other.split)
                .filter(|(a, b)| a != b)
                .count()
    }
}

struct Individual {
    routes: Vec<Route>,
    signature: Signature,
    distance: i128,
    excess: Vec<i128>,
}

impl Individual {
    fn from_routes(model: &Model<'_>, routes: Vec<Route>) -> Self {
        let signature = Signature::new(model.inst.n(), &routes);
        let mut distance = 0;
        let mut excess = Vec::new();
        for route in &routes {
            let score = route
                .iter()
                .fold(Fragment::default(), |profile, &node| {
                    profile.then(model.atoms[node], model)
                })
                .score(model);
            distance += score.distance;
            if score.excess != 0 {
                excess.push(score.excess);
            }
        }
        Self {
            routes,
            signature,
            distance,
            excess,
        }
    }

    fn feasible(&self) -> bool {
        self.excess.is_empty() && i64::try_from(self.distance).is_ok()
    }

    fn penalized_cost(&self, penalty: f64) -> i128 {
        self.distance
            + self
                .excess
                .iter()
                .map(|&x| (x as f64 * penalty) as i128)
                .sum::<i128>()
    }
}

#[derive(Default)]
struct Pool {
    members: Vec<Individual>,
    distances: Vec<Vec<usize>>,
    fitness: Vec<usize>,
}

impl Pool {
    fn rank(&mut self, penalty: f64) -> Vec<usize> {
        let mut order: Vec<_> = (0..self.members.len()).collect();
        order.sort_by_key(|&i| (self.members[i].penalized_cost(penalty), i));
        let mut fitness = vec![0; order.len()];
        for (rank, &i) in order.iter().enumerate() {
            fitness[i] = 2 * rank;
        }
        let diversity: Vec<_> = self
            .distances
            .iter()
            .map(|row| {
                let mut nearest = row.clone();
                nearest.sort_unstable();
                nearest
                    .iter()
                    .take(CLOSEST.min(order.len().saturating_sub(1)))
                    .sum::<usize>()
            })
            .collect();
        let mut by_diversity = order.clone();
        by_diversity.sort_by_key(|&i| (Reverse(diversity[i]), i));
        for (rank, i) in by_diversity.into_iter().enumerate() {
            fitness[i] += rank;
        }
        self.fitness = fitness;
        order
    }

    fn admit(&mut self, child: Individual, penalty: f64) -> bool {
        if self
            .members
            .iter()
            .any(|other| other.signature == child.signature)
        {
            return false;
        }
        let mut row = Vec::with_capacity(self.members.len() + 1);
        for (other, distances) in self.members.iter().zip(&mut self.distances) {
            let distance = child.signature.distance(&other.signature);
            distances.push(distance);
            row.push(distance);
        }
        row.push(usize::MAX);
        self.distances.push(row);
        self.members.push(child);
        let order = self.rank(penalty);
        if self.members.len() <= POOL_SIZE {
            return true;
        }
        let victim = order
            .into_iter()
            .skip(ELITES)
            .max_by_key(|&i| (self.fitness[i], i))
            .unwrap();
        self.members.remove(victim);
        self.distances.remove(victim);
        for row in &mut self.distances {
            row.remove(victim);
        }
        self.rank(penalty);
        victim != POOL_SIZE
    }
}

#[derive(Default)]
struct Population {
    feasible: Pool,
    infeasible: Pool,
}

impl Population {
    fn len(&self) -> usize {
        self.feasible.members.len() + self.infeasible.members.len()
    }

    fn get(&self, index: usize) -> (&Individual, usize) {
        let size = self.feasible.members.len();
        let (pool, index) = if index < size {
            (&self.feasible, index)
        } else {
            (&self.infeasible, index - size)
        };
        (&pool.members[index], pool.fitness[index])
    }

    fn tournament(&self, rng: &mut Rng, excluded: Option<usize>) -> usize {
        let count = self.len() - usize::from(excluded.is_some());
        let mut draw = || {
            let i = rng.index(count);
            i + usize::from(excluded.is_some_and(|x| i >= x))
        };
        let (a, b) = (draw(), draw());
        if self.get(a).1 <= self.get(b).1 {
            a
        } else {
            b
        }
    }

    fn admit(&mut self, child: Individual, penalty: f64) -> bool {
        if child.feasible() {
            self.feasible.admit(child, penalty)
        } else {
            self.infeasible.admit(child, penalty)
        }
    }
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
    let mut nearby: Vec<_> = donor
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != center)
        .map(|(i, route)| {
            let distance = route
                .iter()
                .map(|&node| model.inst.dist(anchor, node))
                .min()
                .unwrap();
            (distance, i)
        })
        .collect();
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

#[derive(Default)]
struct Stats {
    generations: usize,
    accepted: usize,
    repair_attempts: usize,
    repairs: usize,
    feasible: usize,
    infeasible: usize,
    crossovers: usize,
    mutations: usize,
    restarts: usize,
    penalty_updates: usize,
    events: Vec<[i128; 2]>,
}

impl Stats {
    fn json(&self, population: &Population) -> String {
        let Self {
            generations,
            accepted,
            repair_attempts,
            repairs,
            feasible,
            infeasible,
            crossovers,
            mutations,
            restarts,
            penalty_updates,
            events,
        } = self;
        let feasible_pool = population.feasible.members.len();
        let infeasible_pool = population.infeasible.members.len();
        format!(
            r#"{{"generations":{generations},"accepted":{accepted},"repair_attempts":{repair_attempts},"repairs":{repairs},"feasible":{feasible},"infeasible":{infeasible},"feasible_pool":{feasible_pool},"infeasible_pool":{infeasible_pool},"crossovers":{crossovers},"mutations":{mutations},"restarts":{restarts},"penalty_updates":{penalty_updates},"events":{events:?}}}"#
        )
    }

    fn consider(&mut self, inst: &Instance, child: &Individual, best: &mut Solution) {
        if child.feasible() && child.distance < i128::from(best.cost) {
            let checked = inst
                .evaluate(&child.routes)
                .expect("HGS feasible cover must verify");
            assert_eq!(i128::from(checked.cost), child.distance);
            self.events.push([self.generations as i128, child.distance]);
            *best = checked;
        }
    }
}

struct Educator<'a> {
    model: Model<'a>,
    local: Local,
    rng: Rng,
    end: Option<Instant>,
}

impl<'a> Educator<'a> {
    fn new(inst: &'a Instance, seed: u64, end: Option<Instant>) -> Option<Self> {
        let model = Model::new(inst, IlsMode::Separate);
        let local = Local::new(&model, end)?;
        Some(Self {
            model,
            local,
            rng: Rng::new(seed),
            end,
        })
    }

    fn educate(&mut self, routes: Vec<Route>, penalty: f64) -> Option<Individual> {
        let mut state = State::new(&self.model, routes);
        if !self.local.improve(
            &self.model,
            &mut state,
            penalty,
            true,
            &mut self.rng,
            self.end,
            &mut IlsTrace::default(),
        ) {
            return None;
        }
        let routes: Vec<_> = state
            .routes
            .iter()
            .filter(|profile| !profile.nodes.is_empty())
            .map(|profile| self.model.expand(&profile.nodes))
            .collect();
        Some(Individual::from_routes(&self.model, routes))
    }
}

pub(super) fn run(
    inst: &Instance,
    safety: &Solution,
    seed: u64,
    end: Option<Instant>,
    iters: usize,
    mode: &str,
) -> (Solution, String) {
    assert!(matches!(mode, "hgs" | "mut"));
    let mut stats = Stats::default();
    let mut population = Population::default();
    let mut best = safety.clone();
    if iters == 0 || inst.n() == 0 || expired(end) {
        return (best, stats.json(&population));
    }
    let Some(mut educator) = Educator::new(inst, seed ^ 0x9e3779b97f4a7c15, end) else {
        return (best, stats.json(&population));
    };
    let seed_routes = if safety.routes.len() <= inst.n() {
        safety.routes.clone()
    } else {
        inst.fallback().routes
    };
    let seed_member = Individual::from_routes(&educator.model, seed_routes.clone());
    let mut penalty = (8.0 * seed_member.distance as f64
        / (educator.model.activities as f64 * inst.capacity() as f64))
        .clamp(0.01, 100_000.0);
    population.admit(seed_member, penalty);
    let mut rng = Rng::new(seed);
    let mut stalled = 0;
    let mut feasible_recent = 0;
    for generation in 1..=iters {
        if expired(end) {
            break;
        }
        if stalled == STAGNATION {
            let seed = if best.routes.len() <= inst.n() {
                &best.routes
            } else {
                &seed_routes
            };
            population = Population::default();
            population.admit(
                Individual::from_routes(&educator.model, seed.clone()),
                penalty,
            );
            stats.restarts += 1;
            stalled = 0;
        }

        let parent = population.tournament(&mut rng, None);
        let first = &population.get(parent).0.routes;
        let mut recombinant = None;
        if mode == "hgs" && population.len() > 1 {
            let other = population.tournament(&mut rng, Some(parent));
            let second = &population.get(other).0.routes;
            recombinant =
                exchange(&educator.model, first, second, penalty, &mut rng, end).filter(|child| {
                    let signature = Signature::new(inst.n(), child);
                    signature != population.get(parent).0.signature
                        && signature != population.get(other).0.signature
                });
        }
        let crossed = recombinant.is_some();
        let offspring = if generation == 1 {
            Some(seed_routes.clone())
        } else {
            recombinant.or_else(|| {
                mutate(
                    &educator.model,
                    first,
                    penalty,
                    stalled % 8 == 0,
                    &mut rng,
                    end,
                )
            })
        };
        let Some(routes) = offspring else {
            break;
        };
        let raw = Individual::from_routes(&educator.model, routes);
        let education_penalty = if generation == 1 {
            (10.0 * penalty).max(1.0)
        } else {
            penalty
        };
        let child = educator.educate(raw.routes.clone(), education_penalty);
        if expired(end) {
            break;
        }
        let Some(child) = child else {
            break;
        };
        stats.generations = generation;
        stats.crossovers += usize::from(crossed);
        stats.mutations += usize::from(!crossed && generation > 1);
        let before = best.cost;
        // When low-penalty education trades feasibility for distance, keep a
        // verified improvement discovered before education.
        let prior = best.cost;
        stats.consider(inst, &raw, &mut best);
        if best.cost < prior {
            stats.accepted += usize::from(population.admit(raw, penalty));
        }
        stats.consider(inst, &child, &mut best);
        if child.feasible() {
            stats.feasible += 1;
            feasible_recent += 1;
            stats.accepted += usize::from(population.admit(child, penalty));
        } else {
            stats.infeasible += 1;
            let repaired = if rng.index(2) == 0 {
                stats.repair_attempts += 1;
                educator.educate(child.routes.clone(), 10.0 * penalty)
            } else {
                None
            };
            stats.accepted += usize::from(population.admit(child, penalty));
            if let Some(child) = repaired.filter(|child| child.feasible() && !expired(end)) {
                stats.repairs += 1;
                stats.consider(inst, &child, &mut best);
                stats.accepted += usize::from(population.admit(child, penalty));
            }
        }
        if best.cost < before {
            stalled = 0;
        } else {
            stalled += 1;
        }
        if generation % PENALTY_INTERVAL == 0 {
            let old = penalty;
            let ratio = feasible_recent as f64 / PENALTY_INTERVAL as f64;
            if ratio < 0.15 {
                penalty = (1.2 * penalty).min(100_000.0);
            } else if ratio > 0.35 {
                penalty = (0.85 * penalty).max(0.01);
            }
            if penalty != old {
                stats.penalty_updates += 1;
                population.infeasible.rank(penalty);
            }
            feasible_recent = 0;
        }
    }
    (best, stats.json(&population))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Instance {
        let n = 8;
        let matrix = (0..=n)
            .map(|a: usize| {
                (0..=n)
                    .map(|b| if a == b { 3 } else { 4 + a.abs_diff(b) as i64 })
                    .collect()
            })
            .collect();
        Instance::new(
            8,
            vec![5, 1, 7, 0, 2, 4, 1, 5],
            vec![2, 6, 0, 5, 1, 8, 2, 4],
            matrix,
        )
        .unwrap()
    }

    fn verify_activities(model: &Model<'_>, routes: Vec<Route>) {
        assert!(routes.len() <= model.inst.n());
        let mut cover: Vec<_> = routes.iter().flatten().copied().collect();
        cover.sort_unstable();
        assert_eq!(cover, (1..=model.activities).collect::<Vec<_>>());
        assert!(routes.iter().all(|route| !route.is_empty()
            && route
                .windows(2)
                .all(|e| !forbidden(model.inst.n(), e[0], e[1]))));
        let member = Individual::from_routes(model, routes);
        assert_eq!(
            member.feasible(),
            model.inst.evaluate(&member.routes).is_ok()
        );
    }

    #[test]
    fn exchange_and_mutation_keep_expanded_coverage() {
        let inst = fixture();
        let fallback = inst.fallback();
        let model = Model::new(&inst, IlsMode::Separate);
        let mixed = vec![
            vec![2, 11],
            vec![1, 4, 9, 10],
            vec![3, 5, 12, 13],
            vec![6, 7, 8, 14, 15, 16],
        ];
        let one_route = vec![(1..=model.activities).collect()];
        for seed in 0..80 {
            let mut rng = Rng::new(seed);
            for (a, b) in [
                (&fallback.routes, &mixed),
                (&one_route, &mixed),
                (&mixed, &one_route),
            ] {
                let crossed = exchange(&model, a, b, 2.0, &mut rng, None).unwrap();
                verify_activities(&model, crossed);
                let mutated = mutate(&model, a, 2.0, seed % 2 == 0, &mut rng, None).unwrap();
                verify_activities(&model, mutated);
            }
        }
    }

    #[test]
    fn exact_profiles_detect_interior_peak() {
        let inst = Instance::new(4, vec![4, 0], vec![0, 4], vec![vec![0; 3]; 3]).unwrap();
        let model = Model::new(&inst, IlsMode::Separate);
        let child = Individual::from_routes(&model, vec![vec![4, 1, 2, 3]]);
        assert!(!child.feasible());
        assert_eq!(child.excess, vec![4]);
        assert_eq!(child.penalized_cost(2.0), 8);
    }

    #[test]
    fn fixed_work_repeats_and_returns_checked_incumbents() {
        let inst = fixture();
        let safety = inst.fallback();
        for mode in ["hgs", "mut"] {
            let (result, stats) = run(&inst, &safety, 13, None, 70, mode);
            assert_eq!(inst.evaluate(&result.routes), Ok(result.clone()));
            assert!(result.cost <= safety.cost);
            assert!(stats.contains(r#""generations":70"#));
            assert_eq!(stats.contains(r#""crossovers":0,"#), mode == "mut");
            assert!(!stats.contains(r#""penalty_updates":0,"#));
            assert_eq!(run(&inst, &safety, 13, None, 70, mode), (result, stats));
        }
    }

    #[test]
    fn zero_work_and_expiration_return_safety() {
        let inst = fixture();
        let safety = inst.fallback();
        let zero = run(&inst, &safety, 13, None, 0, "hgs");
        assert_eq!(zero.0, safety);
        assert!(zero.1.contains(r#""generations":0"#));
        assert_eq!(
            run(&inst, &safety, 13, Some(Instant::now()), 10, "hgs"),
            zero
        );
    }
}
