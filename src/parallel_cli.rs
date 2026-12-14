use super::{millis, ms, new_output, report_packing, write_projection, write_routes, Options};
use ails_rust::{
    checker::Fleet,
    dispatch::{DispatchConfig, DispatchStatus, WarmStartStatus},
    engine::{Budget, EngineConfig},
    instance::Instance,
    parallel::{
        solve_dispatch_parallel_experimental, ParallelError, ParallelIncumbent, ParallelOptions,
        ParallelResult, ParallelStrategy, ParallelTermination, ParallelTimings, StartKind,
        WorkerSummary, SEED_SCHEDULE_VERSION,
    },
    selectors::{candidate, Selector},
};
use std::{
    fmt::{Display, Write as FmtWrite},
    fs::File,
    io::{self, BufWriter, Write},
    time::{Duration, Instant},
};

pub(super) fn run(
    instance: &Instance,
    opt: &Options,
    parallel: &ParallelOptions,
    previous: Option<&[Vec<i64>]>,
    stream: &mut Option<BufWriter<File>>,
    clock: Instant,
    _model: &str,
) -> Result<i32, String> {
    let mut parallel = *parallel;
    parallel.started_at = Some(clock);
    let config = DispatchConfig {
        engine: EngineConfig {
            seed: opt.seed,
            budget: opt.budget,
            selector: opt.selector,
            selector_parameters: opt.selector_parameters,
            ..Default::default()
        },
        fleet: opt.fleet.expect("parallel fleet is validated"),
        max_restarts: opt.restarts,
    };
    let mut diagnostics = opt
        .parallel_stats
        .as_deref()
        .map(|path| new_output(path).map(BufWriter::new))
        .transpose()?;
    #[cfg(feature = "repair-profile")]
    let mut repair_output = opt
        .repair_output
        .as_ref()
        .map(|r| r.open(_model))
        .transpose()?;
    let context = DiagnosticContext {
        options: opt,
        config: &config,
        parallel: &parallel,
        clock,
    };
    let mut write_diagnostics = |result: Option<&ParallelResult>, status, error: Option<&str>| {
        if let Some(w) = &mut diagnostics {
            write_stats(w, &context, result, status, error)
                .map_err(|error| format!("parallel diagnostics: {error}"))?;
        }
        Ok::<_, String>(())
    };
    let (outcome, packing) = match solve_dispatch_parallel_experimental(
        instance,
        &config,
        previous,
        &parallel,
        opt.experiments,
        |event| {
            if let Some(w) = stream {
                let inc = &event.incumbent;
                let stamp = event.dispatched_at.unwrap_or_else(|| clock.elapsed());
                writeln!(
                    w,
                    "incumbent iteration={} elapsed_ms={:.3} worker_id={} emission_index={} checked_ms={:.3}",
                    inc.iteration,
                    ms(stamp),
                    event.worker_id,
                    event.emission_index,
                    ms(event.checked_at),
                )?;
                write_routes(w, instance, &inc.solution.routes, inc.cost)?;
            }
            Ok(())
        },
    ) {
        Ok(result) => result,
        Err(error) => {
            let message = error.to_string();
            if let ParallelError::Selector { worker_id, source } = error {
                write_diagnostics(None, "selector_failed", Some(&message))?;
                eprintln!(
                    "status=selector_failed worker_id={worker_id} selector_failures=1 selector_failure={}",
                    source.name()
                );
                return Ok(5);
            }
            write_diagnostics(None, "error", Some(&message))?;
            return Err(message);
        }
    };
    if opt.experiments.packing_fallback {
        for (worker, stats) in packing.into_iter().enumerate() {
            report_packing(worker, stats);
        }
    }

    #[cfg(feature = "repair-profile")]
    if let Some(output) = &mut repair_output {
        if let Err(error) = output.write(&outcome, opt.rounded) {
            write_diagnostics(None, "error", Some(&error))?;
            return Err(error);
        }
    }
    if let (Some(path), Some(projection)) = (&opt.projection, &outcome.projected_start) {
        if let Err(error) = write_projection(path, projection) {
            write_diagnostics(None, "error", Some(&error))?;
            return Err(error);
        }
    }
    if let Some(best) = &outcome.best {
        let mut stdout = BufWriter::new(io::stdout().lock());
        let inc = &best.incumbent;
        if let Err(error) = write_routes(&mut stdout, instance, &inc.solution.routes, inc.cost) {
            let message = error.to_string();
            write_diagnostics(None, "error", Some(&message))?;
            return Err(message);
        }
    }
    let (status, code) = match &outcome.status {
        DispatchStatus::Feasible => ("feasible", 0),
        DispatchStatus::NoFeasibleFound => ("no_feasible_found", 3),
        DispatchStatus::ProvenInfeasible(reason) => {
            eprintln!("proof={reason:?}");
            ("proven_infeasible", 4)
        }
    };
    write_diagnostics(Some(&outcome), status, None)?;
    let winner = outcome.best.as_ref();
    eprintln!(
        "status={status} strategy={} threads={} termination={} warm_start={} iterations={} winner={} best_iteration={} winning_start={} setup_ms={:.3} first_feasible_ms={} search_ms={:.3} shutdown_overrun_ms={:.3} end_to_end_ms={:.3}",
        strategy_name(parallel.strategy),
        outcome.workers.len(),
        termination_name(outcome.termination),
        warm_name(outcome.warm_start),
        outcome.total_iterations(),
        winner.map_or_else(|| "NA".into(), |best| best.worker_id.to_string()),
        winner.map_or_else(|| "NA".into(), |best| best.incumbent.iteration.to_string()),
        winner.map_or("none", |best| start_name(best.start)),
        ms(outcome.timings.setup),
        millis(outcome.timings.first_checked_feasible),
        ms(outcome.timings.search),
        ms(outcome.timings.shutdown_overrun),
        ms(clock.elapsed()),
    );
    Ok(code)
}

fn strategy_name(strategy: ParallelStrategy) -> &'static str {
    match strategy {
        ParallelStrategy::Independent => "independent",
        ParallelStrategy::Diverse => "diverse",
        ParallelStrategy::Portfolio => "portfolio",
        ParallelStrategy::PortfolioAlternate => "portfolio-alternate",
        ParallelStrategy::Cooperative => "cooperative",
    }
}

fn termination_name(termination: ParallelTermination) -> &'static str {
    match termination {
        ParallelTermination::Completed => "completed",
        ParallelTermination::Deadline => "deadline",
        ParallelTermination::ProvenInfeasible => "proven_infeasible",
    }
}

fn warm_name(warm: WarmStartStatus) -> &'static str {
    match warm {
        WarmStartStatus::NotProvided => "none",
        WarmStartStatus::Accepted => "accepted",
        WarmStartStatus::Repaired => "repaired",
        WarmStartStatus::Rejected => "rejected",
    }
}

fn start_name(start: StartKind) -> &'static str {
    match start {
        StartKind::Cold => "cold",
        StartKind::Warm => "warm",
        StartKind::PerturbedWarm => "perturbed_warm",
    }
}

fn selector_name(selector: Option<Selector>) -> &'static str {
    selector.map_or("baseline", Selector::name)
}

struct DiagnosticContext<'a> {
    options: &'a Options,
    config: &'a DispatchConfig,
    parallel: &'a ParallelOptions,
    clock: Instant,
}

fn write_stats(
    w: &mut impl Write,
    context: &DiagnosticContext<'_>,
    result: Option<&ParallelResult>,
    status: &str,
    error: Option<&str>,
) -> io::Result<()> {
    let mut report = Object::begin(w)?;
    report.value("schema", 1)?;
    report.text("status", Some(status))?;
    report.text("error", error)?;
    report.object("configuration", |json| write_configuration(json, context))?;
    report.time("cli_end_to_end_ms", Some(context.clock.elapsed()))?;
    if let Some(result) = result {
        report.text("termination", Some(termination_name(result.termination)))?;
        report.text("warm_start", Some(warm_name(result.warm_start)))?;
        report.value("iterations", result.total_iterations())?;
        let proof = match &result.status {
            DispatchStatus::ProvenInfeasible(reason) => Some(format!("{reason:?}")),
            _ => None,
        };
        report.text("proof", proof.as_deref())?;
        if let Some(best) = &result.best {
            report.object("winner", |json| write_winner(json, best))?;
        } else {
            report.value("winner", "null")?;
        }
        report.object("timings", |json| write_timings(json, &result.timings))?;
    }
    report.key("workers")?;
    write!(report.writer, "[")?;
    if let Some(result) = result {
        for (index, worker) in result.workers.iter().enumerate() {
            if index != 0 {
                write!(report.writer, ",")?;
            }
            let mut json = Object::begin(&mut *report.writer)?;
            write_worker(&mut json, worker)?;
            json.finish()?;
        }
    }
    write!(report.writer, "]")?;
    report.finish()?;
    writeln!(w)?;
    w.flush()
}

fn write_configuration(
    json: &mut Object<'_, impl Write>,
    context: &DiagnosticContext<'_>,
) -> io::Result<()> {
    let opt = context.options;
    let config = context.config;
    let parallel = context.parallel;
    let engine = &config.engine;
    let (mode, routes) = match config.fleet {
        Fleet::AtMost(k) => ("at_most", k),
        Fleet::Exactly(k) => ("exact", k),
    };
    let base = (parallel.strategy == ParallelStrategy::Cooperative)
        .then_some(strategy_name(parallel.cooperation_base));
    let strategy = if base.is_some() {
        parallel.cooperation_base
    } else {
        parallel.strategy
    };
    let selector = (!matches!(
        strategy,
        ParallelStrategy::Portfolio | ParallelStrategy::PortfolioAlternate
    ))
    .then_some(selector_name(engine.selector));
    json.text("strategy", Some(strategy_name(parallel.strategy)))?;
    json.text("cooperation_base", base)?;
    json.value("portfolio_rotation", parallel.portfolio_rotation)?;
    json.value("threads", 8)?;
    json.value("master_seed", engine.seed)?;
    json.value("seed_schedule_version", SEED_SCHEDULE_VERSION)?;
    json.value("rounded", opt.rounded)?;
    json.text("fleet", Some(mode))?;
    json.value("routes", routes)?;
    json.value("previous_provided", opt.previous.is_some())?;
    json.value("max_restarts_per_worker", config.max_restarts)?;
    json.value("profile", parallel.profile)?;
    json.text("selector", selector)?;
    json.text(
        "selector_parameter_overrides",
        opt.selector_parameter_overrides.as_deref(),
    )?;
    json.value("gamma", engine.gamma)?;
    json.value("varphi", engine.varphi)?;
    json.value("d_min", engine.d_min)?;
    json.value("d_max", engine.d_max)?;
    json.value("eta_min", engine.eta_min)?;
    json.value("eta_max", engine.eta_max)?;
    json.value("epsilon", engine.epsilon)?;
    json.optional("target", engine.target)?;
    json.object("budget", |budget| match engine.budget {
        Budget::Iterations(limit) => budget.value("iterations_per_worker", limit),
        Budget::Time(limit) => budget.value("time_ms", limit.as_millis()),
    })
}

fn write_winner(json: &mut Object<'_, impl Write>, best: &ParallelIncumbent) -> io::Result<()> {
    json.value("worker_id", best.worker_id)?;
    json.value("cost", best.incumbent.cost)?;
    json.value("iteration", best.incumbent.iteration)?;
    json.value("emission_index", best.emission_index)?;
    json.text("start", Some(start_name(best.start)))?;
    json.time("checked_ms", Some(best.checked_at))?;
    json.time("dispatched_ms", best.dispatched_at)
}

fn write_timings(json: &mut Object<'_, impl Write>, t: &ParallelTimings) -> io::Result<()> {
    json.time("setup_ms", Some(t.setup))?;
    json.time("search_ms", Some(t.search))?;
    json.time("end_to_end_ms", Some(t.end_to_end))?;
    json.time("shutdown_overrun_ms", Some(t.shutdown_overrun))?;
    json.time("publication_ms", Some(t.publication))?;
    json.time("waiting_ms", Some(t.waiting))?;
    json.time("first_checked_feasible_ms", t.first_checked_feasible)?;
    json.time("first_dispatched_ms", t.first_dispatched)?;
    json.time("last_dispatched_ms", t.last_dispatched)?;
    json.time("max_notification_delay_ms", Some(t.max_notification_delay))
}

fn write_worker(json: &mut Object<'_, impl Write>, worker: &WorkerSummary) -> io::Result<()> {
    let stats = &worker.stats;
    let profile = &worker.profile;
    json.value("worker_id", worker.worker_id)?;
    json.value("seed", worker.seed)?;
    json.text("selector", Some(selector_name(worker.selector)))?;
    json.text(
        "candidate_sha256",
        worker.selector.and_then(candidate::digest),
    )?;
    json.text("warm_start", Some(warm_name(worker.warm_start)))?;
    json.value("warm_start_attempted", worker.warm_start_attempted)?;
    json.optional("best_cost", worker.best_cost)?;
    json.optional("best_iteration", worker.best_iteration)?;
    json.optional("best_emission_index", worker.best_emission_index)?;
    json.optional("best_route_hash", worker.best_route_hash)?;
    json.time("best_checked_ms", stats.best_time)?;
    json.optional("first_checked_cost", worker.first_checked_cost)?;
    json.time("first_checked_ms", worker.first_checked_at)?;
    json.optional("first_checked_edges", worker.first_checked_edges)?;
    json.optional("initial_local_cost", worker.initial_local_cost)?;
    json.optional("initial_local_edges", worker.initial_local_edges)?;
    json.text("start", worker.start.map(start_name))?;
    json.text("winning_start", worker.winning_start.map(start_name))?;
    json.value("iterations", stats.iterations)?;
    json.value("restarts", worker.restarts)?;
    json.value("construction_attempts", worker.construction_attempts)?;
    json.value("accepted_moves", stats.accepted_moves)?;
    json.value("repairs", stats.repair_calls)?;
    json.value("failed_repairs", stats.failed_repairs)?;
    json.value("selector_calls", stats.selector_calls)?;
    json.value("selector_fallbacks", stats.selector_fallbacks)?;
    json.time("selector_ms", Some(stats.selector_time))?;
    json.time("search_ms", Some(stats.search_time))?;
    json.time("construction_ms", Some(worker.construction_time))?;
    json.time("initial_repair_ms", Some(worker.repair_time))?;
    json.time("search_repair_ms", Some(profile.repair_time))?;
    json.time("repair_ms", Some(worker.repair_time + profile.repair_time))?;
    json.time("check_ms", Some(worker.check_time))?;
    json.time("initial_local_ms", Some(profile.initial_local_time))?;
    json.time("local_ms", Some(profile.local_time))?;
    json.value("completed_iterations", profile.completed_iterations)?;
    json.value("max_stagnant_iterations", profile.max_stagnant_iterations)?;
    json.value("imports", profile.imports)?;
    json.value("improving_imports", profile.improving_imports)?;
    json.time("import_ms", Some(worker.import_time))?;
    json.time("snapshot_lock_ms", Some(worker.snapshot_lock_time))?;
    json.value("coalesced", worker.coalesced)?;
    json.value("stall_eligible", worker.stall_eligible)
}

struct Object<'a, W: Write> {
    writer: &'a mut W,
    empty: bool,
}

impl<'a, W: Write> Object<'a, W> {
    fn begin(writer: &'a mut W) -> io::Result<Self> {
        write!(writer, "{{")?;
        Ok(Self {
            writer,
            empty: true,
        })
    }

    fn finish(self) -> io::Result<()> {
        write!(self.writer, "}}")
    }

    fn key(&mut self, name: &str) -> io::Result<()> {
        let comma = if self.empty { "" } else { "," };
        self.empty = false;
        write!(self.writer, "{comma}\"{name}\":")
    }

    fn value(&mut self, name: &str, value: impl Display) -> io::Result<()> {
        self.key(name)?;
        write!(self.writer, "{value}")
    }

    fn optional(&mut self, name: &str, value: Option<impl Display>) -> io::Result<()> {
        self.key(name)?;
        match value {
            Some(value) => write!(self.writer, "{value}"),
            None => write!(self.writer, "null"),
        }
    }

    fn text(&mut self, name: &str, value: Option<&str>) -> io::Result<()> {
        self.optional(name, value.map(JsonString))
    }

    fn time(&mut self, name: &str, time: Option<Duration>) -> io::Result<()> {
        self.optional(name, time.map(ms))
    }

    fn object(
        &mut self,
        name: &str,
        write: impl FnOnce(&mut Object<'_, W>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.key(name)?;
        let mut child = Object::begin(&mut *self.writer)?;
        write(&mut child)?;
        child.finish()
    }
}

struct JsonString<'a>(&'a str);

impl Display for JsonString<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_char('"')?;
        for character in self.0.chars() {
            match character {
                '"' => f.write_str("\\\"")?,
                '\\' => f.write_str("\\\\")?,
                '\u{0}'..='\u{1f}' => write!(f, "\\u{:04x}", u32::from(character))?,
                _ => f.write_char(character)?,
            }
        }
        f.write_char('"')
    }
}
