//! Standalone research driver. Never linked into the installed solver.
mod evolution;
mod hgs;
mod recombine;
mod columns;
mod construct;
mod controls;
mod cycles;
mod decode;
mod exchange;
mod fragments;
mod initial_ils;
mod initial_trial;
mod interleave;
mod merge_matching;
mod offspring;
pub(in crate::vrpddp) mod stagnation;
mod packing;
mod partition;
mod reassign;
mod repair;
mod search;
mod starts;

use super::{Instance, Route, Solution};
use std::io::Read;
use std::time::{Duration, Instant};

fn valid(end: Option<Instant>) -> bool {
    end.is_none_or(|v| Instant::now() < v)
}
fn choose(
    inst: &Instance,
    arm: &str,
    seed: u64,
    end: Option<Instant>,
    count: usize,
) -> (Option<Solution>, usize, String) {
    let started = Instant::now();
    let build_end = end.map(|e| started + e.saturating_duration_since(started).mul_f64(0.80));
    let mut places = 0;
    let spatial = matches!(arm, "paired" | "spatial" | "distance");
    let groups = if spatial {
        construct::build(
            inst,
            arm == "paired",
            arm == "distance",
            build_end,
            &mut places,
        )
    } else {
        vec![]
    };
    let mut decoder = decode::Decoder::new(inst);
    let mut best: Option<Solution> = None;
    let mut history = vec![];
    let mut first = 0;
    for i in 0..count.min(4) {
        if !valid(end) {
            break;
        }
        let key = seed.wrapping_add(i as u64);
        let raw = if spatial {
            groups.get(i).and_then(|g| decoder.cover(g, None, end))
        } else {
            controls::start(inst, arm, key, end)
        };
        let Some(raw) = raw else { continue };
        let checked = inst.evaluate(&raw.routes).unwrap();
        if !valid(end) {
            break;
        }
        if first == 0 {
            first = started.elapsed().as_micros()
        }
        let sol = if arm == "randomstart" {
            checked.clone()
        } else {
            controls::descend(inst, &checked, key, end)
        };
        history.push((checked.cost, sol.cost));
        if best.as_ref().is_none_or(|b| sol.cost < b.cost) {
            best = Some(sol)
        }
    }
    let h: Vec<_> = history.iter().map(|&(x, y)| [x, y]).collect();
    (
        best,
        history.len(),
        format!(
            r#"{{"placements":{places},"dp_states":{},"first_us":{first},"raw_post":{h:?}}}"#,
            decoder.states
        ),
    )
}

fn terminal(
    inst: &Instance,
    start: &Solution,
    arm: &str,
    seed: u64,
    end: Option<Instant>,
    limit: usize,
) -> (Solution, usize, String) {
    if arm == "decode" || arm == "descent" {
        let mut best = start.clone();
        let mut decoder = decode::Decoder::new(inst);
        let mut completed = 0;
        let mut progress = vec![];
        for i in 0..limit {
            if !valid(end) {
                break;
            }
            let next = if arm == "decode" {
                let mut routes = vec![];
                for r in &best.routes {
                    let Some(new) = decoder.route(r, None, end) else {
                        break;
                    };
                    routes.push(if inst.route_cost(&new) < inst.route_cost(r) {
                        new
                    } else {
                        r.clone()
                    });
                }
                if routes.len() != best.routes.len() {
                    break;
                }
                inst.evaluate(&routes).unwrap()
            } else {
                controls::descend(inst, &best, seed.wrapping_add(i as u64), end)
            };
            if !valid(end) {
                break;
            }
            completed += 1;
            if next.cost < best.cost {
                best = next;
                progress.push([completed as i64, best.cost])
            }
            if arm == "decode" {
                break;
            }
        }
        (
            best,
            completed,
            format!(
                r#"{{"dp_states":{},"improvements":{progress:?}}}"#,
                decoder.states
            ),
        )
    } else {
        let mut step = seed;
        search::run(inst, start, arm, seed, end, limit, |s, e| {
            let t = controls::descend(inst, s, step, e);
            step = step.wrapping_add(1);
            t
        })
    }
}

pub(crate) fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(
        args.len(),
        9,
        "mode arm milliseconds work seed checkpoint intervention_ms proposals"
    );
    let mode = args[1].as_str();
    let arm = args[2].as_str();
    let num = |i: usize| args[i].parse::<u64>().unwrap();
    let ms = num(3);
    let work = num(4);
    let seed = num(5);
    let checkpoint = num(6);
    let budget = num(7);
    let count = num(8) as usize;
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    if mode == "matching" {
        merge_matching::probe(&input);
        return;
    }
    let mut numbers = input.split_whitespace().map(|s| s.parse::<i64>().unwrap());
    let mut pop = || numbers.next().unwrap();
    let n = usize::try_from(pop()).unwrap();
    let cap = pop();
    let d = (0..n).map(|_| pop()).collect();
    let p = (0..n).map(|_| pop()).collect();
    let matrix = (0..=n).map(|_| (0..=n).map(|_| pop()).collect()).collect();
    let inst = Instance::new(cap, d, p, matrix).unwrap();
    let mut read_cover = || {
        let routes: Vec<Route> = (0..pop())
            .map(|_| (0..pop()).map(|_| pop() as usize).collect())
            .collect();
        inst.evaluate(&routes).unwrap()
    };
    if mode == "evolve" {
        let floor = read_cover();
        let parents: Vec<_> = (0..count).map(|_| read_cover()).collect();
        assert!(numbers.next().is_none());
        evolution::run(&inst, &floor, &parents, arm, ms, work as usize, seed);
        return;
    }
    if mode == "stalled" {
        let floor = read_cover();
        assert!(numbers.next().is_none());
        stagnation::run(&inst, &floor, arm, ms, work, seed);
        return;
    }
    // Initial construction is deliberately unable to consume an endpoint.
    if mode == "initial" {
        let floor = read_cover();
        assert!(numbers.next().is_none(), "expected only a safety cover");
        initial_trial::run(
            &inst,
            &floor,
            arm,
            ms,
            work as usize,
            seed,
            checkpoint as usize,
            budget as usize,
            count != 0,
        );
        return;
    }
    let reference = read_cover();
    let floor = read_cover();
    if mode == "frozen" {
        exchange::frozen(&inst, &reference, work);
        return;
    }
    if mode == "exchange" {
        exchange::run(
            &inst,
            &reference,
            arm,
            ms,
            work as usize,
            checkpoint as usize,
            count,
        );
        // Linux diagnostics only, outside of the search clock.
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            if let Some(row) = status.lines().find(|l| l.starts_with("VmHWM:")) {
                eprintln!("{row}");
            }
        }
        return;
    }
    if mode == "oracle" {
        let slots: Vec<_> = (0..3).map(|_| pop() as usize).collect();
        let ids: Vec<_> = (0..pop()).map(|_| pop() as usize).collect();
        exchange::oracle(&inst, &reference, arm, &slots, &ids);
        return;
    }
    // Fragment histories are trusted benchmark inputs, never read by the released solver.
    if mode == "reassign" {
        let early = read_cover();
        let late = read_cover();
        let begin = Instant::now();
        let end = (ms > 0).then(|| begin + Duration::from_millis(ms));
        let report = reassign::run(
            &inst,
            &reference,
            &early,
            &late,
            arm,
            seed,
            end,
            count as u64,
        );
        let result = &report.result;
        assert_eq!(inst.evaluate(&result.routes).unwrap(), *result);
        let elapsed = begin.elapsed().as_micros();
        let movement = search::distance(&reference, result);
        println!(
            r#"{{"cost":{},"routes":{:?},"completed":{},"fallback":false,"us":{},"distance":{},"detail":{}}}"#,
            result.cost,
            result.routes,
            report.pool.proposals,
            elapsed,
            movement,
            report.log()
        );
        return;
    }
    let begin = Instant::now();
    let end = (ms > 0).then(|| begin + Duration::from_millis(ms));
    let mut fallback = false;
    let (mut result, completed, details) = match mode {
        "start" => {
            let (sol, done, info) = choose(&inst, arm, seed, end, count);
            fallback = sol.is_none();
            (sol.unwrap_or_else(|| floor.clone()), done, info)
        }
        "p7control" => terminal(
            &inst,
            &reference,
            arm,
            seed,
            end.map(|_| begin + Duration::from_micros(ms * 990)),
            count,
        ),
        "terminal" => terminal(&inst, &reference, arm, seed, end, count),
        "resume" => {
            let mut detail = "{}".to_string();
            let mut proposals = 0;
            let safety = inst.fallback();
            let init = if let Some(a) = arm.strip_prefix("init_") {
                choose(
                    &inst,
                    a,
                    seed,
                    end.map(|e| e.min(begin + Duration::from_millis(budget))),
                    count,
                )
                .0
            } else {
                None
            };
            let mut intervene = |i: u64, best: &Solution| {
                let t = Instant::now();
                let sub = if budget == 0 {
                    None
                } else {
                    Some(end.map_or(t + Duration::from_millis(budget), |e| {
                        e.min(t + Duration::from_millis(budget))
                    }))
                };
                let key = seed.wrapping_add(i);
                eprintln!(
                    r#"{{"event":"snapshot","iteration":{i},"cost":{},"routes":{:?}}}"#,
                    best.cost, best.routes
                );
                let import = match arm {
                    "noop" => None,
                    "perturb" => controls::perturb(&inst, best, key, sub),
                    "reset" => Some(best.clone()),
                    "standard" => controls::start(&inst, "randomstart", key, sub),
                    a if a.starts_with("inject_") => choose(&inst, &a[7..], key, sub, count).0,
                    a => {
                        let (s, done, log) =
                            terminal(&inst, best, &format!("{a}-import"), key, sub, count);
                        detail = log;
                        proposals = done;
                        (s.routes != best.routes).then_some(s)
                    }
                };
                if let Some(s) = &import {
                    assert_eq!(inst.evaluate(&s.routes).unwrap().cost, s.cost);
                    eprintln!(
                        r#"{{"event":"offer","iteration":{i},"cost":{},"routes":{:?}}}"#,
                        s.cost, s.routes
                    );
                }
                import
            };
            let checkpoints = if checkpoint > 0 {
                vec![checkpoint]
            } else {
                vec![]
            };
            let out = super::ils::controller::experiment(
                &inst,
                seed,
                work,
                end,
                &safety,
                init.as_ref(),
                &checkpoints,
                &mut intervene,
            )
            .unwrap();
            let tr = out.trace;
            let events: Vec<_> = tr
                .best_events
                .iter()
                .map(|(i, _, c)| [*i as i64, *c])
                .collect();
            let meta = format!(
                r#"{{"proposals":{proposals},"accepted":{},"events":{events:?},"attempted_moves":{:?},"accepted_moves":{:?},"candidate_positions":{},"fragment_queries":{},"cached_fragments":{},"full_scans":{},"restricted_scans":{},"feasible_candidates":{},"proposal_log":{detail}}}"#,
                out.accepted,
                tr.attempted_moves,
                tr.accepted_moves,
                tr.candidate_positions,
                tr.fragment_queries,
                tr.cached_fragments,
                tr.full_scans,
                tr.restricted_scans,
                tr.feasible_candidates
            );
            (out.best, out.iterations as usize, meta)
        }
        _ => panic!("unknown mode"),
    };
    if mode == "resume" && floor.cost < result.cost {
        fallback = true;
        result = floor
    }
    assert_eq!(inst.evaluate(&result.routes).unwrap(), result);
    let elapsed = begin.elapsed().as_micros();
    let movement = search::distance(&reference, &result);
    println!(
        r#"{{"cost":{},"routes":{:?},"completed":{completed},"fallback":{fallback},"us":{elapsed},"distance":{movement},"detail":{details}}}"#,
        result.cost, result.routes
    );
}
