use std::time::Instant;

use crate::vrpddp::{ils::controller, Instance, Solution};

pub(super) fn run(
    inst: &Instance,
    safety: &Solution,
    offered: Option<&Solution>,
    seed: u64,
    iters: usize,
    end: Option<Instant>,
) -> (Solution, String) {
    controller::initial_trial(inst, safety, offered, seed, iters as u64, end)
}
