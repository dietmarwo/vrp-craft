//! Reuse the neighbourhood and the native route profiles across offspring.
use super::{
    local::Local,
    rng::Rng,
    state::{Model, State},
    IlsMode, IlsTrace,
};
use crate::vrpddp::{Instance, Solution};
use std::time::Instant;

pub(in crate::vrpddp) struct Descent<'a> {
    model: Model<'a>,
    search: Local,
    rng: Rng,
    end: Option<Instant>,
}

impl<'a> Descent<'a> {
    pub fn new(inst: &'a Instance, mode: IlsMode, seed: u64, end: Option<Instant>) -> Option<Self> {
        let model = Model::new(inst, mode);
        let search = Local::new(&model, end)?;
        Some(Self {
            model,
            search,
            rng: Rng::new(seed),
            end,
        })
    }

    /// Start from a checked cover or from a shuffled assignment. A low penalty
    /// kick may temporarily overload a route. Never export such a state.
    pub fn polish(
        &mut self,
        start: Option<&Solution>,
        kick: bool,
        trace: &mut IlsTrace,
    ) -> Result<Option<Solution>, String> {
        let mut state = if let Some(cover) = start {
            let Some(state) = State::from_solution(&self.model, cover)? else {
                return Ok(None);
            };
            state
        } else {
            State::random(&self.model, &mut self.rng)
        };
        if kick
            && !self.search.improve(
                &self.model,
                &mut state,
                1.0,
                false,
                &mut self.rng,
                self.end,
                trace,
            )
        {
            return Ok(None);
        }
        if !self.search.improve(
            &self.model,
            &mut state,
            100_000.0,
            true,
            &mut self.rng,
            self.end,
            trace,
        ) {
            return Ok(None);
        }
        let score = state.score();
        if !score.feasible() || i64::try_from(score.distance).is_err() {
            return Ok(None);
        }
        state.export(&self.model).map(Some)
    }
}
