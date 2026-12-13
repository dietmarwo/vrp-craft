use std::time::{Duration, Instant};

use crate::{
    instance::Instance,
    selectors::{
        select_for_perturbation_until, RawFailure, SelectionError, Selector, SelectorParameters,
        SelectorRandom,
    },
    solution::Solution,
};

use super::trace::{Trace, TraceEvent};

pub(super) struct SelectorRun {
    method: Selector,
    parameters: Option<SelectorParameters>,
    rng: SelectorRandom,
    timed: bool,
    pub(super) calls: u64,
    pub(super) fallbacks: u64,
    pub(super) failure: Option<SelectionError>,
    pub(super) elapsed: Duration,
}

impl SelectorRun {
    pub(super) fn new(
        method: Selector,
        parameters: Option<SelectorParameters>,
        seed: u64,
        traced: bool,
        timed: bool,
    ) -> Self {
        let mut rng = SelectorRandom::new(seed);
        rng.set_record_draws(traced);
        Self {
            method,
            parameters,
            rng,
            timed,
            calls: 0,
            fallbacks: 0,
            failure: None,
            elapsed: Duration::ZERO,
        }
    }

    pub(super) fn select(
        &mut self,
        instance: &Instance,
        solution: &Solution,
        quota: usize,
        trace: &mut Trace<'_>,
        stop: &mut dyn FnMut() -> bool,
    ) -> Option<Vec<usize>> {
        if stop() {
            return None;
        }
        let start = self.timed.then(Instant::now);
        self.calls += 1;
        let result = select_for_perturbation_until(
            self.method,
            instance,
            solution,
            quota,
            &mut self.rng,
            self.parameters,
            stop,
        );
        if let Some(start) = start {
            self.elapsed += start.elapsed();
        }
        if trace.write.is_some() {
            for draw in self.rng.take_draws() {
                trace.emit(TraceEvent::SelectorRng {
                    iteration: trace.iteration,
                    draw,
                });
            }
        }
        let (chosen, rejected) = match result {
            Ok(order) => (order, None),
            Err(SelectionError::Failed(RawFailure::Interrupted)) => return None,
            Err(error) if self.method == Selector::Designed => {
                if trace.write.is_some() {
                    trace.emit(TraceEvent::SelectorFailure {
                        iteration: trace.iteration,
                        method: self.method,
                        quota,
                        reason: error.name(),
                    });
                }
                self.failure = Some(error);
                return None;
            }
            Err(error) => {
                self.fallbacks += 1;
                // The work solution is complete until selection succeeds. Omega
                // caps the quota below the number of assigned customers.
                ((1..=quota).collect(), Some(error))
            }
        };
        if trace.write.is_some() {
            let completed = rejected.is_some();
            let raw = match rejected {
                Some(SelectionError::InvalidOutput { raw, .. }) => raw,
                Some(_) => Vec::new(),
                None => chosen.iter().map(|&id| id as i32).collect(),
            };
            trace.emit(TraceEvent::Selector {
                iteration: trace.iteration,
                method: self.method,
                quota,
                completed,
                raw,
                chosen: chosen.clone(),
            });
        }
        Some(chosen)
    }
}
