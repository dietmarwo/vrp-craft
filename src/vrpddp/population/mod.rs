//! Population worker for independently assignable pickup and delivery services.
//! The peer sends covers in one direction only, so its trajectory stays intact.
mod decode;
mod inherit;
mod relink;
mod repair;

use super::ils::{Descent, Exchange, IlsMode, IlsOutcome, IlsTrace};
use super::{Instance, Options, Solution, Strategy};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const SIZE: usize = 12;
type Counts = BTreeMap<&'static str, u64>;

#[derive(PartialEq, Eq)]
struct Signature {
    // Directed incidences include depot departures and returns. Vehicle labels
    // do not occur in the signature. The zero slot is unused.
    edges: Vec<(usize, usize)>,
    split: Vec<u8>,
}

impl Signature {
    fn new(n: usize, plan: &Solution) -> Self {
        let mut edges = vec![(0, 0); 2 * n + 1];
        let mut vehicle = vec![0; 2 * n + 1];
        for (r, route) in plan.routes.iter().enumerate() {
            let mut prev = 0;
            for &id in route {
                vehicle[id] = r;
                edges[id].0 = prev;
                if prev != 0 {
                    edges[prev].1 = id;
                }
                prev = id;
            }
        }
        let split = (1..=n)
            .map(|i| {
                if edges[i].1 == i + n {
                    0
                } else if vehicle[i] == vehicle[i + n] {
                    1
                } else {
                    2
                }
            })
            .collect();
        Self { edges, split }
    }
    fn distance(&self, other: &Self) -> usize {
        let edges = self
            .edges
            .iter()
            .zip(&other.edges)
            .map(|(a, b)| usize::from(a.0 != b.0) + usize::from(a.1 != b.1))
            .sum::<usize>();
        edges
            + 2 * self
                .split
                .iter()
                .zip(&other.split)
                .filter(|(a, b)| a != b)
                .count()
    }
}

struct Member {
    plan: Solution,
    signature: Signature,
    distance: [usize; SIZE + 1],
}

#[derive(Default)]
struct Population(Vec<Member>);
impl Population {
    fn admit(&mut self, n: usize, plan: Solution) -> bool {
        let signature = Signature::new(n, &plan);
        if self.0.iter().any(|p| p.signature == signature) {
            return false;
        }
        let index = self.0.len();
        let mut distance = [usize::MAX; SIZE + 1];
        for (i, other) in self.0.iter_mut().enumerate() {
            let d = signature.distance(&other.signature);
            distance[i] = d;
            other.distance[index] = d;
        }
        self.0.push(Member {
            plan,
            signature,
            distance,
        });
        if index < SIZE {
            return true;
        }
        let mut order: Vec<_> = (0..=SIZE).collect();
        order.sort_by_key(|&i| self.0[i].plan.cost);
        let mut scores = [0; SIZE + 1];
        let best = order[0];
        for (rank, &i) in order.iter().enumerate() {
            scores[i] = rank * 2
        }
        order.sort_by_key(|&i| std::cmp::Reverse(*self.0[i].distance.iter().min().unwrap()));
        for (rank, &i) in order.iter().enumerate() {
            scores[i] += rank
        }
        let victim = (0..=SIZE)
            .filter(|&i| i != best)
            .max_by_key(|&i| scores[i])
            .unwrap();
        self.0.swap_remove(victim);
        for member in &mut self.0 {
            member.distance[victim] = member.distance[SIZE];
            member.distance[SIZE] = usize::MAX;
        }
        victim != index
    }
    fn parents(&self, seed: u64) -> (&Solution, &Solution) {
        let mut x = seed as usize % self.0.len();
        let y = (seed >> 32) as usize % self.0.len();
        if self.0[y].plan.cost < self.0[x].plan.cost {
            x = y
        }
        // Select a distant guide among two distinct alternatives.
        let at = |s: u64| (x + 1 + (s as usize) % (self.0.len() - 1)) % self.0.len();
        let a = at(seed >> 12);
        let b = at(seed >> 41);
        let d = &self.0[x].distance;
        let guide = if d[a] > d[b] { a } else { b };
        (&self.0[x].plan, &self.0[guide].plan)
    }
}

fn tick(c: &mut Counts, key: &'static str) {
    *c.entry(key).or_default() += 1;
}

struct Search<'a> {
    inst: &'a Instance,
    started: Instant,
    pool: Population,
    out: IlsOutcome,
    counts: Counts,
}
impl Search<'_> {
    fn record(&mut self, child: Solution, source: &'static str) -> Result<(), String> {
        let checked = self.inst.evaluate(&child.routes)?;
        if checked.cost != child.cost {
            return Err("population objective mismatch".into());
        }
        let out = &mut self.out;
        out.trace.feasible_candidates += 1;
        out.trace
            .first_feasible
            .get_or_insert_with(|| (out.iterations, self.started.elapsed()));
        if checked.cost < out.best.cost {
            tick(&mut self.counts, source);
            out.best = checked.clone();
            out.improvements += 1;
            out.trace
                .best_events
                .push((out.iterations, self.started.elapsed(), checked.cost));
        }
        if self.pool.admit(self.inst.n(), checked) {
            out.accepted += 1;
        }
        Ok(())
    }
}

pub(super) fn run(
    inst: &Instance,
    options: &Options,
    stage: Strategy,
    end: Option<Instant>,
    safety: &Solution,
    warm: Option<&Solution>,
    exchange: Exchange,
) -> Result<IlsOutcome, String> {
    let started = Instant::now();
    // Fixed work has no effective time cut-off. The same epoch protocol as
    // DualElite makes the peer's offers deterministic in this mode.
    let until = end.unwrap_or_else(|| started + Duration::from_secs(365 * 86400));
    let mut search = Search {
        inst,
        started,
        pool: Population::default(),
        counts: Counts::new(),
        out: IlsOutcome {
            best: safety.clone(),
            pool: vec![],
            iterations: 0,
            accepted: 0,
            improvements: 0,
            trace: IlsTrace::default(),
        },
    };
    search.pool.admit(inst.n(), safety.clone());
    if let Some(w) = warm {
        search.pool.admit(inst.n(), w.clone());
        search.out.trace.warm_started = true;
    }
    let mut joint = Descent::new(inst, IlsMode::Joint, options.seed, end);
    let mut separate = Descent::new(inst, IlsMode::Separate, options.seed.wrapping_add(1), end);
    let mut rng = options.seed;

    for i in 0..options.iterations {
        if Instant::now() >= until {
            break;
        }
        if exchange.due(i) {
            if let (_, Some(plan)) = exchange.share(None) {
                search.out.trace.elite_received += 1;
                search.record(plan, "peer_bests")?;
            }
        }
        let (Some(joint), Some(separate)) = (&mut joint, &mut separate) else {
            break;
        };
        search.out.iterations += 1;
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let seed = rng ^ (rng >> 25);
        let mut origin = "seed_bests";
        let mut next;
        if i < 4 || i % 113 == 0 || search.pool.0.len() < 2 {
            let worker = if i % 2 == 0 {
                &mut *joint
            } else {
                &mut *separate
            };
            tick(&mut search.counts, "seeds");
            next = worker.polish(None, false, &mut search.out.trace)?;
        } else {
            let (a, b) = search.pool.parents(seed);
            if matches!(stage, Strategy::Population | Strategy::PopulationJoint) && i % 37 == 11 {
                tick(&mut search.counts, "repairs");
                let stop = end.map_or(until, |t| t.min(Instant::now() + Duration::from_millis(8)));
                let (candidate, complete) = repair::repair(inst, &search.out.best, b, seed, stop);
                if complete {
                    tick(&mut search.counts, "repair_proofs")
                }
                if candidate.is_some() {
                    tick(&mut search.counts, "repair_gains")
                }
                next = candidate;
                origin = "repair_bests";
            } else if i % 5 == 4 && stage != Strategy::PopulationInherit {
                let mut best = None;
                for (from, guide) in [(a, b), (b, a)] {
                    if Instant::now() >= until {
                        break;
                    }
                    tick(&mut search.counts, "relinks");
                    let (candidate, steps) = relink::relink(inst, from, guide, seed, until);
                    *search.counts.entry("guide_steps").or_default() += steps as u64;
                    best = best.into_iter().chain(candidate).min_by_key(|s| s.cost);
                }
                next = best;
                origin = "relink_bests";
            } else if i % 4 == 1 {
                tick(&mut search.counts, "decodes");
                next = decode::decode(inst, a, seed, until);
                origin = "decode_bests";
            } else {
                tick(&mut search.counts, "inheritances");
                next = inherit::inherit(inst, a, b, seed, until);
                origin = "inherit_bests";
            }
            if next.is_none() && Instant::now() < until {
                next = Some(a.clone());
                origin = "kick_bests";
            }
        }
        if let Some(mut child) = next {
            // Keep the raw operator's best intact if a diversification kick fails.
            let kick = origin == "kick_bests" || seed.checked_rem(7) == Some(0);
            let joined = child.routes.iter().all(|r| {
                r.len() % 2 == 0
                    && r.iter()
                        .step_by(2)
                        .zip(r.iter().skip(1).step_by(2))
                        .all(|(d, p)| d + inst.n() == *p)
            });
            let worker = if joined && seed & 1 == 0 {
                joint
            } else {
                separate
            };
            if let Some(better) = worker.polish(Some(&child), kick, &mut search.out.trace)? {
                if better.cost < child.cost || (kick && child.cost >= search.out.best.cost) {
                    child = better
                }
            }
            search.record(child, origin)?;
        }
    }
    search.counts.insert("members", search.pool.0.len() as u64);
    let signature = Signature::new(inst.n(), &search.out.best);
    for (code, name) in ["paired", "same_route_apart", "cross_route"]
        .into_iter()
        .enumerate()
    {
        search.counts.insert(
            name,
            signature
                .split
                .iter()
                .filter(|&&label| label as usize == code)
                .count() as u64,
        );
    }
    search.out.trace.population = Some(search.counts);
    search.pool.0.sort_by_key(|m| m.plan.cost);
    search.out.pool = search
        .pool
        .0
        .into_iter()
        .flat_map(|m| m.plan.routes)
        .collect();
    Ok(search.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signatures_ignore_vehicle_labels_but_distinguish_both_kinds_of_split() {
        let mut pop = Population::default();
        let mut a = Solution {
            routes: vec![vec![1, 4, 2, 5], vec![3, 6]],
            cost: 10,
        };
        assert!(pop.admit(3, a.clone()));
        a.routes.reverse();
        assert!(!pop.admit(3, a));
        let b = Solution {
            routes: vec![vec![1, 2, 4, 5], vec![3, 6]],
            cost: 11,
        };
        let c = Solution {
            routes: vec![vec![1, 2, 5], vec![3, 6, 4]],
            cost: 12,
        };
        assert!(pop.admit(3, b));
        assert!(pop.admit(3, c));
        for (i, p) in pop.0.iter().enumerate() {
            assert_eq!(p.signature.split[0], i as u8);
            for (j, q) in pop.0.iter().enumerate() {
                assert_eq!(p.distance[j], q.distance[i]);
                assert_eq!(p.signature.distance(&q.signature) == 0, i == j);
            }
        }
    }
    #[test]
    fn distance_cache_survives_repeated_eviction_and_keeps_best() {
        let mut pop = Population::default();
        for id in 0..80 {
            let mut order: Vec<_> = (1..=16).collect();
            order.rotate_left(id % 16);
            order.swap(0, id / 16 + 1);
            pop.admit(
                8,
                Solution {
                    routes: vec![order],
                    cost: id as i64 + 1,
                },
            );
            for (i, a) in pop.0.iter().enumerate() {
                for (j, b) in pop.0.iter().enumerate() {
                    if i != j {
                        assert_eq!(a.distance[j], a.signature.distance(&b.signature));
                    } else {
                        assert_eq!(a.distance[j], usize::MAX);
                    }
                }
            }
        }
        assert_eq!(pop.0.len(), SIZE);
        assert!(pop.0.iter().any(|p| p.plan.cost == 1));
    }
}
