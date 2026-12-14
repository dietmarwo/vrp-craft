use std::time::Duration;

use ails_rust::vrpddp::{self, Instance, Options, Route};
use pyo3::prelude::*;

use super::{guarded, value_error, InstanceError, RouteError};

type NativeOutcome = (Vec<Route>, i64, Vec<Route>, u64, u64, u64);

/// Solve a VRPDDP instance and return routes, cost, route pool, and search counters.
/// Service routes omit depot endpoints. The interpreter lock is released during the solve.
#[pyfunction]
#[pyo3(signature = (
    capacity, delivery, pickup, distance, /, *, time_limit=Some(1.0), workers=1,
    seed=0, iterations=None, cooperate=true, warm_routes=None, pool_limit=0
))]
#[allow(clippy::too_many_arguments)]
pub(super) fn solve_vrpddp(
    py: Python<'_>,
    capacity: i64,
    delivery: Vec<i64>,
    pickup: Vec<i64>,
    distance: Vec<Vec<i64>>,
    time_limit: Option<f64>,
    workers: usize,
    seed: u64,
    iterations: Option<u64>,
    cooperate: bool,
    warm_routes: Option<Vec<Route>>,
    pool_limit: usize,
) -> PyResult<NativeOutcome> {
    let time_limit = time_limit
        .map(Duration::try_from_secs_f64)
        .transpose()
        .map_err(|_| value_error("time_limit must be a finite, nonnegative number of seconds"))?;
    let options = Options {
        seed,
        workers,
        time_limit,
        iterations: iterations.unwrap_or(u64::MAX),
        pool_limit,
        cooperate,
    };
    py.detach(|| {
        guarded(|| {
            let instance = Instance::new(capacity, delivery, pickup, distance)
                .map_err(InstanceError::new_err)?;
            let warm = warm_routes
                .map(|routes| instance.evaluate(&routes))
                .transpose()
                .map_err(RouteError::new_err)?;
            let outcome = vrpddp::solve(&instance, &options, warm.as_ref()).map_err(value_error)?;
            Ok((
                outcome.best.routes,
                outcome.best.cost,
                outcome.pool,
                outcome.iterations,
                outcome.accepted,
                outcome.improvements,
            ))
        })?
    })
}
