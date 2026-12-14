use ails_rust::checker::{check_routes, Cost, Fleet};
use ails_rust::dispatch::{
    solve_dispatch_experimental, DispatchConfig, DispatchExperiments, DispatchStatus, PackingStats,
    ProjectedStart, WarmStartStatus,
};
use ails_rust::engine::{solve, Budget, EngineConfig, Publication, SearchStats};
use ails_rust::instance::Instance;
use ails_rust::parallel::{ParallelOptions, ParallelStrategy};
use ails_rust::selectors::{candidate, Selector, SelectorParameters};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::{Duration, Instant};
use std::{env, fs, process};

mod parallel_cli;
#[cfg(feature = "repair-profile")]
mod repair_cli;

const SOLVE_KNN_LIMIT: usize = 100;

const HELP: &str = "\
ails-rust solve INSTANCE [--selector baseline|seed|pfd|ddd|en|designed|tuned] [--seed N]
    [--selector-params NAME=VALUE,...]
    [--iterations N | --time-ms N] [--unrounded]
    [--max-routes K | --exact-routes K] [--previous ROUTES] [--restarts N]
    [--packing-fallback] [--initial-publication off|sweep|moves|routes]
    [--incumbents FILE] [--write-projection FILE]
    [--threads 8 [--strategy independent|diverse|portfolio|portfolio-alternate|cooperative]
     [--cooperation-base STRATEGY] [--portfolio-rotation 0..6]
     [--parallel-stats FILE] [--parallel-profile]]
ails-rust check INSTANCE ROUTES [--max-routes K | --exact-routes K] [--unrounded]
ails-rust candidate-info|candidate-source|candidate-check [designed|tuned]

Route files contain the header 'AILS-ROUTES 1 external-ids', customer-only
lines 'route VEHICLE_ID CUSTOMER_IDS...' and 'cost VALUE'. The default solver
uses the flexible AILS-II fleet policy. Fixed-fleet options enable dispatch.
Parallel dispatch requires a fixed fleet. It defaults to independent EN searches.
Packing fallback and initial publication require a fixed fleet.
Packing fallback supports serial and independent parallel dispatch.
Iteration and restart limits apply per worker. The time limit is shared.
Cooperative search requires a time limit. A portfolio sets its own selectors.
Exit codes: 0 feasible, 2 invalid input/error, 3 no feasible plan found,
4 proven infeasible, 5 designed selector failure. Diagnostic timings are milliseconds.";

struct Options {
    seed: u64,
    budget: Budget,
    rounded: bool,
    fleet: Option<Fleet>,
    selector: Option<Selector>,
    selector_parameters: Option<SelectorParameters>,
    selector_parameter_overrides: Option<String>,
    previous: Option<String>,
    incumbents: Option<String>,
    projection: Option<String>,
    restarts: usize,
    experiments: DispatchExperiments,
    parallel: Option<ParallelOptions>,
    parallel_stats: Option<String>,
    #[cfg(feature = "repair-profile")]
    repair_output: Option<repair_cli::Request>,
}

fn parallel_strategy(name: &str) -> Result<ParallelStrategy, String> {
    match name {
        "independent" => Ok(ParallelStrategy::Independent),
        "diverse" => Ok(ParallelStrategy::Diverse),
        "portfolio" => Ok(ParallelStrategy::Portfolio),
        "portfolio-alternate" | "finalists" => Ok(ParallelStrategy::PortfolioAlternate),
        "cooperative" => Ok(ParallelStrategy::Cooperative),
        _ => Err(format!("unknown parallel strategy {name}")),
    }
}

fn options(args: &[String], checking: bool) -> Result<Options, String> {
    let mut opt = Options {
        seed: 0,
        budget: Budget::Iterations(1000),
        rounded: true,
        fleet: None,
        selector: None,
        selector_parameters: None,
        selector_parameter_overrides: None,
        previous: None,
        incumbents: None,
        projection: None,
        restarts: 8,
        experiments: DispatchExperiments::default(),
        parallel: None,
        parallel_stats: None,
        #[cfg(feature = "repair-profile")]
        repair_output: None,
    };
    let mut it = args.iter();
    let mut seen = BTreeSet::new();
    let mut parameters = None;
    let mut parallel = ParallelOptions::default();
    #[cfg(feature = "repair-profile")]
    let mut repair = repair_cli::Arguments::default();
    while let Some(flag) = it.next() {
        let group = match flag.as_str() {
            "--iterations" | "--time-ms" => "budget",
            "--max-routes" | "--exact-routes" => "fleet",
            s => s,
        };
        if !seen.insert(group) {
            return Err(format!("conflicting or repeated option {flag}"));
        }
        let mut arg = || {
            it.next()
                .ok_or_else(|| format!("missing value after {flag}"))
        };
        let invalid = |_| format!("invalid number for {flag}");
        match flag.as_str() {
            "--unrounded" => opt.rounded = false,
            "--seed" if !checking => opt.seed = arg()?.parse().map_err(invalid)?,
            "--iterations" if !checking => {
                opt.budget = Budget::Iterations(arg()?.parse().map_err(invalid)?)
            }
            "--time-ms" if !checking => {
                opt.budget = Budget::Time(Duration::from_millis(arg()?.parse().map_err(invalid)?))
            }
            "--restarts" if !checking => opt.restarts = arg()?.parse().map_err(invalid)?,
            "--packing-fallback" if !checking => opt.experiments.packing_fallback = true,
            "--initial-publication" if !checking => {
                opt.experiments.publication = match arg()?.as_str() {
                    "off" => Publication::Off,
                    "sweep" => Publication::Sweep,
                    "moves" => Publication::Moves,
                    "routes" => Publication::Routes,
                    mode => return Err(format!("unknown initial publication mode {mode}")),
                }
            }
            "--max-routes" | "--exact-routes" => {
                let k = arg()?.parse().map_err(invalid)?;
                opt.fleet = Some(if flag == "--max-routes" {
                    Fleet::AtMost(k)
                } else {
                    Fleet::Exactly(k)
                });
            }
            "--selector" if !checking => {
                opt.selector = match arg()?.as_str() {
                    "baseline" => None,
                    name => {
                        let selector = Selector::from_name(name)
                            .ok_or_else(|| format!("unknown selector {name}"))?;
                        if !selector.is_available() {
                            return Err(format!(
                                "no {selector} candidate is compiled into this binary"
                            ));
                        }
                        Some(selector)
                    }
                }
            }
            "--selector-params" if !checking => parameters = Some(arg()?),
            "--previous" if !checking => opt.previous = Some(arg()?.clone()),
            "--incumbents" if !checking => opt.incumbents = Some(arg()?.clone()),
            "--write-projection" if !checking => opt.projection = Some(arg()?.clone()),
            "--threads" if !checking => {
                if arg()? != "8" {
                    return Err("parallel dispatch requires --threads 8".into());
                }
            }
            "--strategy" if !checking => parallel.strategy = parallel_strategy(arg()?)?,
            "--cooperation-base" if !checking => {
                parallel.cooperation_base = parallel_strategy(arg()?)?;
            }
            "--portfolio-rotation" if !checking => {
                parallel.portfolio_rotation = arg()?.parse().map_err(invalid)?;
            }
            "--parallel-profile" if !checking => parallel.profile = true,
            "--parallel-stats" if !checking => opt.parallel_stats = Some(arg()?.clone()),
            #[cfg(feature = "repair-profile")]
            "--repair-stats" if !checking => repair.stats_path = Some(arg()?.clone()),
            #[cfg(feature = "repair-profile")]
            "--repair-profile" if !checking => repair.mode = Some(repair_cli::mode(arg()?)?),
            #[cfg(feature = "repair-profile")]
            "--repair-sample-every" if !checking => {
                repair.sample_every = Some(arg()?.parse().map_err(invalid)?);
            }
            #[cfg(feature = "repair-profile")]
            "--capture-repairs" if !checking => repair.capture_path = Some(arg()?.clone()),
            #[cfg(not(feature = "repair-profile"))]
            "--repair-stats"
            | "--repair-profile"
            | "--repair-sample-every"
            | "--capture-repairs"
                if !checking =>
            {
                return Err(
                    "repair diagnostics require a build with --features repair-profile".into(),
                );
            }
            _ => return Err(format!("unknown or misplaced option {flag}")),
        }
    }
    if opt.fleet.is_none()
        && (opt.experiments.packing_fallback || seen.contains("--initial-publication"))
    {
        return Err("--packing-fallback and --initial-publication require a fixed fleet".into());
    }
    if opt.fleet.is_none()
        && (opt.previous.is_some()
            || opt.incumbents.is_some()
            || opt.projection.is_some()
            || seen.contains("--restarts"))
    {
        return Err(
            "previous routes, restarts and incumbent/projection files require a fixed fleet".into(),
        );
    }
    if opt.projection.is_some() && opt.previous.is_none() {
        return Err("writing a projection requires --previous".into());
    }
    if seen.contains("--threads") {
        if opt.fleet.is_none() {
            return Err("parallel dispatch requires --max-routes or --exact-routes".into());
        }
        if opt.experiments.packing_fallback && parallel.strategy != ParallelStrategy::Independent {
            return Err(
                "--packing-fallback requires --strategy independent with --threads 8".into(),
            );
        }
        let cooperative = parallel.strategy == ParallelStrategy::Cooperative;
        if cooperative {
            if !matches!(opt.budget, Budget::Time(_)) {
                return Err("the cooperative strategy requires --time-ms".into());
            }
            if parallel.cooperation_base == ParallelStrategy::Cooperative {
                return Err("--cooperation-base requires independent, diverse, portfolio or portfolio-alternate".into());
            }
        } else if seen.contains("--cooperation-base") {
            return Err("--cooperation-base requires --strategy cooperative".into());
        }
        let base = if cooperative {
            parallel.cooperation_base
        } else {
            parallel.strategy
        };
        let portfolio = matches!(
            base,
            ParallelStrategy::Portfolio | ParallelStrategy::PortfolioAlternate
        );
        if seen.contains("--portfolio-rotation") && (!portfolio || parallel.portfolio_rotation > 6)
        {
            return Err(
                "--portfolio-rotation requires a portfolio and a value from 0 through 6".into(),
            );
        }
        if portfolio && (seen.contains("--selector") || parameters.is_some()) {
            return Err("the portfolio sets its own selectors and parameters".into());
        }
        if !portfolio && !seen.contains("--selector") {
            opt.selector = Some(Selector::En);
        }
        opt.parallel = Some(parallel);
    } else if [
        "--strategy",
        "--cooperation-base",
        "--portfolio-rotation",
        "--parallel-profile",
        "--parallel-stats",
    ]
    .iter()
    .any(|flag| seen.contains(flag))
    {
        return Err("parallel options require --threads 8".into());
    }
    if let Some(parameters) = parameters {
        let base = opt
            .selector
            .ok_or("--selector-params requires a published selector")?;
        let assignments = parameters
            .split(',')
            .map(|pair| {
                pair.split_once('=')
                    .ok_or("expected NAME=VALUE selector parameter")
            })
            .collect::<Result<Vec<_>, _>>()?;
        opt.selector_parameters = Some(SelectorParameters::parse(base.name(), assignments)?);
        opt.selector_parameter_overrides = Some(parameters.clone());
    }
    #[cfg(feature = "repair-profile")]
    {
        opt.repair_output = repair.validate(opt.parallel.is_some(), opt.budget)?;
    }
    Ok(opt)
}

fn read_external_routes(path: &str) -> Result<(Vec<Vec<i64>>, String), String> {
    let input = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut lines = input.lines().map(str::trim).filter(|line| !line.is_empty());
    if lines.next() != Some("AILS-ROUTES 1 external-ids") {
        return Err("expected version 1 external-ID route header".into());
    }
    let mut routes = Vec::new();
    let mut vehicles = BTreeSet::new();
    let mut cost = None;
    for line in lines {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("route") => {
                let label: usize = words
                    .next()
                    .ok_or("missing vehicle ID")?
                    .parse()
                    .map_err(|_| "invalid vehicle ID")?;
                if !vehicles.insert(label) {
                    return Err(format!("multiple trips for vehicle {label}"));
                }
                routes.push(
                    words
                        .map(|word| {
                            word.parse()
                                .map_err(|_| format!("invalid customer ID {word}"))
                        })
                        .collect::<Result<_, _>>()?,
                );
            }
            Some("cost") if cost.is_none() => {
                cost = Some(words.next().ok_or("missing cost value")?.to_owned());
                if words.next().is_some() {
                    return Err("extra tokens after cost".into());
                }
            }
            _ => return Err(format!("unexpected solution line {line}")),
        }
    }
    Ok((routes, cost.ok_or("missing claimed cost")?))
}

fn write_routes(
    w: &mut impl Write,
    i: &Instance,
    routes: &[Vec<usize>],
    objective: Cost,
) -> Result<(), std::io::Error> {
    writeln!(w, "AILS-ROUTES 1 external-ids")?;
    for (r, nodes) in routes.iter().enumerate() {
        write!(w, "route {}", r + 1)?;
        for &node in nodes {
            let id = i
                .external_id(node)
                .ok_or_else(|| std::io::Error::other("invalid internal customer ID"))?;
            write!(w, " {id}")?;
        }
        writeln!(w)?;
    }
    writeln!(w, "cost {objective}")?;
    w.flush()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
fn millis(d: Option<Duration>) -> String {
    d.map_or_else(|| "NA".into(), |v| format!("{:.3}", ms(v)))
}

fn report_packing(worker: usize, packing: PackingStats) {
    let detail = if packing.outcome == "not_attempted" {
        String::new()
    } else {
        format!(
            " remaining_ms={} packing_ms={:.3} retry_seed={} candidate_cost={}",
            millis(packing.remaining),
            ms(packing.elapsed),
            packing
                .retry_seed
                .map_or_else(|| "NA".into(), |v| v.to_string()),
            packing
                .candidate_cost
                .map_or_else(|| "NA".into(), |v| v.to_string())
        )
    };
    eprintln!(
        "packing worker={worker} passes={} transitions={} other_work={} peak_bytes={}{detail} outcome={}",
        packing.passes,
        packing.transitions,
        packing.other_work,
        packing.peak_bytes,
        packing.outcome,
    );
}

fn solver_stats(s: &SearchStats, selector: Option<Selector>) -> String {
    let failure = s
        .selector_failure
        .as_ref()
        .map_or("none", |error| error.name());
    let mut stats = format!("accepted_moves={} repairs={} failed_repairs={} selector_calls={} selector_fallbacks={} selector_ms={:.3} selector_failures={} selector_failure={failure}",
        s.accepted_moves,s.repair_calls,s.failed_repairs,s.selector_calls,s.selector_fallbacks,ms(s.selector_time), u8::from(s.selector_failure.is_some()));
    if let Some(hash) = selector.and_then(candidate::digest) {
        stats.push_str(&format!(" candidate_sha256={hash}"));
    }
    stats
}

fn new_output(path: &str) -> Result<File, String> {
    // Refuse to truncate inputs or an earlier run's evidence.
    File::create_new(path).map_err(|e| format!("{path}: {e}"))
}

fn write_projection(path: &str, p: &ProjectedStart) -> Result<(), String> {
    fn write(w: &mut impl Write, p: &ProjectedStart) -> std::io::Result<()> {
        writeln!(w, "AILS-PROJECTION 1 external-ids")?;
        for (idx, route) in p.routes.iter().enumerate() {
            write!(w, "route {}", idx + 1)?;
            for node in route {
                write!(w, " {node}")?;
            }
            writeln!(w)?;
        }
        write!(w, "unassigned")?;
        for node in &p.unassigned {
            write!(w, " {node}")?;
        }
        writeln!(w)?;
        w.flush()
    }

    let mut writer = BufWriter::new(new_output(path)?);
    write(&mut writer, p).map_err(|error| format!("{path}: {error}"))
}

fn run(args: &[String]) -> Result<i32, String> {
    if matches!(
        args.first().map(String::as_str),
        Some("--help" | "-h" | "help")
    ) {
        println!("{HELP}");
        #[cfg(feature = "repair-profile")]
        println!("{}", repair_cli::HELP);
        return Ok(0);
    }
    if let Some(command @ ("candidate-info" | "candidate-source" | "candidate-check")) =
        args.first().map(String::as_str)
    {
        let selector = match args.get(1).map(String::as_str) {
            None => candidate::default_selector(),
            Some("designed") => Selector::Designed,
            Some("tuned") => Selector::Tuned,
            _ => return Err("expected designed or tuned candidate".into()),
        };
        if args.len() > 2 {
            return Err("expected one candidate argument".into());
        }
        let hash = candidate::digest(selector)
            .ok_or_else(|| format!("no {selector} candidate is compiled into this binary"))?;
        match command {
            "candidate-info" => {
                print!("candidate_kind={selector} candidate_sha256={hash}");
                if selector == Selector::Tuned {
                    print!(" candidate_base={}", candidate::tuned_base().unwrap());
                }
                println!();
            }
            "candidate-source" => print!("{}", candidate::rust_source(selector).unwrap()),
            "candidate-check" => match candidate::qualify(selector) {
                Ok(cases) => println!(
                    "status=verified cases={cases} candidate_kind={selector} candidate_sha256={hash}"
                ),
                Err(failure) => {
                    eprintln!(
                        "status=selector_failed selector_failures=1 selector_failure={} candidate_sha256={hash}",
                        failure.name()
                    );
                    return Ok(5);
                }
            },
            _ => unreachable!(),
        }
        return Ok(0);
    }
    let checking = match args.first().map(String::as_str) {
        Some("solve") => false,
        Some("check") => true,
        _ => return Err(HELP.into()),
    };
    let path = args.get(1).ok_or(HELP)?;
    let start_arg = if checking { 3 } else { 2 };
    let opt = options(args.get(start_arg..).ok_or(HELP)?, checking)?;
    let clock = Instant::now();
    let i = Instance::read(
        path,
        opt.rounded,
        if checking { 0 } else { SOLVE_KNN_LIMIT },
    )
    .map_err(|e| e.to_string())?;
    if checking {
        let (routes, claim) = read_external_routes(&args[2])?;
        let claimed = if i.has_integer_costs() {
            Cost::Integer(claim.parse().map_err(|_| "invalid integer objective")?)
        } else {
            Cost::Floating(claim.parse().map_err(|_| "invalid floating objective")?)
        };
        let report = ails_rust::checker::check_external_routes(
            &i,
            &routes,
            opt.fleet.unwrap_or(Fleet::AtMost(usize::MAX)),
            Some(claimed),
        )
        .map_err(|e| e.to_string())?;
        println!(
            "verified cost={} vehicles={}",
            report.cost, report.nonempty_routes
        );
        return Ok(0);
    }
    let previous = opt
        .previous
        .as_ref()
        .map(|p| read_external_routes(p).map(|p| p.0))
        .transpose()?;
    let mut stream = opt
        .incumbents
        .as_ref()
        .map(|p| new_output(p).map(BufWriter::new))
        .transpose()?;
    if let Some(parallel) = &opt.parallel {
        return parallel_cli::run(
            &i,
            &opt,
            parallel,
            previous.as_deref(),
            &mut stream,
            clock,
            path,
        );
    }
    let setup = clock.elapsed();
    let budget = if let Budget::Time(total) = opt.budget {
        if total <= setup {
            if opt.experiments.packing_fallback {
                report_packing(0, PackingStats::default());
            }
            eprintln!(
                "status=no_feasible_found reason=setup_deadline setup_ms={:.3} end_to_end_ms={:.3}",
                ms(setup),
                ms(clock.elapsed())
            );
            return Ok(3);
        }
        Budget::Time(total - setup)
    } else {
        opt.budget
    };
    let settings = EngineConfig {
        seed: opt.seed,
        budget,
        selector: opt.selector,
        selector_parameters: opt.selector_parameters,
        ..Default::default()
    };
    let mut stdout = BufWriter::new(std::io::stdout().lock());
    if let Some(fleet) = opt.fleet {
        let mut stream_err = None;
        let config = DispatchConfig {
            engine: settings,
            fleet,
            max_restarts: opt.restarts,
        };
        let (outcome, packing) =
            solve_dispatch_experimental(&i, &config, previous.as_deref(), opt.experiments, |inc| {
                if let Some(ref mut w) = stream {
                    let stamp = clock.elapsed();
                    let res = writeln!(
                        w,
                        "incumbent iteration={} elapsed_ms={:.3}",
                        inc.iteration,
                        ms(stamp)
                    )
                    .and_then(|_| write_routes(w, &i, &inc.solution.routes, inc.cost));
                    if let Err(e) = res {
                        stream_err = Some(e);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        if opt.experiments.packing_fallback {
            report_packing(0, packing);
        }
        if let Some(e) = stream_err {
            return Err(e.to_string());
        }
        if outcome.stats.selector_failure.is_some() {
            eprintln!(
                "status=selector_failed {}",
                solver_stats(&outcome.stats, opt.selector)
            );
            return Ok(5);
        }
        if let (Some(path), Some(projection)) = (&opt.projection, &outcome.projected_start) {
            write_projection(path, projection)?;
        }
        let (status, code) = match outcome.status {
            DispatchStatus::Feasible => ("feasible", 0),
            DispatchStatus::NoFeasibleFound => ("no_feasible_found", 3),
            DispatchStatus::ProvenInfeasible(ref reason) => {
                eprintln!("proof={reason:?}");
                ("proven_infeasible", 4)
            }
        };
        let warm = match outcome.warm_start {
            WarmStartStatus::NotProvided => "none",
            WarmStartStatus::Accepted => "accepted",
            WarmStartStatus::Repaired => "repaired",
            WarmStartStatus::Rejected => "rejected",
        };
        if let Some(inc) = &outcome.best {
            write_routes(&mut stdout, &i, &inc.solution.routes, inc.cost)
                .map_err(|e| e.to_string())?;
        }
        let t = &outcome.timings;
        eprintln!("status={status} warm_start={warm} iterations={} restarts={} vehicles={} {} setup_ms={:.3} first_feasible_ms={} search_ms={:.3} end_to_end_ms={:.3}",
            outcome.stats.iterations,outcome.restarts,outcome.best.as_ref().map_or(0, |v| v.solution.routes.iter().filter(|r|!r.is_empty()).count()),solver_stats(&outcome.stats, opt.selector),
            ms(setup+t.setup),millis(t.first_checked_feasible.map(|d| d+setup)),ms(t.search),ms(clock.elapsed()));
        return Ok(code);
    }
    let result = match solve(&i, &settings) {
        Ok(result) => result,
        Err(e) => {
            if matches!(e, ails_rust::engine::SolveError::DeadlineBeforeFeasible) {
                eprintln!(
                    "status=no_feasible_found reason=expired setup_ms={:.3} end_to_end_ms={:.3}",
                    ms(setup),
                    ms(clock.elapsed())
                );
                return Ok(3);
            }
            return Err(e.to_string());
        }
    };
    if result.stats.selector_failure.is_some() {
        eprintln!(
            "status=selector_failed {}",
            solver_stats(&result.stats, opt.selector)
        );
        return Ok(5);
    }
    let objective = result.best.f;
    let claimed = if i.has_integer_costs() {
        if !objective.is_finite() || objective < 0.0 || objective.fract() != 0.0 {
            return Err("invalid integer objective".into());
        };
        Cost::Integer(objective as u128)
    } else {
        Cost::Floating(objective)
    };
    let report = check_routes(
        &i,
        &result.best.routes,
        Fleet::AtMost(usize::MAX),
        Some(claimed),
    )
    .map_err(|e| e.to_string())?;
    write_routes(&mut stdout, &i, &result.best.routes, report.cost).map_err(|e| e.to_string())?;
    eprintln!("status=feasible iterations={} best_iteration={} vehicles={} {} setup_ms={:.3} first_feasible_ms={} search_ms={:.3} end_to_end_ms={:.3}",result.iterations,result.best_iteration,report.nonempty_routes,solver_stats(&result.stats, opt.selector),ms(setup),millis(result.stats.first_feasible_time.map(|t|t+setup)),ms(result.stats.search_time),ms(clock.elapsed()));
    Ok(0)
}

fn main() {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(code) => process::exit(code),
        Err(e) => {
            eprintln!("{e}");
            process::exit(2)
        }
    }
}
