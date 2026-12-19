//! Single-worker research race. Only the offline modes accept extra covers.
use super::{hgs, recombine, Instance, Solution};
use crate::vrpddp::{ils, IlsMode};
use std::time::{Duration, Instant};

fn descend(
    inst: &Instance,
    start: Option<&Solution>,
    seed: u64,
    work: usize,
    end: Option<Instant>,
) -> (Solution, u64) {
    let safety = inst.fallback();
    let out = if let Some(w) = start {
        let (exchange, peer) = ils::Exchange::pair(work as u64, false);
        drop(peer);
        ils::run_elite(
            inst,
            IlsMode::Separate,
            seed,
            work as u64,
            end,
            &safety,
            0,
            Some(w),
            exchange,
        )
    } else {
        ils::run(inst, IlsMode::Separate, seed, work as u64, end, &safety, 0)
    }
    .expect("invalid initial solution");
    let best = match start {
        Some(w) if w.cost <= out.best.cost => w.clone(),
        _ => out.best,
    };
    (best, out.iterations)
}

fn epochs(
    inst: &Instance,
    safety: &Solution,
    mix: bool,
    seed: u64,
    work: usize,
    begin: Instant,
    end: Option<Instant>,
) -> (Solution, String) {
    let phase = |k: u32| end.map(|e| begin + e.duration_since(begin).mul_f64(f64::from(k) / 10.0));
    let mut pool = Vec::new();
    let mut best = safety.clone();
    let mut iterations = 0;
    let mut merges = 0;
    let mut rows = Vec::new();
    for i in 0..7 {
        let deadline = phase(if i < 4 { i + 1 } else { 6 + (i - 4) * 2 });
        if !super::valid(deadline) {
            continue;
        }
        let mut start = None;
        let mut nodes = 0;
        let mut proved = false;
        let before = best.cost;
        let tic = Instant::now();
        if i >= 4 {
            if mix && pool.len() > 1 {
                let cutoff = deadline.map(|t| t.min(tic + Duration::from_millis(25)));
                let (child, proof, visited) = recombine::combine(inst, &pool, cutoff, 50_000);
                nodes = visited;
                proved = proof;
                if child.cost < best.cost {
                    assert_eq!(inst.evaluate(&child.routes).unwrap(), child);
                    merges += 1;
                    best = child.clone();
                    pool.push(child);
                }
            }
            start = Some(best.clone());
        }
        let after = best.cost;
        let master_us = if end.is_some() {
            tic.elapsed().as_micros()
        } else {
            0
        };
        let (r, num) = descend(
            inst,
            start.as_ref(),
            seed.wrapping_add(u64::from(i)),
            work,
            deadline,
        );
        iterations += num;
        if r.cost < best.cost {
            best = r.clone();
        }
        if r.routes.len() <= inst.n() {
            pool.push(r.clone());
        }
        rows.push(format!(r#"{{"phase":{i},"iterations":{num},"before":{before},"after":{after},"polished":{},"nodes":{nodes},"proved":{proved},"master_us":{master_us}}}"#,r.cost));
    }
    (
        best,
        format!(
            r#"{{"iterations":{iterations},"merges":{merges},"phases":[{}]}}"#,
            rows.join(",")
        ),
    )
}

pub(super) fn run(
    inst: &Instance,
    floor: &Solution,
    parents: &[Solution],
    arm: &str,
    ms: u64,
    work: usize,
    seed: u64,
) {
    let begin = Instant::now();
    let end = (ms != 0).then(|| begin + Duration::from_micros(ms * 990));
    assert!(parents
        .iter()
        .chain([floor])
        .all(|s| s.routes.len() <= inst.n() && inst.evaluate(&s.routes).as_ref() == Ok(s)));
    if !matches!(arm, "combine" | "polish") {
        assert!(parents.is_empty());
    }
    let (mut best, stats) = match arm {
        "c" | "polish" => {
            assert_eq!(parents.len(), usize::from(arm == "polish"));
            let (out, it) = descend(inst, parents.first(), seed, work, end);
            (out, format!(r#"{{"iterations":{it}}}"#))
        }
        "combine" => {
            assert!(!parents.is_empty());
            let (out, proved, nodes) = recombine::combine(inst, parents, end, work);
            (out, format!(r#"{{"proved":{proved},"nodes":{nodes}}}"#))
        }
        "p9" | "restart" => epochs(inst, floor, arm == "p9", seed, work, begin, end),
        "hgs" | "mut" => hgs::run(inst, floor, seed, end, work, arm),
        _ => panic!("unknown evolutionary arm"),
    };
    if arm != "combine" && floor.cost < best.cost {
        best = floor.clone();
    }
    assert_eq!(inst.evaluate(&best.routes).unwrap(), best);
    assert!(best.routes.len() <= inst.n());
    let us = begin.elapsed().as_micros();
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
