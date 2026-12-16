//! DARP conversion only. All search and schedule computation runs outside the GIL.
use std::collections::BTreeMap;
use std::time::Duration;

use ails_rust::darp::{self, DarpOptions, DarpProblem, DarpSolution};
use pyo3::prelude::*;

use super::{guarded, value_error};

type Model = (
    usize,
    usize,
    Vec<Vec<f64>>,
    Vec<(f64, f64)>,
    Vec<f64>,
    Vec<usize>,
    Vec<f64>,
    f64,
);
type Schedule = (f64, Vec<(Vec<usize>, Vec<f64>, f64)>);
type Response = (
    Option<Schedule>,
    Vec<(f64, Vec<usize>)>,
    BTreeMap<&'static str, usize>,
);

fn unpack(model: Model) -> DarpProblem {
    let (vehicles, capacity, travel, windows, service, demands, max_ride, max_duration) = model;
    DarpProblem {
        requests: demands.len(),
        vehicles,
        capacity,
        travel,
        windows,
        service,
        demands,
        max_ride,
        max_duration,
    }
}

fn schedule(solution: DarpSolution) -> Schedule {
    (
        solution.cost,
        solution
            .routes
            .into_iter()
            .map(|r| (r.nodes, r.starts, r.cost))
            .collect(),
    )
}

#[pyfunction]
pub(super) fn evaluate_darp(
    py: Python<'_>,
    model: Model,
    routes: Vec<Vec<usize>>,
) -> PyResult<Schedule> {
    py.detach(move || guarded(|| darp::evaluate(&unpack(model), &routes).map(schedule)))?
        .map_err(value_error)
}

#[pyfunction]
#[pyo3(signature=(model, /, *, time_limit, iterations, seed, pool_size, warm_start=None, dual_prices=None, fragments=false))]
#[allow(clippy::too_many_arguments)]
pub(super) fn solve_darp(
    py: Python<'_>,
    model: Model,
    time_limit: Option<f64>,
    iterations: usize,
    seed: u64,
    pool_size: usize,
    warm_start: Option<Vec<Vec<usize>>>,
    dual_prices: Option<Vec<f64>>,
    fragments: bool,
) -> PyResult<Response> {
    let time_limit = time_limit
        .map(Duration::try_from_secs_f64)
        .transpose()
        .map_err(|_| value_error("invalid DARP time limit"))?;
    let options = DarpOptions {
        time_limit,
        iterations,
        seed,
        pool_size,
        warm_start,
        dual_prices,
    };
    let solver = if fragments {
        darp::solve_with_fragments
    } else {
        darp::solve
    };
    let result = py
        .detach(move || guarded(|| solver(&unpack(model), &options)))?
        .map_err(value_error)?;
    let s = result.stats;
    let stats = BTreeMap::from([
        ("iterations", s.iterations),
        ("route_checks", s.route_checks),
        ("insertion_trials", s.insertion_trials),
        ("relocations", s.relocations),
        ("swaps", s.swaps),
        ("chains", s.chains),
        ("destroy_repairs", s.destroy_repairs),
        ("exact_nodes", s.exact_nodes),
        ("fragment_attempts", s.fragment_attempts),
        ("fragment_merges", s.fragment_merges),
        ("fragment_links", s.fragment_links),
    ]);
    let columns = result
        .pool
        .into_iter()
        .flat_map(|p| p.routes)
        .filter(|r| !r.nodes.is_empty())
        .map(|r| (r.cost, r.nodes))
        .collect();
    Ok((result.best.map(schedule), columns, stats))
}
