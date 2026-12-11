use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use ails_rust::engine::{solve_traced, Budget, EngineConfig, TraceEvent};
use ails_rust::instance::Instance;

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if !(3..=8).contains(&args.len()) {
        return Err(
            "usage: replay INSTANCE SEED ITERATIONS [VARPHI] [GAMMA] [KNN_LIMIT] [ROUNDED] [SELECTOR]".into(),
        );
    }
    let seed = if args[1].starts_with('-') {
        args[1].parse::<i64>()? as u64
    } else {
        args[1].parse::<u64>()?
    };
    let mut config = EngineConfig {
        seed,
        budget: Budget::Iterations(args[2].parse()?),
        ..EngineConfig::default()
    };
    if let Some(varphi) = args.get(3) {
        config.varphi = varphi.parse()?;
    }
    if let Some(gamma) = args.get(4) {
        config.gamma = gamma.parse()?;
    }
    let knn_limit = args
        .get(5)
        .map_or(Ok(100), |value| value.parse::<usize>())?;
    let rounded = args
        .get(6)
        .map_or(Ok(true), |value| value.parse::<bool>())?;
    if let Some(selector) = args.get(7) {
        config.selector = Some(selector.parse()?);
    }
    let instance = Instance::read(&args[0], rounded, knn_limit.max(config.varphi))?;
    let mut out = BufWriter::new(io::stdout().lock());
    let mut write_result = Ok(());
    let mut last_best = None;
    #[cfg(feature = "move-replay")]
    ails_rust::moves::replay::enable();
    let result = solve_traced(&instance, &config, |event| {
        if write_result.is_ok() {
            write_result = (|| {
                #[cfg(feature = "move-replay")]
                for record in ails_rust::moves::replay::take_records() {
                    writeln!(out, "{record}")?;
                }
                writeln!(out, "{event}")
            })();
        }
        if matches!(event, TraceEvent::State { phase: "best", .. }) {
            last_best = Some(event);
        }
    })?;
    write_result?;
    let state = last_best
        .expect("successful replay emits the initial best state")
        .to_string();
    let mut fields = state.split('\t');
    fields.next();
    fields.next();
    fields.next();
    let cost = fields.next().expect("state has objective");
    let routes = fields.next().expect("state has routes");
    writeln!(out, "result\t{}\t{cost}\t{routes}", result.iterations)?;
    out.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("replay: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
