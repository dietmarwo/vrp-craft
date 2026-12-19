//! One cold construction and an optional continuation in the disposable mirror.
use super::{choose, initial_ils, merge_matching, valid, Instance, Solution};
use crate::vrpddp::{
    ils::state::{Model, State},
    IlsMode,
};
use std::time::{Duration, Instant};

fn importable(inst: &Instance, s: &Solution) -> bool {
    if s.routes.len() > inst.n() || s.routes.iter().any(|r| inst.route_cost(r).is_none()) {
        return false;
    }
    let model = Model::new(inst, IlsMode::Separate);
    State::from_solution(&model, s)
        .ok()
        .flatten()
        .and_then(|state| state.export(&model).ok())
        .as_ref()
        == Some(s)
}

// Identical order and strict comparisons to Instance::construct. Collect each
// constituent cost without charging the savings computation a second time.
fn savings(inst: &Instance, seed: u64, end: Option<Instant>) -> (Solution, String) {
    let mut best = inst.fallback();
    let mut parts = vec![];
    for paired in [true, false] {
        let t = Instant::now();
        let part = inst.savings(paired, seed, end);
        let cost = part.as_ref().map_or("null".into(), |s| s.cost.to_string());
        parts.push(format!(
            r#"{{"paired":{paired},"cost":{cost},"us":{}}}"#,
            t.elapsed().as_micros()
        ));
        if let Some(s) = part.filter(|s| s.cost < best.cost) {
            best = s;
        }
    }
    (best, format!(r#"{{"modes":[{}]}}"#, parts.join(",")))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    inst: &Instance,
    floor: &Solution,
    arm: &str,
    ms: u64,
    iters: usize,
    seed: u64,
    pair_cap: usize,
    state_cap: usize,
    trace: bool,
) {
    let clock = Instant::now();
    let stop = (ms > 0).then(|| clock + Duration::from_micros(ms * 990));
    let allowance = Duration::from_micros((ms * 150).min(300_000));
    let construct_end = stop.map(|_| clock + allowance.mul_f64(0.9));
    let checked_end = stop.map(|_| clock + allowance);
    let native = inst.fallback();
    let (proposal, info) = match arm {
        "c" => (None, "{}".to_string()),
        "r" | "t" => {
            let (q, _, info) = choose(
                inst,
                if arm == "r" { "regret" } else { "tour" },
                seed,
                construct_end,
                1,
            );
            (q, info)
        }
        "v" => {
            let (s, info) = savings(inst, seed, construct_end);
            (Some(s), info)
        }
        "m" | "e" | "g" => {
            let (s, info) = merge_matching::construct(
                inst,
                arm,
                construct_end,
                pair_cap.min(250_000),
                state_cap.min(8_000_000),
                trace,
            );
            (Some(s), info)
        }
        _ => panic!("unknown initial arm"),
    };
    let raw = proposal.as_ref().unwrap_or(floor);
    assert_eq!(inst.evaluate(&raw.routes).as_ref(), Ok(raw));
    let can_import = proposal.is_some() && importable(inst, raw);
    let on_time = valid(checked_end);
    let offered = proposal
        .as_ref()
        .filter(|s| can_import && on_time && s.cost < floor.cost);
    let setup = clock.elapsed().as_micros();
    let (mut best, ils) = if iters == 0 {
        (offered.unwrap_or(floor).clone(), "null".into())
    } else {
        initial_ils::run(inst, &native, offered, seed, iters, stop)
    };
    if let Some(s) = offered.filter(|s| s.cost < best.cost) {
        best = s.clone();
    }
    if floor.cost < best.cost {
        best = floor.clone();
    }
    assert_eq!(inst.evaluate(&best.routes).unwrap(), best);
    let elapsed = clock.elapsed().as_micros();
    let missed = arm != "c" && offered.is_none();
    let measured = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|s| s.starts_with("VmHWM:"))?
                .split_whitespace()
                .nth(1)?
                .parse::<u64>()
                .ok()
        });
    println!(
        r#"{{"cost":{},"routes":{:?},"start_cost":{},"start_routes":{:?},"importable":{},"constructor_in_time":{},"offered":{},"fallback":{},"constructor":{},"ils":{},"setup_us":{},"us":{},"hwm_kib":{}}}"#,
        best.cost,
        best.routes,
        raw.cost,
        raw.routes,
        can_import,
        on_time,
        offered.is_some(),
        missed,
        info,
        ils,
        setup,
        elapsed,
        measured.unwrap_or(0)
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn savings_matches_native_and_rejects_bad_scores() {
        for n in 2..=30 {
            let inst = Instance::new(
                12,
                vec![3; n],
                vec![2; n],
                (0..=n)
                    .map(|i| (0..=n).map(|j| i.abs_diff(j) as i64 + 1).collect())
                    .collect(),
            )
            .unwrap();
            let (mut s, _) = savings(&inst, 530, None);
            assert_eq!(s, inst.construct(530, None));
            assert!(importable(&inst, &s));
            s.cost += 1;
            assert!(!importable(&inst, &s));
        }
    }
}
