//! Private bridge to the unchanged solver's checked model and ordinary descent.

#[path = "../../../src/vrpddp/ils/mod.rs"]
mod ils;
#[path = "../../../src/vrpddp/model.rs"]
mod model;
#[path = "../../../src/vrpddp/moves.rs"]
mod moves;
#[path = "../../../src/vrpddp/population/mod.rs"]
mod population;
#[path = "../../../src/vrpddp/portfolio.rs"]
mod portfolio;
#[path = "../../../src/vrpddp/search.rs"]
mod search;
#[path = "../../../src/vrpddp/warm/mod.rs"]
mod warm;
pub use portfolio::Strategy;
pub use search::{solve, Options, Outcome};

pub use ils::{IlsMode, IlsTrace};
pub use model::{Instance, Route, Solution};
use std::time::Instant;

pub fn polish(
    instance: &Instance,
    start: &Solution,
    seed: u64,
    end: Option<Instant>,
    trace: &mut IlsTrace,
) -> Result<Option<Solution>, String> {
    let Some(mut descent) = ils::Descent::new(instance, IlsMode::Separate, seed, end) else {
        return Ok(None);
    };
    descent.polish(Some(start), false, trace)
}
