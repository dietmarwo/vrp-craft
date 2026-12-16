//! Explicit strategies keep the existing solver and its configuration stable.
use super::ils::{run, run_elite, Exchange, IlsMode};
use super::{solve, Instance, Options, Outcome, Solution};
use std::collections::HashSet;
use std::time::Instant;

/// Optional local-search strategies. Paired variants require two workers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Strategy {
    Classic,
    Joint,
    Separate,
    Dual,
    /// Exchange checked feasible covers between joint and separate ILS.
    DualElite,
    WarmNn,
    WarmTour,
    WarmDiverse,
    WarmSplit,
    WarmRegret,
    WarmRestart,
    WarmTrim,
    WarmFast,

    /// Route inheritance, split decoding, path relinking and local exact repair.
    Population,
    /// Full population paired with an uninterrupted joint-service trajectory.
    PopulationJoint,
    /// Diagnostic variant without path relinking and exact repair.
    PopulationInherit,
    /// Diagnostic variant without exact repair.
    PopulationRelink,
    /// Use an earlier capacity penalty update and narrower neighborhoods.
    Adaptive,
    JointClassic,
    SeparateClassic,
}

impl std::str::FromStr for Strategy {
    type Err = String;
    fn from_str(name: &str) -> Result<Self, String> {
        match name {
            "classic" => Ok(Self::Classic),
            "joint" => Ok(Self::Joint),
            "separate" => Ok(Self::Separate),
            "warm_nn" => Ok(Self::WarmNn),
            "warm_tour" => Ok(Self::WarmTour),
            "warm_diverse" => Ok(Self::WarmDiverse),
            "warm_split" => Ok(Self::WarmSplit),
            "warm_regret" => Ok(Self::WarmRegret),
            "warm_restart" => Ok(Self::WarmRestart),
            "warm_trim" => Ok(Self::WarmTrim),
            "warm_fast" => Ok(Self::WarmFast),
            "dual" => Ok(Self::Dual),
            "population" => Ok(Self::Population),
            "population_joint" => Ok(Self::PopulationJoint),
            "population_inherit" => Ok(Self::PopulationInherit),
            "population_relink" => Ok(Self::PopulationRelink),
            "dual_elite" => Ok(Self::DualElite),
            "adaptive" => Ok(Self::Adaptive),
            "joint_classic" => Ok(Self::JointClassic),
            "separate_classic" => Ok(Self::SeparateClassic),
            _ => Err(format!("unknown VRPDDP strategy {name:?}")),
        }
    }
}

/// Run one or two searches on a shared deadline. No external solver
/// is invoked. Only checked routes are released to the optional route master.
pub fn solve_with_strategy(
    inst: &Instance,
    options: &Options,
    warm: Option<&Solution>,
    strategy: Strategy,
) -> Result<Outcome, String> {
    solve_traced(inst, options, warm, strategy).map(|(outcome, _)| outcome)
}

/// One portfolio worker before choosing the incumbent. For population workers
/// `mode` is the initial encoding and `trace.population` carries the diagnostics.
#[derive(Debug)]
pub struct WorkerTrace {
    pub mode: IlsMode,
    pub second: bool,
    pub cost: i64,
    pub iterations: u64,
    pub trace: super::ils::IlsTrace,
}

/// As solve_with_strategy, with individual ILS measurements in joint-first order.
pub fn solve_traced(
    inst: &Instance,
    options: &Options,
    warm: Option<&Solution>,
    strategy: Strategy,
) -> Result<(Outcome, Vec<WorkerTrace>), String> {
    use Strategy::*;
    if strategy == Classic {
        return solve(inst, options, warm).map(|r| (r, vec![]));
    }
    let evolving = matches!(
        strategy,
        Population | PopulationJoint | PopulationInherit | PopulationRelink
    );
    let profile = super::warm::Profile::for_strategy(strategy);
    let paired = profile.is_some()
        || evolving
        || matches!(
            strategy,
            Dual | DualElite | Adaptive | JointClassic | SeparateClassic
        );
    if options.workers != if paired { 2 } else { 1 } {
        return Err(
            "dual, dual_elite, warm, population and hybrid strategies require two workers, joint and separate require one"
                .into(),
        );
    }
    if options.time_limit.is_none() && options.iterations == u64::MAX {
        return Err("an iteration limit or a time limit is required".into());
    }
    let now = Instant::now();
    let end = options
        .time_limit
        .map(|t| now.checked_add(t).ok_or("time limit is out of range"))
        .transpose()?;
    let mut safety = inst.fallback();
    if let Some(w) = warm {
        if inst.evaluate(&w.routes)?.cost != w.cost {
            return Err("warm start objective mismatch".into());
        }
        if w.cost < safety.cost {
            safety = w.clone();
        }
    }
    let idle = || Outcome {
        best: safety.clone(),
        pool: safety.routes.clone(),
        iterations: 0,
        accepted: 0,
        improvements: 0,
    };
    if safety.cost == 0 || options.iterations == 0 || end.is_some_and(|t| Instant::now() >= t) {
        return Ok((idle(), vec![]));
    }
    let traces = std::sync::Mutex::new(Vec::new());
    let ils = |mode, second: bool, exchange: Option<Exchange>| -> Result<Outcome, String> {
        let r = if evolving && !second {
            super::population::run(
                inst,
                options,
                strategy,
                end,
                &safety,
                warm,
                exchange.expect("paired worker"),
            )?
        } else if let Some(profile) = profile {
            super::ils::run_warm(
                inst,
                mode,
                options.seed.wrapping_add(u64::from(second)),
                options.iterations,
                end,
                &safety,
                options.pool_limit,
                warm,
                exchange.expect("warm pairing"),
                profile,
            )?
        } else if let Some(exchange) = exchange {
            run_elite(
                inst,
                mode,
                options.seed.wrapping_add(u64::from(second && !evolving)),
                options.iterations,
                end,
                &safety,
                options.pool_limit,
                warm,
                exchange,
            )?
        } else if strategy == Adaptive {
            let limit = if second { 24 } else { 16 };
            let seed = if second || mode == IlsMode::Joint {
                options.seed
            } else {
                options.seed.wrapping_add(1)
            };
            super::ils::run_profile(
                inst,
                mode,
                seed,
                options.iterations,
                end,
                &safety,
                options.pool_limit,
                Some(limit),
            )?
        } else {
            run(
                inst,
                mode,
                options.seed,
                options.iterations,
                end,
                &safety,
                options.pool_limit,
            )?
        };
        let checked = inst.evaluate(&r.best.routes)?;
        if checked.cost != r.best.cost {
            return Err("ILS objective mismatch".into());
        }
        traces
            .lock()
            .map_err(|_| "trace lock poisoned")?
            .push(WorkerTrace {
                second,
                mode,
                cost: checked.cost,
                iterations: r.iterations,
                trace: r.trace,
            });
        Ok(Outcome {
            best: checked,
            pool: r.pool,
            iterations: r.iterations,
            accepted: r.accepted,
            improvements: r.improvements,
        })
    };
    let main = |exchange| {
        // Joint stops are most useful on light loads. With larger loads use
        // independent split searches and diversify the neighborhood and seed.
        let split_both = strategy == Adaptive
            && (1..=2 * inst.n())
                .map(|i| i128::from(inst.demand(i)))
                .sum::<i128>()
                * 5
                > inst.n() as i128 * i128::from(inst.capacity());
        ils(
            if split_both || matches!(strategy, Separate | SeparateClassic) {
                IlsMode::Separate
            } else {
                IlsMode::Joint
            },
            false,
            exchange,
        )
    };
    let (mut result, second) = if paired {
        let (first_exchange, second_exchange) =
            if strategy == DualElite || evolving || profile.is_some() {
                let (first, second) = Exchange::pair(options.iterations, end.is_none());
                (Some(first), Some(second))
            } else {
                (None, None)
            };
        std::thread::scope(|scope| -> Result<_, String> {
            let safety = &safety;
            let ils = &ils;
            let other = std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    if strategy == PopulationJoint {
                        return ils(IlsMode::Joint, true, second_exchange);
                    }
                    if profile.is_some()
                        || evolving
                        || matches!(strategy, Dual | DualElite | Adaptive)
                    {
                        return ils(IlsMode::Separate, true, second_exchange);
                    }
                    let single = Options {
                        workers: 1,
                        time_limit: end.map(|t| t.saturating_duration_since(Instant::now())),
                        ..options.clone()
                    };
                    solve(inst, &single, Some(safety))
                })
                .map_err(|e| format!("cannot start second worker: {e}"))?;
            let first = main(first_exchange);
            let second = other.join().map_err(|_| "portfolio worker panicked")??;
            Ok((first?, Some(second)))
        })?
    } else {
        (main(None)?, None)
    };
    if let Some(mut other) = second {
        if other.best.cost < result.best.cost {
            std::mem::swap(&mut result, &mut other);
        }
        result.iterations = result.iterations.saturating_add(other.iterations);
        result.accepted = result.accepted.saturating_add(other.accepted);
        result.improvements = result.improvements.saturating_add(other.improvements);
        // Protect routes of the other complete cover before sampling both archives.
        let mut combined = other.best.routes;
        let mut a = result.pool.into_iter();
        let mut b = other.pool.into_iter();
        loop {
            match (a.next(), b.next()) {
                (None, None) => break,
                (left, right) => {
                    combined.extend(left);
                    combined.extend(right);
                }
            }
        }
        result.pool = combined;
    }
    if safety.cost < result.best.cost {
        result.best = safety;
    }
    let mut unique: HashSet<_> = result.best.routes.iter().cloned().collect();
    let mut pool = result.best.routes.clone();
    let cap = pool.len().saturating_add(options.pool_limit);
    for route in result.pool {
        if pool.len() >= cap {
            break;
        }
        if unique.contains(&route) {
            continue;
        }
        if inst.route_cost(&route).is_none() {
            return Err("invalid portfolio column".into());
        }
        let mut seen = HashSet::new();
        if !route.iter().all(|id| seen.insert(*id)) {
            return Err("duplicate service in column".into());
        }
        unique.insert(route.clone());
        pool.push(route);
    }
    result.pool = pool;
    let mut traces = traces.into_inner().map_err(|_| "trace lock poisoned")?;
    traces.sort_by_key(|t| t.second);
    Ok((result, traces))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn small() -> Instance {
        Instance::new(
            10,
            vec![8, 2, 0],
            vec![2, 8, 0],
            vec![
                vec![0, 5, 5, 1],
                vec![5, 0, 2, 4],
                vec![5, 2, 0, 4],
                vec![1, 4, 4, 0],
            ],
        )
        .unwrap()
    }
    #[test]
    fn paired_fixed_work() {
        let inst = small();
        for name in [
            "joint",
            "separate",
            "dual",
            "joint_classic",
            "separate_classic",
        ] {
            let strategy = name.parse().unwrap();
            let o = Options {
                workers: if matches!(strategy, Strategy::Joint | Strategy::Separate) {
                    1
                } else {
                    2
                },
                iterations: 8,
                time_limit: None,
                pool_limit: 5,
                ..Options::default()
            };
            let r = solve_with_strategy(&inst, &o, None, strategy).unwrap();
            assert_eq!(r.best, inst.evaluate(&r.best.routes).unwrap());
            assert!(r.pool.len() <= r.best.routes.len() + 5);
            assert!(r.pool.starts_with(&r.best.routes));
            assert!(r.pool.iter().all(|v| inst.route_cost(v).is_some()));
            assert_eq!(
                r.best,
                solve_with_strategy(&inst, &o, None, strategy).unwrap().best
            );
            let stopped = Options {
                iterations: 0,
                ..o.clone()
            };
            assert_eq!(
                r.best,
                solve_with_strategy(&inst, &stopped, Some(&r.best), strategy)
                    .unwrap()
                    .best
            );
        }
    }
    #[test]
    fn rejects_bad_configuration() {
        let inst = small();
        let mut warm = inst.fallback();
        warm.cost = 0;
        assert!(
            solve_with_strategy(&inst, &Options::default(), Some(&warm), Strategy::Joint).is_err()
        );
        assert!(solve_with_strategy(&inst, &Options::default(), None, Strategy::Dual).is_err());
        assert!("other".parse::<Strategy>().is_err());
    }
}
