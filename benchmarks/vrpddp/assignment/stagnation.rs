//! Intervene only on a stalled single-worker search. No shared state across runs.
use super::{offspring, valid, Instance, Solution};
use crate::vrpddp::{ils, IlsMode};
use std::time::{Duration, Instant};

fn successors(s: &Solution) -> Vec<usize> {
    let mut edges = vec![0; 1 + s.routes.iter().map(Vec::len).sum::<usize>()];
    for route in &s.routes {
        for pair in route.windows(2) {
            edges[pair[0]] = pair[1];
        }
    }
    edges
}

fn within(child: i64, best: i64, percent: i128) -> bool {
    i128::from(child) * 100 <= i128::from(best) * percent
}

#[derive(Default)]
pub(in crate::vrpddp) struct Policy {
    archive: Vec<(Vec<usize>, Solution)>,
    seed: u64,
    active: bool,
    mutation: bool,
    attempts: usize,
    distinct: usize,
    adoptions: usize,
    checks: Vec<[i64; 5]>,
}

impl Policy {
    fn remember(&mut self, cover: Solution) {
        let pattern = successors(&cover);
        self.archive.retain(|(edges, _)| edges != &pattern);
        if self.archive.len() == 12 {
            self.archive.remove(0);
        }
        self.archive.push((pattern, cover));
    }

    pub(in crate::vrpddp) fn offer(
        &mut self,
        inst: &Instance,
        it: u64,
        last: u64,
        best: &Solution,
        current: Option<Solution>,
        end: Option<Instant>,
    ) -> Option<(Solution, Option<Instant>)> {
        if self.checks.len() >= 16 {
            return None;
        }
        self.remember(best.clone());
        if let Some(s) = current {
            self.remember(s);
        }
        if it - last < 384 || self.checks.last().is_some_and(|c| it - (c[0] as u64) < 768) {
            return None;
        }
        let pattern = successors(best);
        let (_, donor) = self
            .archive
            .iter()
            .filter(|(edges, s)| *edges != pattern && within(s.cost, best.cost, 105))
            .max_by_key(|(edges, _)| edges.iter().zip(&pattern).filter(|(a, b)| a != b).count())?;
        if !valid(end) {
            return None;
        }
        let deadline = end.map(|e| e.min(Instant::now() + Duration::from_millis(16)));
        let key = self.seed ^ it.wrapping_mul(0xd6e8feb86659fd93);
        let (child, attempts, distinct) =
            offspring::propose(inst, best, donor, key, self.mutation, deadline);
        self.attempts += attempts;
        self.distinct += distinct;
        self.checks.push([
            it as i64,
            best.cost,
            donor.cost,
            child.as_ref().map_or(-1, |s| s.cost),
            0,
        ]);
        child
            .filter(|c| self.active && within(c.cost, best.cost, 101) && valid(deadline))
            .map(|c| (c, deadline))
    }

    pub(in crate::vrpddp) fn adopted(&mut self) {
        self.adoptions += 1;
        self.checks.last_mut().unwrap()[4] = 1;
    }
}

pub(super) fn run(inst: &Instance, floor: &Solution, arm: &str, ms: u64, work: u64, seed: u64) {
    let begin = Instant::now();
    let end = (ms > 0).then(|| begin + Duration::from_micros(ms * 990));
    assert!(matches!(arm, "c" | "mut" | "x" | "shadow" | "probe"));
    let mut policy = Policy {
        seed,
        active: matches!(arm, "mut" | "x"),
        mutation: matches!(arm, "mut" | "probe"),
        ..Default::default()
    };
    let safety = inst.fallback();
    let out = if arm == "c" {
        ils::run(inst, IlsMode::Separate, seed, work, end, &safety, 0)
    } else {
        ils::controller::run_stalled(inst, seed, work, end, &safety, &mut policy)
    }
    .unwrap();
    let best = if floor.cost < out.best.cost {
        floor
    } else {
        &out.best
    };
    assert_eq!(&inst.evaluate(&best.routes).unwrap(), best);
    assert!(best.routes.len() <= inst.n());
    let us = begin.elapsed().as_micros();
    let events: Vec<_> = out
        .trace
        .best_events
        .iter()
        .map(|&(i, _, cost)| [i as i64, cost])
        .collect();
    let stats = format!(
        r#"{{"iterations":{},"adoptions":{},"attempts":{},"distinct":{},"events":{:?},"checks":{:?}}}"#,
        out.iterations, policy.adoptions, policy.attempts, policy.distinct, events, policy.checks
    );
    let hwm = std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<usize>()
        .unwrap();
    println!(
        r#"{{"cost":{},"routes":{:?},"stats":{stats},"us":{us},"hwm_kib":{hwm}}}"#,
        best.cost, best.routes
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // The passive arms must leave the C0 trajectory untouched at fixed work.
    #[test]
    fn passive_arms_reproduce_c0_at_fixed_work() {
        let n = 12;
        let points: Vec<_> = (0..=n as i64).map(|i| ((i * 7) % 5, (i * 3) % 4)).collect();
        let matrix = points
            .iter()
            .map(|a| points.iter().map(|b| (a.0 - b.0).abs() + (a.1 - b.1).abs()).collect())
            .collect();
        let inst = Instance::new(
            6,
            (1..=n as i64).map(|i| 1 + i % 3).collect(),
            (1..=n as i64).map(|i| 1 + (i * 2) % 3).collect(),
            matrix,
        )
        .unwrap();
        let safety = inst.fallback();
        let c0 = ils::run(&inst, IlsMode::Separate, 530, 4000, None, &safety, 0).unwrap();
        let events = |o: &ils::IlsOutcome| {
            o.trace.best_events.iter().map(|&(i, _, cost)| (i, cost)).collect::<Vec<_>>()
        };
        for mutation in [false, true] {
            let mut policy = Policy { seed: 530, mutation, ..Default::default() };
            let out =
                ils::controller::run_stalled(&inst, 530, 4000, None, &safety, &mut policy).unwrap();
            assert!(!policy.checks.is_empty(), "the fixture must trigger offers");
            assert_eq!(policy.adoptions, 0);
            assert_eq!(out.best, c0.best);
            assert_eq!(out.iterations, c0.iterations);
            assert_eq!(out.accepted, c0.accepted);
            assert_eq!(events(&out), events(&c0));
        }
    }
}
