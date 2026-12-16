//! Independent constructors for the two search representations.
mod regret;
mod split;
mod tour;

use super::{IlsMode, Instance, Solution, Strategy};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub(super) type Counters = BTreeMap<&'static str, u64>;

#[derive(Clone, Copy)]
pub(super) struct Profile {
    effort: usize,
    diverse: bool,
    split: bool,
    regret: bool,
    pub restart: Option<u64>,
    pub width: usize,
}

impl Profile {
    pub fn for_strategy(strategy: Strategy) -> Option<Self> {
        use Strategy::*;
        let (effort, stage, restart, width) = match strategy {
            WarmNn => (0, 0, None, 50),
            WarmTour => (2, 0, None, 50),
            WarmDiverse => (2, 1, None, 50),
            WarmSplit => (2, 2, None, 50),
            WarmRegret => (2, 3, None, 50),
            WarmRestart => (2, 3, Some(1200), 50),
            WarmTrim => (1, 3, Some(2400), 30),
            WarmFast => (1, 3, Some(4000), 18),
            _ => return None,
        };
        Some(Self {
            effort,
            diverse: stage >= 1,
            split: stage >= 2,
            regret: stage >= 3,
            restart,
            width,
        })
    }
}

fn bump(c: &mut Counters, key: &'static str) {
    *c.entry(key).or_default() += 1;
}

fn paired(s: &Solution, n: usize) -> bool {
    s.routes.iter().all(|r| {
        r.len() % 2 == 0
            && r.as_chunks::<2>()
                .0
                .iter()
                .all(|p| p[0] <= n && p[1] == n + p[0])
    })
}

// Ignore vehicle numbering. This is telemetry, never a feasibility or identity test.
fn fingerprint(s: &Solution) -> u64 {
    let mut routes: Vec<_> = s.routes.iter().collect();
    routes.sort_unstable();
    routes
        .into_iter()
        .flat_map(|r| r.iter().copied().chain([0]))
        .fold(0xcbf29ce484222325, |h, i| {
            (h ^ i as u64).wrapping_mul(0x100000001b3)
        })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn construct(
    inst: &Instance,
    mode: IlsMode,
    profile: Profile,
    seed: u64,
    round: u64,
    input: Option<&Solution>,
    end: Option<Instant>,
    counts: &mut Counters,
    incumbent: &mut Solution,
) -> Option<Solution> {
    let initial = round == 0;
    let independent = mode == IlsMode::Separate;
    let input =
        input.filter(|s| s.routes.len() <= inst.n() && (independent || paired(s, inst.n())));
    let start = Instant::now();
    // Reserve most of a short call for local search. No wall-clock branch in fixed work.
    let stop = end.map(|e| {
        start
            + (e.saturating_duration_since(start) / 4).min(Duration::from_millis(if initial {
                100
            } else {
                40
            }))
    });
    let key = (if independent && !profile.diverse {
        seed.wrapping_sub(1)
    } else {
        seed
    })
    .wrapping_add(round.wrapping_mul(0x9e3779b97f4a7c15));
    let mut plan = if !initial && independent && round % 2 == 1 {
        input.cloned()
    } else {
        None
    };
    if plan.is_none() {
        bump(counts, "tour_calls");
        plan = tour::build(inst, key, profile.effort, stop);
        if plan.is_some() {
            bump(counts, "tours");
        }
    }
    if let Some(base) = &plan {
        if initial {
            counts.insert("tour_cost", base.cost as u64);
        }
        if independent && profile.split && paired(base, inst.n()) {
            bump(counts, "split_calls");
            if let Some(new) = split::improve(inst, base, key, profile.effort, stop) {
                bump(counts, "split_accepted");
                plan = Some(new);
            }
        }
    }
    // Regret may deliberately choose a different, dearer starting point.
    // Never lose a cheaper checked intermediate, even on timeout.
    if let Some(base) = &plan {
        if base.cost < incumbent.cost {
            incumbent.clone_from(base);
        }
    }
    if independent && profile.regret {
        if let Some(base) = &plan {
            bump(counts, "regret_calls");
            if let Some(new) = regret::rebuild(inst, base, key, profile.effort, stop) {
                // Diversification can trade some distance for a new split assignment.
                if !initial || i128::from(new.cost) * 100 <= i128::from(base.cost) * 110 {
                    bump(counts, "regret_accepted");
                    plan = Some(new);
                }
            }
        }
    }
    if initial && input.is_some_and(|w| plan.as_ref().is_none_or(|p| w.cost < p.cost)) {
        bump(counts, "input_used");
        plan = input.cloned();
    }
    if stop.is_some_and(|e| Instant::now() >= e) {
        bump(counts, "construction_limits");
    }
    let checked = inst.evaluate(&plan?.routes).ok()?;
    if checked.routes.len() > inst.n() || (!independent && !paired(&checked, inst.n())) {
        return None;
    }
    if checked.cost < incumbent.cost {
        incumbent.clone_from(&checked);
    }
    if initial {
        counts.insert("start_cost", checked.cost as u64);
        counts.insert("start_hash", fingerprint(&checked));
    } else {
        bump(counts, "rebuilt");
    }
    Some(checked)
}
