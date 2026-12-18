//! Native single-worker controls for the assignment experiments.
use crate::vrpddp::{
    ils::{
        local::Local,
        rng::Rng,
        state::{Model, State},
        Descent,
    },
    warm::{construct, Profile},
    IlsMode, IlsTrace, Instance, Solution, Strategy,
};
use std::time::Instant;

const MODE: IlsMode = IlsMode::Separate;

fn expired(end: Option<Instant>) -> bool {
    end.is_some_and(|deadline| Instant::now() >= deadline)
}

/// Return the original random initialization or the raw warm-profile start.
pub fn start(inst: &Instance, arm: &str, seed: u64, end: Option<Instant>) -> Option<Solution> {
    if expired(end) {
        return None;
    }
    let strategy = match arm {
        "randomstart" => {
            return Descent::new(inst, MODE, seed, end)?
                .polish(None, false, &mut IlsTrace::default())
                .ok()
                .flatten()
                .filter(|_| !expired(end));
        }
        "tour" => Strategy::WarmTour,
        "split" => Strategy::WarmSplit,
        "regret" => Strategy::WarmRegret,
        _ => return None,
    };
    let mut incumbent = inst.fallback();
    construct(
        inst,
        MODE,
        Profile::for_strategy(strategy)?,
        seed,
        0,
        None,
        end,
        &mut Default::default(),
        &mut incumbent,
    )
    .filter(|_| !expired(end))
}

/// Run the same exhaustive native local pass on each verified start.
pub fn descend(inst: &Instance, s: &Solution, seed: u64, end: Option<Instant>) -> Solution {
    if !expired(end) {
        if let Some(candidate) = Descent::new(inst, MODE, seed, end)
            .and_then(|mut descent| {
                descent
                    .polish(Some(s), false, &mut IlsTrace::default())
                    .ok()
                    .flatten()
            })
            .filter(|candidate| !expired(end) && candidate.cost < s.cost)
        {
            return candidate;
        }
    }
    s.clone()
}

/// Run an ordinary native restricted pass with the fresh controller penalty.
/// A verified uphill result is a valid proposal for a checkpoint resume.
pub fn perturb(inst: &Instance, s: &Solution, seed: u64, end: Option<Instant>) -> Option<Solution> {
    if expired(end) {
        return None;
    }
    let model = Model::new(inst, MODE);
    let mut local = Local::new(&model, end)?;
    let mut state = State::from_solution(&model, s).ok()??;
    let mut rng = Rng::new(seed);
    let initial_penalty = 0.1 + (100_000.0 - 0.1) / 2.0;
    if !local.improve(
        &model,
        &mut state,
        initial_penalty,
        false,
        &mut rng,
        end,
        &mut IlsTrace::default(),
    ) {
        return None;
    }
    state.export(&model).ok().filter(|_| !expired(end))
}
