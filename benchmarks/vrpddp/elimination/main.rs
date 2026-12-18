//! Standalone benchmark driver for native route elimination and descent.
#![allow(dead_code, unused_imports)]

mod operator;
#[path = "native.rs"]
mod vrpddp;

use operator::{eliminate, verify, Limits};
use std::fmt::Write as _;
use std::io::{self, Read};
use std::str::FromStr;
use std::time::{Duration, Instant};
use vrpddp::{IlsTrace, Instance, Solution};

fn take<T: FromStr>(tokens: &mut std::str::SplitWhitespace) -> Result<T, String> {
    tokens
        .next()
        .ok_or_else(|| "missing token".to_string())?
        .parse()
        .map_err(|_| "invalid numeric token".into())
}

fn input() -> Result<(Instance, i64, Vec<Vec<usize>>), String> {
    let mut buffer = String::new();
    io::stdin()
        .read_to_string(&mut buffer)
        .map_err(|e| e.to_string())?;
    let mut tokens = buffer.split_whitespace();
    let n: usize = take(&mut tokens)?;
    let capacity = take(&mut tokens)?;
    let cost = take(&mut tokens)?;
    let count = take(&mut tokens)?;
    let delivery = (0..n)
        .map(|_| take(&mut tokens))
        .collect::<Result<_, _>>()?;
    let pickup = (0..n)
        .map(|_| take(&mut tokens))
        .collect::<Result<_, _>>()?;
    let matrix = (0..=n)
        .map(|_| (0..=n).map(|_| take(&mut tokens)).collect())
        .collect::<Result<_, _>>()?;
    let mut routes = Vec::new();
    for _ in 0..count {
        let size: usize = take(&mut tokens)?;
        routes.push(
            (0..size)
                .map(|_| take(&mut tokens))
                .collect::<Result<_, _>>()?,
        );
    }
    if tokens.next().is_some() {
        return Err("trailing data".into());
    }
    Ok((
        Instance::new(capacity, delivery, pickup, matrix)?,
        cost,
        routes,
    ))
}

fn as_json(solution: &Solution) -> String {
    let mut buffer = format!("{{\"objective_value\":{},\"routes\":[", solution.cost);
    for (i, route) in solution.routes.iter().enumerate() {
        if i > 0 {
            buffer.push(',');
        }
        buffer.push_str("[0,");
        for node in route {
            write!(buffer, "{node},").unwrap();
        }
        buffer.push_str("0]");
    }
    buffer.push_str("]}");
    buffer
}

fn read_arg(name: &str, arg: Option<String>) -> Result<u64, String> {
    let raw = arg.ok_or_else(|| format!("missing {name}"))?;
    raw.parse().map_err(|_| format!("invalid {name}"))
}

fn option(value: Option<impl ToString>) -> String {
    value
        .map(|number| number.to_string())
        .unwrap_or_else(|| "null".into())
}

fn worker_status() -> (Option<u64>, Option<u64>) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let parse = |name| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|field| field.split_whitespace().next())
            .and_then(|value| value.parse().ok())
    };
    (parse("VmHWM:"), parse("Threads:"))
}

fn run() -> Result<String, String> {
    let started = Instant::now();
    let mut args = std::env::args().skip(1);
    let arm = args.next().ok_or("missing arm")?;
    let (control, max_depth, random) = match arm.as_str() {
        "E0" => (true, 0, false),
        "E1" => (false, 0, false),
        "E2" => (false, 1, false),
        "E3" => (false, 2, false),
        "ER0" => (false, 0, true),
        "ER1" => (false, 1, true),
        "ER" => (false, 2, true),
        _ => return Err("unknown arm".into()),
    };
    let duration_us = read_arg("budget in microseconds", args.next())?;
    let descent_us = read_arg("descent budget in microseconds", args.next())?;
    let work = read_arg("placement budget", args.next())?;
    let seed = read_arg("seed", args.next())?;
    if args.next().is_some() || (duration_us > 0 && descent_us > duration_us) {
        return Err("invalid options".into());
    }
    let (instance, reported_cost, routes) = input()?;
    let baseline = verify(&instance, &routes)?;
    if reported_cost != baseline.cost {
        return Err("saved cost disagrees with checked raw routes".into());
    }
    let setup_us = started.elapsed().as_micros();
    let deadline = if duration_us > 0 {
        Some(
            started
                .checked_add(Duration::from_micros(duration_us))
                .ok_or("deadline overflow")?,
        )
    } else {
        None
    };
    let limits = Limits {
        deadline: deadline.map(|end| end - Duration::from_micros(descent_us)),
        work,
        beam: 8,
        max_depth,
        random,
        seed,
        #[cfg(test)]
        interrupt_at: None,
    };
    let search = (!control)
        .then(|| eliminate(&instance, &baseline, limits))
        .transpose()?;
    let elimination_us = started.elapsed().as_micros() - setup_us;
    let raw = search.as_ref().map_or(&baseline, |outcome| &outcome.best);
    let polish_started = Instant::now();
    let polish_deadline =
        deadline.map(|end| end.min(polish_started + Duration::from_micros(descent_us)));
    let mut trace = IlsTrace::default();
    let polished = vrpddp::polish(&instance, raw, seed, polish_deadline, &mut trace)?;
    let polish_us = polish_started.elapsed().as_micros();
    let final_solution = match polished.as_ref() {
        Some(polished) if polished.cost < raw.cost && polished.routes.len() <= raw.routes.len() => {
            polished
        }
        _ => raw,
    };
    let checked = verify(&instance, &final_solution.routes)?;
    if checked.cost != final_solution.cost {
        return Err("final solution cost disagrees with native and independent checks".into());
    }
    let rust_within_budget = deadline.is_none_or(|end| Instant::now() < end);
    let (peak_kib, threads) = worker_status();
    let mut output = format!(
        concat!(
            "{{\"arm\":\"{}\",\"worker_threads\":{},\"worker_peak_kib\":{},",
            "\"setup_us\":{},\"elimination_us\":{},\"polish_us\":{},",
            "\"rust_within_budget\":{},\"native_checks\":true,",
            "\"elapsed_us\":{},\"baseline_cost\":{},\"raw_cost\":{},",
            "\"polish_complete\":{},\"polish_candidate_cost\":{},",
            "\"descent_moves\":{:?},\"descent_candidates\":{},",
            "\"descent_full_scans\":{},\"descent_restricted_scans\":{},",
            "\"solution\":{},\"search\":"
        ),
        arm,
        option(threads),
        option(peak_kib),
        setup_us,
        elimination_us,
        polish_us,
        rust_within_budget,
        started.elapsed().as_micros(),
        baseline.cost,
        raw.cost,
        polished.is_some(),
        option(polished.as_ref().map(|solution| solution.cost)),
        trace.attempted_moves,
        trace.candidate_positions,
        trace.full_scans,
        trace.restricted_scans,
        as_json(&checked)
    );
    if let Some(result) = search {
        let counts = result.counts;
        write!(
            output,
            concat!(
                "{{\"eligibility\":\"{}\",\"lower_bound\":{},\"truncated\":\"{}\",",
                "\"placements\":{},\"capacity_rejects\":{},\"prefix_rejects\":{},",
                "\"arc_rejects\":{},\"cycle_rejects\":{},\"overflow_rejects\":{},",
                "\"beam_pruned\":{},\"displacement_candidates\":{},",
                "\"best_donor\":{},\"best_depth\":{},\"best_closure\":{},\"events\":["
            ),
            counts.eligibility,
            counts.lower_bound,
            counts.truncated,
            counts.placements,
            counts.capacity,
            counts.prefix,
            counts.arcs,
            counts.cycles,
            counts.overflow,
            counts.beam_pruned,
            counts.displacements,
            option(result.best_donor),
            result.best_depth,
            option(result.best_closure.as_ref().map(as_json)),
        )
        .unwrap();
        for (i, (work, donor, depth, cost)) in result.events.into_iter().enumerate() {
            if i > 0 {
                output.push(',');
            }
            write!(output, "[{work},{donor},{depth},{cost}]").unwrap();
        }
        output.push_str("],\"donors\":[");
        for (i, donor) in counts.donors.into_iter().enumerate() {
            if i > 0 {
                output.push(',');
            }
            write!(
                output,
                concat!(
                    "{{\"index\":{},\"size\":{},\"removable_cost\":{},",
                    "\"placements\":{},\"expanded\":{},\"complete\":{},\"profitable\":{},",
                    "\"best_cost\":{},\"best_depth\":{}}}"
                ),
                donor.index,
                donor.size,
                donor.removable_cost,
                donor.placements,
                donor.expanded,
                donor.complete,
                donor.profitable,
                option(donor.best_cost),
                donor.best_depth,
            )
            .unwrap();
        }
        output.push_str("]}");
    } else {
        output.push_str("null");
    }
    output.push('}');
    Ok(output)
}

fn main() {
    match run() {
        Ok(output) => println!("{output}"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
