//! Run all native policies at equal work on one public instance.
use ails_rust::{
    checker::{check_routes, Fleet},
    engine::paired::PairedExperiment,
    instance::Instance,
    selectors::Selector,
};
use std::io::{BufWriter, Write};
use std::time::{Duration, Instant};

fn ms(t: Duration) -> f64 {
    t.as_secs_f64() * 1000.0
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        return Err("usage: corpus_case INSTANCE SEED ITERATIONS".into());
    }
    let seed = args[1].parse::<u64>()?;
    let iterations = args[2].parse::<u64>()?;
    let clock = Instant::now();
    let i = Instance::read(&args[0], true, 100)?;
    let setup = clock.elapsed();
    let paired = PairedExperiment::new(&i, seed)?;
    let mut w = BufWriter::new(std::io::stdout().lock());
    for selector in [
        None,
        Some(Selector::Seed),
        Some(Selector::Pfd),
        Some(Selector::Ddd),
        Some(Selector::En),
    ] {
        let result = paired.run(selector, iterations);
        let checked = check_routes(&i, &result.best.routes, Fleet::AtMost(usize::MAX), None)?;
        if checked.cost.as_f64() != result.best.f {
            return Err("engine objective disagrees with checked integer total".into());
        }
        let s = &result.stats;
        let init = &paired.start.preparation;
        let label = selector.map_or("baseline", |x| x.name());
        write!(
            w,
            "{label}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t",
            checked.cost,
            checked.nonempty_routes,
            s.iterations,
            s.accepted_moves + init.accepted_moves,
            s.repair_calls + init.repair_calls,
            s.failed_repairs,
            s.selector_calls,
            s.selector_fallbacks,
            ms(setup),
            ms(setup + init.first_feasible_time.unwrap_or_default()),
            ms(paired.start.elapsed),
            ms(s.search_time),
            ms(s.selector_time)
        )?;
        for (r, route) in result.best.routes.iter().enumerate() {
            if r > 0 {
                write!(w, ";")?;
            }
            for (j, &node) in route.iter().enumerate() {
                if j > 0 {
                    write!(w, ",")?;
                }
                write!(w, "{}", i.external_id(node).ok_or("invalid customer")?)?;
            }
        }
        writeln!(w)?;
        w.flush()?;
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
