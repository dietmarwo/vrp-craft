//! Python bindings for the vrp-craft routing solvers.
//!
//! The bindings call the public API of the `ails-rust` library and add no solver logic.
//! Node IDs seen from Python are translated to the solver's internal node numbers here.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ails_rust::checker::{self, CheckError, CheckedRoutes, Cost, Fleet};
use ails_rust::dispatch::{
    self, DispatchConfig, DispatchExperiments, DispatchStatus, InfeasibilityProof, ProjectedStart,
    WarmStartStatus,
};
use ails_rust::engine::{self, Budget, EngineConfig, SearchStats, SolveError};
use ails_rust::instance::Instance as Model;
use ails_rust::parallel::{
    self, ParallelError, ParallelOptions, ParallelResult, ParallelStrategy, ParallelTermination,
    StartKind, WorkerSummary, SEED_SCHEDULE_VERSION, WORKER_COUNT,
};
use ails_rust::selectors::{candidate, Selector, SelectorParameters};
use pyo3::create_exception;
use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList};

mod darp;
mod rich;
mod vrpddp;

const DEFAULT_NEIGHBORS: usize = 100;
const DEFAULT_ITERATIONS: u64 = 1000;
const DEFAULT_RESTARTS: usize = 8;
const ROUTE_HEADER: &str = "AILS-ROUTES 1 external-ids";

/// A plan as returned to Python: its cost and its routes of node IDs.
type CostAndRoutes = (Py<PyAny>, Vec<Vec<i64>>);

create_exception!(
    vrp_craft,
    InstanceError,
    PyValueError,
    "The instance data or instance file is invalid."
);
create_exception!(
    vrp_craft,
    RouteError,
    PyValueError,
    "A plan failed the independent check, or route text is malformed."
);
create_exception!(
    vrp_craft,
    SolverError,
    PyRuntimeError,
    "The solver failed internally. No result of the call is valid."
);
create_exception!(
    vrp_craft,
    SelectorContractError,
    SolverError,
    "A compiled selector violated its contract. The run has no result."
);

fn value_error(message: impl Into<String>) -> PyErr {
    PyValueError::new_err(message.into())
}

fn seconds(duration: Duration) -> f64 {
    duration.as_secs_f64()
}

/// Run solver code and turn a Rust panic into `SolverError` instead of a `BaseException`.
fn guarded<T>(work: impl FnOnce() -> T) -> PyResult<T> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_owned());
        SolverError::new_err(format!("internal solver error: {message}"))
    })
}

fn cost_object(py: Python<'_>, cost: Cost) -> PyResult<Py<PyAny>> {
    Ok(match cost {
        Cost::Integer(value) => value.into_pyobject(py)?.into_any().unbind(),
        Cost::Floating(value) => value.into_pyobject(py)?.into_any().unbind(),
    })
}

fn integers(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Vec<i64>> {
    if obj.is_instance_of::<pyo3::types::PyString>() {
        return Err(PyTypeError::new_err(format!(
            "{what} must be a sequence of integers, not a string"
        )));
    }
    obj.try_iter()?
        .map(|item| item?.extract::<i64>())
        .collect::<PyResult<Vec<_>>>()
        .map_err(|error| annotate(obj.py(), error, what))
}

fn annotate(py: Python<'_>, error: PyErr, what: &str) -> PyErr {
    if error.is_instance_of::<PyTypeError>(py) {
        PyTypeError::new_err(format!("{what}: {}", error.value(py)))
    } else {
        error
    }
}

/// Convert any iterable of iterables of integers into routes of node IDs.
fn routes_arg(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Vec<Vec<i64>>> {
    if obj.is_instance_of::<pyo3::types::PyString>() {
        return Err(PyTypeError::new_err(format!(
            "{what} must be a sequence of routes, not a string"
        )));
    }
    obj.try_iter()
        .map_err(|error| annotate(obj.py(), error, what))?
        .map(|route| integers(&route?, what))
        .collect()
}

fn fleet_arg(max_routes: Option<usize>, exact_routes: Option<usize>) -> PyResult<Option<Fleet>> {
    match (max_routes, exact_routes) {
        (Some(_), Some(_)) => Err(value_error("pass max_routes or exact_routes, not both")),
        (Some(limit), None) => Ok(Some(Fleet::AtMost(limit))),
        (None, Some(limit)) => Ok(Some(Fleet::Exactly(limit))),
        (None, None) => Ok(None),
    }
}

fn fleet_text(fleet: Fleet) -> String {
    match fleet {
        Fleet::AtMost(limit) => format!("at most {limit}"),
        Fleet::Exactly(limit) => format!("exactly {limit}"),
    }
}

/// A CVRP instance: one depot, customers with demands, one vehicle capacity and travel costs.
///
/// Create an instance with `from_file`, `from_text`, `from_matrix` or `from_coordinates`.
/// Instances are immutable and can be shared between threads.
///
/// Every node has an integer ID. Routes passed to and returned by this package list
/// customer IDs and leave out the depot. For a file, the IDs are the node numbers in the
/// file. For arrays, the IDs default to the positions `0 .. n-1`, with the depot at 0,
/// unless `ids` is given.
#[pyclass(frozen, module = "vrp_craft")]
pub struct Instance {
    model: Arc<Model>,
    ids: Vec<i64>,
    index: HashMap<i64, usize>,
}

impl Instance {
    fn new(model: Model, ids: Option<Vec<i64>>) -> PyResult<Self> {
        let size = model.size();
        let ids = match ids {
            Some(ids) => {
                if ids.len() != size {
                    return Err(InstanceError::new_err(format!(
                        "ids has {} entries for {size} nodes",
                        ids.len()
                    )));
                }
                ids
            }
            None => (0..size)
                .map(|node| model.external_id(node).expect("node has an ID"))
                .collect(),
        };
        let index: HashMap<i64, usize> = ids
            .iter()
            .enumerate()
            .map(|(node, &id)| (id, node))
            .collect();
        if index.len() != size {
            return Err(InstanceError::new_err("ids must be unique"));
        }
        Ok(Self {
            model: Arc::new(model),
            ids,
            index,
        })
    }

    fn node(&self, id: i64) -> PyResult<usize> {
        self.index
            .get(&id)
            .copied()
            .ok_or_else(|| value_error(format!("unknown node ID {id}")))
    }

    fn to_ids(&self, routes: &[Vec<usize>]) -> Vec<Vec<i64>> {
        routes
            .iter()
            .map(|route| route.iter().map(|&node| self.ids[node]).collect())
            .collect()
    }

    fn to_nodes(&self, routes: &[Vec<i64>]) -> PyResult<Vec<Vec<usize>>> {
        routes
            .iter()
            .map(|route| {
                route
                    .iter()
                    .map(|&id| {
                        self.index
                            .get(&id)
                            .copied()
                            .ok_or_else(|| RouteError::new_err(format!("unknown node ID {id}")))
                    })
                    .collect()
            })
            .collect()
    }

    /// Translate a previous plan into the solver's own stable IDs.
    ///
    /// IDs that are not part of this instance stay distinct and unknown, so the solver
    /// drops them during projection and still detects repeated IDs.
    fn to_model_ids(&self, previous: &[Vec<i64>]) -> Vec<Vec<i64>> {
        let mut unknown: HashMap<i64, i64> = HashMap::new();
        let mut next = (0..self.model.size())
            .filter_map(|node| self.model.external_id(node))
            .max()
            .unwrap_or(0);
        previous
            .iter()
            .map(|route| {
                route
                    .iter()
                    .map(|&id| match self.index.get(&id) {
                        Some(&node) => self.model.external_id(node).expect("node has an ID"),
                        None => *unknown.entry(id).or_insert_with(|| {
                            next = next.checked_add(1).expect("ID range exhausted");
                            next
                        }),
                    })
                    .collect()
            })
            .collect()
    }

    fn user_ids(&self, ids: &[i64]) -> Vec<i64> {
        ids.iter()
            .map(|&id| self.ids[self.model.internal_id(id).expect("known ID")])
            .collect()
    }

    fn projection(&self, projected: &ProjectedStart) -> Projection {
        Projection {
            routes: projected
                .routes
                .iter()
                .map(|route| self.user_ids(route))
                .collect(),
            unassigned: self.user_ids(&projected.unassigned),
        }
    }

    fn check_error(&self, error: CheckError) -> PyErr {
        let id = |node: usize| self.ids.get(node).copied();
        let message = match error {
            CheckError::InvalidCustomer { route, customer } => match id(customer) {
                Some(id) => format!("route {} contains node {id}, which is the depot", route + 1),
                None => format!("route {} contains an invalid node", route + 1),
            },
            CheckError::DuplicateCustomer(customer) => format!(
                "customer {} occurs more than once",
                id(customer).unwrap_or_default()
            ),
            CheckError::MissingCustomer(customer) => {
                format!("customer {} is missing", id(customer).unwrap_or_default())
            }
            CheckError::FleetMismatch {
                policy,
                nonempty_routes,
            } => format!(
                "{nonempty_routes} nonempty routes, but the fleet allows {}",
                fleet_text(policy)
            ),
            other => other.to_string(),
        };
        RouteError::new_err(message)
    }

    fn checked(&self, routes: &[Vec<usize>], fleet: Fleet) -> PyResult<CheckedRoutes> {
        checker::check_routes(&self.model, routes, fleet, None)
            .map_err(|error| self.check_error(error))
    }

    fn unlimited(&self) -> Fleet {
        Fleet::AtMost(usize::MAX)
    }
}

fn read_model(result: Result<Model, ails_rust::instance::InstanceError>) -> PyResult<Model> {
    result.map_err(|error| InstanceError::new_err(error.to_string()))
}

fn build_model(
    work: impl FnOnce() -> Result<Model, ails_rust::instance::InstanceError>,
) -> PyResult<Model> {
    read_model(guarded(work)?)
}

#[pymethods]
impl Instance {
    /// Read a CVRPLIB file with coordinates or an explicit matrix.
    ///
    /// `rounded=False` uses unrounded Euclidean distances, like `--unrounded` on the
    /// command line. Raises `OSError` if the file cannot be read and `InstanceError`
    /// if its content is invalid.
    #[staticmethod]
    #[pyo3(signature = (path, *, rounded=true, neighbor_limit=DEFAULT_NEIGHBORS))]
    fn from_file(path: PathBuf, rounded: bool, neighbor_limit: usize) -> PyResult<Self> {
        // Report an unreadable file as OSError; the solver then parses the same file.
        std::fs::read(&path)?;
        Self::new(
            build_model(|| Model::read(&path, rounded, neighbor_limit))?,
            None,
        )
    }

    /// Parse the text of a CVRPLIB file.
    #[staticmethod]
    #[pyo3(signature = (text, *, rounded=true, neighbor_limit=DEFAULT_NEIGHBORS))]
    fn from_text(text: &str, rounded: bool, neighbor_limit: usize) -> PyResult<Self> {
        Self::new(
            build_model(|| Model::parse(text, rounded, neighbor_limit))?,
            None,
        )
    }

    /// Build an instance from a square matrix of nonnegative integer costs.
    ///
    /// Row and column 0 belong to the depot. `demands[0]` must be 0. The search needs a
    /// symmetric matrix; `check` also accepts a directed one. `ids` gives one unique
    /// integer ID per node, depot first, and defaults to `0 .. n-1`.
    #[staticmethod]
    #[pyo3(signature = (matrix, demands, capacity, *, ids=None, neighbor_limit=DEFAULT_NEIGHBORS))]
    fn from_matrix(
        matrix: &Bound<'_, PyAny>,
        demands: &Bound<'_, PyAny>,
        capacity: i64,
        ids: Option<&Bound<'_, PyAny>>,
        neighbor_limit: usize,
    ) -> PyResult<Self> {
        let demands = integers(demands, "demands")?;
        let ids = ids_arg(ids, demands.len())?;
        let rows = matrix
            .try_iter()
            .map_err(|error| annotate(matrix.py(), error, "matrix"))?
            .map(|row| {
                row?.try_iter()?
                    .map(|cell| cell?.extract::<u64>())
                    .collect::<PyResult<Vec<u64>>>()
            })
            .collect::<PyResult<Vec<_>>>()
            .map_err(|error| annotate(matrix.py(), error, "matrix"))?;
        Self::new(
            build_model(|| Model::from_matrix(capacity, demands, rows, neighbor_limit))?,
            Some(ids),
        )
    }

    /// Build an instance from planar coordinates with Euclidean costs.
    ///
    /// `coordinates[0]` is the depot. With `rounded=True` each distance is rounded to
    /// the nearest integer, as in the CVRPLIB X instances. `ids` gives one unique
    /// integer ID per node, depot first, and defaults to `0 .. n-1`.
    #[staticmethod]
    #[pyo3(signature = (coordinates, demands, capacity, *, rounded=true, ids=None, neighbor_limit=DEFAULT_NEIGHBORS))]
    fn from_coordinates(
        coordinates: &Bound<'_, PyAny>,
        demands: &Bound<'_, PyAny>,
        capacity: i64,
        rounded: bool,
        ids: Option<&Bound<'_, PyAny>>,
        neighbor_limit: usize,
    ) -> PyResult<Self> {
        let demands = integers(demands, "demands")?;
        let ids = ids_arg(ids, demands.len())?;
        let points = coordinates
            .try_iter()
            .map_err(|error| annotate(coordinates.py(), error, "coordinates"))?
            .map(|point| {
                let pair = point?
                    .try_iter()?
                    .map(|value| value?.extract::<f64>())
                    .collect::<PyResult<Vec<f64>>>()?;
                match pair[..] {
                    [x, y] => Ok((x, y)),
                    _ => Err(InstanceError::new_err(
                        "each coordinate must have exactly two values",
                    )),
                }
            })
            .collect::<PyResult<Vec<_>>>()
            .map_err(|error| annotate(coordinates.py(), error, "coordinates"))?;
        Self::new(
            build_model(|| {
                Model::from_euclidean(capacity, demands, points, rounded, neighbor_limit)
            })?,
            Some(ids),
        )
    }

    /// Name from the instance file, or an empty string.
    #[getter]
    fn name(&self) -> &str {
        &self.model.name
    }

    /// Number of nodes, including the depot.
    #[getter]
    fn size(&self) -> usize {
        self.model.size()
    }

    /// Number of customers.
    #[getter]
    fn customers(&self) -> usize {
        self.model.size() - 1
    }

    /// Vehicle capacity.
    #[getter]
    fn capacity(&self) -> i64 {
        self.model.capacity
    }

    /// Demand per node in instance order. The first entry is the depot and is 0.
    #[getter]
    fn demands(&self) -> Vec<i64> {
        self.model.demand.clone()
    }

    /// Node IDs in instance order. The first entry is the depot.
    #[getter]
    fn ids(&self) -> Vec<i64> {
        self.ids.clone()
    }

    /// ID of the depot.
    #[getter]
    fn depot(&self) -> i64 {
        self.ids[0]
    }

    /// True if all costs are integers. Plan costs are then Python integers.
    #[getter]
    fn integer_costs(&self) -> bool {
        self.model.has_integer_costs()
    }

    /// True if the cost from a to b equals the cost from b to a for all nodes.
    #[getter]
    fn symmetric(&self) -> bool {
        self.model.is_symmetric()
    }

    /// Total demand divided by the capacity, rounded up. No plan can use fewer routes.
    #[getter]
    fn min_routes(&self) -> usize {
        self.model.min_number_routes()
    }

    /// Demand of the node with this ID.
    fn demand(&self, id: i64) -> PyResult<i64> {
        Ok(self.model.demand[self.node(id)?])
    }

    /// Travel cost from node `a` to node `b`, by ID. An integer for integer costs.
    fn distance(&self, py: Python<'_>, a: i64, b: i64) -> PyResult<Py<PyAny>> {
        let (from, to) = (self.node(a)?, self.node(b)?);
        Ok(match self.model.integer_dist(from, to) {
            Some(value) => value.into_pyobject(py)?.into_any().unbind(),
            None => self
                .model
                .dist(from, to)
                .into_pyobject(py)?
                .into_any()
                .unbind(),
        })
    }

    fn __repr__(&self) -> String {
        format!(
            "Instance(name='{}', customers={}, capacity={}, min_routes={})",
            self.model.name,
            self.model.size() - 1,
            self.model.capacity,
            self.model.min_number_routes()
        )
    }
}

fn ids_arg(ids: Option<&Bound<'_, PyAny>>, size: usize) -> PyResult<Vec<i64>> {
    match ids {
        Some(ids) => integers(ids, "ids"),
        None => Ok((0..size as i64).collect()),
    }
}

/// A previous plan projected onto an instance.
///
/// `routes` keeps the earlier route order, without customers that no longer exist.
/// An emptied route stays in the list as an empty one. `unassigned` lists the
/// customers of the instance that the previous plan does not contain.
#[pyclass(frozen, get_all, module = "vrp_craft")]
pub struct Projection {
    routes: Vec<Vec<i64>>,
    unassigned: Vec<i64>,
}

#[pymethods]
impl Projection {
    fn __repr__(&self) -> String {
        format!(
            "Projection(routes={}, unassigned={})",
            self.routes.len(),
            self.unassigned.len()
        )
    }
}

/// Result of `check`: a plan that passed the independent checker.
///
/// `cost` is the recomputed cost including both depot legs of every route, `loads`
/// has one entry per route, and `vehicles` counts the nonempty routes.
#[pyclass(frozen, get_all, module = "vrp_craft")]
pub struct CheckResult {
    cost: Py<PyAny>,
    loads: Vec<i64>,
    vehicles: usize,
}

#[pymethods]
impl CheckResult {
    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "CheckResult(cost={}, vehicles={})",
            self.cost.bind(py).repr()?,
            self.vehicles
        ))
    }
}

/// A checked plan reported to `on_incumbent` while `solve` is running.
///
/// `elapsed` is in seconds since `solve` was called. `worker_id`, `emission_index`
/// and `start` are set for eight-thread solves and are `None` otherwise.
#[pyclass(frozen, get_all, module = "vrp_craft")]
pub struct Incumbent {
    cost: Py<PyAny>,
    routes: Vec<Vec<i64>>,
    iteration: u64,
    elapsed: f64,
    worker_id: Option<usize>,
    emission_index: Option<u64>,
    start: Option<&'static str>,
}

#[pymethods]
impl Incumbent {
    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "Incumbent(cost={}, iteration={}, elapsed={:.6})",
            self.cost.bind(py).repr()?,
            self.iteration,
            self.elapsed
        ))
    }
}

/// Result of `solve`.
///
/// `status` is `"feasible"`, `"no_feasible_found"` or `"proven_infeasible"`. With a
/// feasible status, `routes`, `cost`, `loads` and `vehicles` describe the best plan,
/// which has passed the independent checker. Otherwise `routes`, `cost` and `loads`
/// are `None`. See the Python API reference for every attribute.
#[pyclass(frozen, get_all, module = "vrp_craft")]
pub struct SolveResult {
    status: &'static str,
    routes: Option<Vec<Vec<i64>>>,
    cost: Option<Py<PyAny>>,
    loads: Option<Vec<i64>>,
    vehicles: usize,
    proof: Option<Py<PyDict>>,
    warm_start: &'static str,
    projection: Option<Py<Projection>>,
    iterations: u64,
    best_iteration: Option<u64>,
    restarts: usize,
    seed: u64,
    selector: Option<&'static str>,
    threads: usize,
    strategy: Option<&'static str>,
    termination: Option<&'static str>,
    winner: Option<usize>,
    winning_start: Option<&'static str>,
    stats: Py<PyDict>,
    timings: Py<PyDict>,
    workers: Option<Py<PyList>>,
}

#[pymethods]
impl SolveResult {
    /// True if a checked plan was found.
    #[getter]
    fn feasible(&self) -> bool {
        self.routes.is_some()
    }

    /// The plan as route-file text, in the format of the command-line tool.
    fn to_text(&self, py: Python<'_>) -> PyResult<String> {
        match (&self.routes, &self.cost) {
            (Some(routes), Some(cost)) => route_text(routes, cost.bind(py)),
            _ => Err(value_error("the result has no plan")),
        }
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let cost = match &self.cost {
            Some(cost) => cost.bind(py).repr()?.to_string(),
            None => "None".to_owned(),
        };
        Ok(format!(
            "SolveResult(status='{}', cost={cost}, vehicles={}, iterations={})",
            self.status, self.vehicles, self.iterations
        ))
    }
}

fn warm_name(status: WarmStartStatus) -> &'static str {
    match status {
        WarmStartStatus::NotProvided => "none",
        WarmStartStatus::Accepted => "accepted",
        WarmStartStatus::Repaired => "repaired",
        WarmStartStatus::Rejected => "rejected",
    }
}

fn start_name(start: StartKind) -> &'static str {
    match start {
        StartKind::Cold => "cold",
        StartKind::Warm => "warm",
        StartKind::PerturbedWarm => "perturbed_warm",
    }
}

fn strategy_name(strategy: ParallelStrategy) -> &'static str {
    match strategy {
        ParallelStrategy::Independent => "independent",
        ParallelStrategy::Diverse => "diverse",
        ParallelStrategy::Portfolio => "portfolio",
        ParallelStrategy::PortfolioAlternate => "portfolio-alternate",
        ParallelStrategy::Cooperative => "cooperative",
    }
}

fn strategy_arg(name: &str) -> PyResult<ParallelStrategy> {
    match name {
        "independent" => Ok(ParallelStrategy::Independent),
        "diverse" => Ok(ParallelStrategy::Diverse),
        "portfolio" => Ok(ParallelStrategy::Portfolio),
        "portfolio-alternate" => Ok(ParallelStrategy::PortfolioAlternate),
        "cooperative" => Ok(ParallelStrategy::Cooperative),
        _ => Err(value_error(format!("unknown strategy '{name}'"))),
    }
}

fn selector_name(selector: Option<Selector>) -> &'static str {
    selector.map_or("baseline", Selector::name)
}

fn selector_arg(name: &str) -> PyResult<Option<Selector>> {
    if name == "baseline" {
        return Ok(None);
    }
    let selector = Selector::from_name(name)
        .ok_or_else(|| value_error(format!("unknown selector '{name}'")))?;
    if !selector.is_available() {
        return Err(value_error(format!(
            "no {selector} candidate is compiled into this build"
        )));
    }
    Ok(Some(selector))
}

fn candidate_arg(name: Option<&str>) -> PyResult<Selector> {
    let selector = match name {
        None => candidate::default_selector(),
        Some("designed") => Selector::Designed,
        Some("tuned") => Selector::Tuned,
        Some(other) => {
            return Err(value_error(format!(
                "expected 'designed' or 'tuned', got '{other}'"
            )))
        }
    };
    if candidate::digest(selector).is_none() {
        return Err(value_error(format!(
            "no {selector} candidate is compiled into this build"
        )));
    }
    Ok(selector)
}

fn proof_dict(
    py: Python<'_>,
    instance: &Instance,
    proof: &InfeasibilityProof,
) -> PyResult<Py<PyDict>> {
    let dict = PyDict::new(py);
    match *proof {
        InfeasibilityProof::NoVehicles { customers } => {
            dict.set_item("kind", "no_vehicles")?;
            dict.set_item("customers", customers)?;
        }
        InfeasibilityProof::NotEnoughCustomers {
            customers,
            required_routes,
        } => {
            dict.set_item("kind", "not_enough_customers")?;
            dict.set_item("customers", customers)?;
            dict.set_item("required_routes", required_routes)?;
        }
        InfeasibilityProof::CustomerDemand {
            customer,
            demand,
            capacity,
        } => {
            dict.set_item("kind", "customer_demand")?;
            dict.set_item("customer", instance.user_ids(&[customer])[0])?;
            dict.set_item("demand", demand)?;
            dict.set_item("capacity", capacity)?;
        }
        InfeasibilityProof::TotalDemand {
            demand,
            fleet_capacity,
        } => {
            dict.set_item("kind", "total_demand")?;
            dict.set_item("demand", demand)?;
            dict.set_item("fleet_capacity", fleet_capacity)?;
        }
    }
    Ok(dict.unbind())
}

fn stats_dict<'py>(
    py: Python<'py>,
    stats: &SearchStats,
    selector: Option<Selector>,
) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("accepted_moves", stats.accepted_moves)?;
    dict.set_item("repairs", stats.repair_calls)?;
    dict.set_item("failed_repairs", stats.failed_repairs)?;
    dict.set_item("selector_calls", stats.selector_calls)?;
    dict.set_item("selector_fallbacks", stats.selector_fallbacks)?;
    dict.set_item("selector_seconds", seconds(stats.selector_time))?;
    if let Some(digest) = selector.and_then(candidate::digest) {
        dict.set_item("candidate_sha256", digest)?;
    }
    Ok(dict)
}

fn selector_failure(stats: &SearchStats) -> PyResult<()> {
    match &stats.selector_failure {
        Some(failure) => Err(SelectorContractError::new_err(format!(
            "selector contract failed: {}",
            failure.name()
        ))),
        None => Ok(()),
    }
}

fn solve_error(error: SolveError) -> PyErr {
    match error {
        SolveError::InvalidConfig | SolveError::UnsupportedCosts => value_error(error.to_string()),
        other => SolverError::new_err(other.to_string()),
    }
}

/// Everything `solve` needs after its arguments are validated.
struct Request {
    fleet: Option<Fleet>,
    engine: EngineConfig,
    restarts: usize,
    experiments: DispatchExperiments,
    previous: Option<Vec<Vec<i64>>>,
    parallel: Option<ParallelOptions>,
}

struct Plan {
    routes: Vec<Vec<i64>>,
    cost: Py<PyAny>,
    loads: Vec<i64>,
    vehicles: usize,
}

fn plan(
    py: Python<'_>,
    instance: &Instance,
    routes: &[Vec<usize>],
    cost: Cost,
    fleet: Fleet,
) -> PyResult<Plan> {
    let checked = instance.checked(routes, fleet)?;
    Ok(Plan {
        routes: instance.to_ids(routes),
        cost: cost_object(py, cost)?,
        loads: checked.loads,
        vehicles: checked.nonempty_routes,
    })
}

fn status_fields(
    py: Python<'_>,
    instance: &Instance,
    status: &DispatchStatus,
) -> PyResult<(&'static str, Option<Py<PyDict>>)> {
    Ok(match status {
        DispatchStatus::Feasible => ("feasible", None),
        DispatchStatus::NoFeasibleFound => ("no_feasible_found", None),
        DispatchStatus::ProvenInfeasible(proof) => {
            ("proven_infeasible", Some(proof_dict(py, instance, proof)?))
        }
    })
}

fn call_incumbent(
    callback: &Py<PyAny>,
    instance: &Instance,
    incumbent: &dispatch::Incumbent,
    elapsed: f64,
    worker: Option<(usize, u64, StartKind)>,
) -> PyResult<()> {
    Python::attach(|py| {
        let event = Incumbent {
            cost: cost_object(py, incumbent.cost)?,
            routes: instance.to_ids(&incumbent.solution.routes),
            iteration: incumbent.iteration,
            elapsed,
            worker_id: worker.map(|(id, _, _)| id),
            emission_index: worker.map(|(_, index, _)| index),
            start: worker.map(|(_, _, start)| start_name(start)),
        };
        callback.call1(py, (event,))?;
        Ok(())
    })
}

fn solve_flexible(py: Python<'_>, instance: &Instance, request: &Request) -> PyResult<SolveResult> {
    let model = &*instance.model;
    let entry = Instant::now();
    let outcome = py.detach(|| guarded(|| engine::solve(model, &request.engine)))?;
    let selector = request.engine.selector;
    let timings = PyDict::new(py);
    let empty = |status, timings: Bound<'_, PyDict>| SolveResult {
        status,
        routes: None,
        cost: None,
        loads: None,
        vehicles: 0,
        proof: None,
        warm_start: "none",
        projection: None,
        iterations: 0,
        best_iteration: None,
        restarts: 0,
        seed: request.engine.seed,
        selector: Some(selector_name(selector)),
        threads: 1,
        strategy: None,
        termination: None,
        winner: None,
        winning_start: None,
        stats: PyDict::new(py).unbind(),
        timings: timings.unbind(),
        workers: None,
    };
    let result = match outcome {
        Ok(result) => result,
        // Neither case found a start. The command-line tool reports the second as an error.
        Err(SolveError::DeadlineBeforeFeasible | SolveError::InitialRepairFailed) => {
            timings.set_item("setup", 0.0)?;
            timings.set_item("first_feasible", py.None())?;
            timings.set_item("search", seconds(entry.elapsed()))?;
            timings.set_item("end_to_end", seconds(entry.elapsed()))?;
            let mut result = empty("no_feasible_found", timings);
            result.stats = stats_dict(py, &SearchStats::default(), selector)?.unbind();
            return Ok(result);
        }
        Err(error) => return Err(solve_error(error)),
    };
    selector_failure(&result.stats)?;
    let objective = result.best.f;
    let claimed = if model.has_integer_costs() {
        if !objective.is_finite() || objective < 0.0 || objective.fract() != 0.0 {
            return Err(SolverError::new_err("invalid integer objective"));
        }
        Cost::Integer(objective as u128)
    } else {
        Cost::Floating(objective)
    };
    let report = checker::check_routes(
        model,
        &result.best.routes,
        instance.unlimited(),
        Some(claimed),
    )
    .map_err(|error| SolverError::new_err(format!("plan failed the independent check: {error}")))?;
    timings.set_item("setup", 0.0)?;
    timings.set_item(
        "first_feasible",
        result.stats.first_feasible_time.map(seconds),
    )?;
    timings.set_item("search", seconds(result.stats.search_time))?;
    timings.set_item("end_to_end", seconds(entry.elapsed()))?;
    let mut solved = empty("feasible", timings);
    solved.routes = Some(instance.to_ids(&result.best.routes));
    solved.cost = Some(cost_object(py, report.cost)?);
    solved.loads = Some(report.loads);
    solved.vehicles = report.nonempty_routes;
    solved.iterations = result.iterations;
    solved.best_iteration = Some(result.best_iteration);
    solved.stats = stats_dict(py, &result.stats, selector)?.unbind();
    Ok(solved)
}

fn solve_serial(
    py: Python<'_>,
    instance: &Instance,
    request: &Request,
    fleet: Fleet,
    callback: Option<&Py<PyAny>>,
) -> PyResult<SolveResult> {
    let model = &*instance.model;
    let config = DispatchConfig {
        engine: request.engine.clone(),
        fleet,
        max_restarts: request.restarts,
    };
    let previous = request.previous.as_deref();
    let entry = Instant::now();
    let mut callback_error: Option<PyErr> = None;
    let outcome = py.detach(|| {
        guarded(|| {
            dispatch::solve_dispatch_experimental(
                model,
                &config,
                previous,
                request.experiments,
                |incumbent| {
                    // After a failed callback, finish the search without further calls.
                    if callback_error.is_none() {
                        if let Some(callback) = callback {
                            let elapsed = seconds(entry.elapsed());
                            callback_error =
                                call_incumbent(callback, instance, incumbent, elapsed, None).err();
                        }
                    }
                },
            )
        })
    })?;
    if let Some(error) = callback_error {
        return Err(error);
    }
    let (outcome, _) = outcome.map_err(|error| match error {
        dispatch::DispatchError::Engine(error) => solve_error(error),
        other => SolverError::new_err(other.to_string()),
    })?;
    selector_failure(&outcome.stats)?;
    let selector = request.engine.selector;
    let (status, proof) = status_fields(py, instance, &outcome.status)?;
    let best = outcome
        .best
        .as_ref()
        .map(|best| plan(py, instance, &best.solution.routes, best.cost, fleet))
        .transpose()?;
    let timings = PyDict::new(py);
    timings.set_item("setup", seconds(outcome.timings.setup))?;
    timings.set_item(
        "first_feasible",
        outcome.timings.first_checked_feasible.map(seconds),
    )?;
    timings.set_item("search", seconds(outcome.timings.search))?;
    timings.set_item("end_to_end", seconds(outcome.timings.end_to_end))?;
    let projection = outcome
        .projected_start
        .as_ref()
        .map(|projected| Py::new(py, instance.projection(projected)))
        .transpose()?;
    let (routes, cost, loads, vehicles) = match best {
        Some(best) => (
            Some(best.routes),
            Some(best.cost),
            Some(best.loads),
            best.vehicles,
        ),
        None => (None, None, None, 0),
    };
    Ok(SolveResult {
        status,
        best_iteration: routes.as_ref().map(|_| outcome.stats.best_iteration),
        routes,
        cost,
        loads,
        vehicles,
        proof,
        warm_start: warm_name(outcome.warm_start),
        projection,
        iterations: outcome.stats.iterations,
        restarts: outcome.restarts,
        seed: request.engine.seed,
        selector: Some(selector_name(selector)),
        threads: 1,
        strategy: None,
        termination: None,
        winner: None,
        winning_start: None,
        stats: stats_dict(py, &outcome.stats, selector)?.unbind(),
        timings: timings.unbind(),
        workers: None,
    })
}

fn worker_dict<'py>(
    py: Python<'py>,
    worker: &WorkerSummary,
    profile: bool,
) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    let cost = |cost: Option<Cost>| cost.map(|cost| cost_object(py, cost)).transpose();
    dict.set_item("worker_id", worker.worker_id)?;
    dict.set_item("seed", worker.seed)?;
    dict.set_item("selector", selector_name(worker.selector))?;
    dict.set_item("warm_start", warm_name(worker.warm_start))?;
    dict.set_item("start", worker.start.map(start_name))?;
    dict.set_item("winning_start", worker.winning_start.map(start_name))?;
    dict.set_item("best_cost", cost(worker.best_cost)?)?;
    dict.set_item("best_iteration", worker.best_iteration)?;
    dict.set_item("first_cost", cost(worker.first_checked_cost)?)?;
    dict.set_item("first_feasible", worker.first_checked_at.map(seconds))?;
    dict.set_item("iterations", worker.stats.iterations)?;
    dict.set_item("restarts", worker.restarts)?;
    dict.set_item("construction_attempts", worker.construction_attempts)?;
    dict.set_item("accepted_moves", worker.stats.accepted_moves)?;
    dict.set_item("repairs", worker.stats.repair_calls)?;
    dict.set_item("failed_repairs", worker.stats.failed_repairs)?;
    dict.set_item("selector_calls", worker.stats.selector_calls)?;
    dict.set_item("selector_fallbacks", worker.stats.selector_fallbacks)?;
    dict.set_item("coalesced", worker.coalesced)?;
    if profile {
        let phases = PyDict::new(py);
        phases.set_item("construction", seconds(worker.construction_time))?;
        phases.set_item("initial_repair", seconds(worker.repair_time))?;
        phases.set_item("check", seconds(worker.check_time))?;
        phases.set_item(
            "initial_local_search",
            seconds(worker.profile.initial_local_time),
        )?;
        phases.set_item("local_search", seconds(worker.profile.local_time))?;
        phases.set_item("repair", seconds(worker.profile.repair_time))?;
        phases.set_item("selector", seconds(worker.profile.selector_time))?;
        phases.set_item("completed_iterations", worker.profile.completed_iterations)?;
        phases.set_item(
            "max_stagnant_iterations",
            worker.profile.max_stagnant_iterations,
        )?;
        phases.set_item("imports", worker.profile.imports)?;
        phases.set_item("improving_imports", worker.profile.improving_imports)?;
        dict.set_item("profile", phases)?;
    }
    Ok(dict)
}

fn merged_stats(result: &ParallelResult) -> SearchStats {
    let mut total = SearchStats::default();
    for worker in &result.workers {
        total.iterations += worker.stats.iterations;
        total.accepted_moves += worker.stats.accepted_moves;
        total.repair_calls += worker.stats.repair_calls;
        total.failed_repairs += worker.stats.failed_repairs;
        total.selector_calls += worker.stats.selector_calls;
        total.selector_fallbacks += worker.stats.selector_fallbacks;
        total.selector_time += worker.stats.selector_time;
    }
    total
}

fn solve_parallel(
    py: Python<'_>,
    instance: &Instance,
    request: &Request,
    fleet: Fleet,
    options: &ParallelOptions,
    callback: Option<&Py<PyAny>>,
) -> PyResult<SolveResult> {
    let model = &*instance.model;
    let config = DispatchConfig {
        engine: request.engine.clone(),
        fleet,
        max_restarts: request.restarts,
    };
    let previous = request.previous.as_deref();
    let entry = Instant::now();
    let mut callback_error: Option<PyErr> = None;
    let outcome = py.detach(|| {
        guarded(|| {
            parallel::solve_dispatch_parallel_experimental(
                model,
                &config,
                previous,
                options,
                request.experiments,
                |event| {
                    let elapsed = seconds(event.dispatched_at.unwrap_or_else(|| entry.elapsed()));
                    let reported = match callback {
                        Some(callback) => call_incumbent(
                            callback,
                            instance,
                            &event.incumbent,
                            elapsed,
                            Some((event.worker_id, event.emission_index, event.start)),
                        ),
                        None => Ok(()),
                    }
                    // A pending Ctrl-C stops the eight workers at the next incumbent.
                    .and_then(|()| Python::attach(|py| py.check_signals()));
                    reported.map_err(|error| {
                        callback_error = Some(error);
                        io::Error::other("incumbent callback failed")
                    })
                },
            )
        })
    })?;
    let outcome = match outcome {
        Ok((outcome, _)) => outcome,
        Err(error) => {
            return Err(match (error, callback_error) {
                (ParallelError::Sink(_), Some(error)) => error,
                (ParallelError::Selector { worker_id, source }, _) => {
                    SelectorContractError::new_err(format!(
                        "worker {worker_id} selector contract failed: {}",
                        source.name()
                    ))
                }
                (ParallelError::InvalidOptions(message), _) => value_error(message),
                (ParallelError::Setup(error), _) => solve_error(error),
                (other, _) => SolverError::new_err(other.to_string()),
            })
        }
    };
    let (status, proof) = status_fields(py, instance, &outcome.status)?;
    let best = outcome
        .best
        .as_ref()
        .map(|best| {
            plan(
                py,
                instance,
                &best.incumbent.solution.routes,
                best.incumbent.cost,
                fleet,
            )
        })
        .transpose()?;
    let timing = &outcome.timings;
    let timings = PyDict::new(py);
    timings.set_item("setup", seconds(timing.setup))?;
    timings.set_item("first_feasible", timing.first_checked_feasible.map(seconds))?;
    timings.set_item("search", seconds(timing.search))?;
    timings.set_item("end_to_end", seconds(timing.end_to_end))?;
    timings.set_item("shutdown_overrun", seconds(timing.shutdown_overrun))?;
    timings.set_item("publication", seconds(timing.publication))?;
    timings.set_item("waiting", seconds(timing.waiting))?;
    timings.set_item("first_dispatched", timing.first_dispatched.map(seconds))?;
    timings.set_item("last_dispatched", timing.last_dispatched.map(seconds))?;
    timings.set_item(
        "max_notification_delay",
        seconds(timing.max_notification_delay),
    )?;
    let workers = PyList::empty(py);
    for worker in &outcome.workers {
        workers.append(worker_dict(py, worker, options.profile)?)?;
    }
    let projection = outcome
        .projected_start
        .as_ref()
        .map(|projected| Py::new(py, instance.projection(projected)))
        .transpose()?;
    let portfolio = outcome
        .workers
        .iter()
        .any(|worker| worker.selector != outcome.workers[0].selector);
    let selector = (!portfolio).then(|| selector_name(outcome.workers[0].selector));
    let winner = outcome.best.as_ref();
    let (routes, cost, loads, vehicles) = match best {
        Some(best) => (
            Some(best.routes),
            Some(best.cost),
            Some(best.loads),
            best.vehicles,
        ),
        None => (None, None, None, 0),
    };
    Ok(SolveResult {
        status,
        routes,
        cost,
        loads,
        vehicles,
        proof,
        warm_start: warm_name(outcome.warm_start),
        projection,
        iterations: outcome.total_iterations(),
        best_iteration: winner.map(|best| best.incumbent.iteration),
        restarts: outcome.workers.iter().map(|worker| worker.restarts).sum(),
        seed: request.engine.seed,
        selector,
        threads: WORKER_COUNT,
        strategy: Some(strategy_name(options.strategy)),
        termination: Some(match outcome.termination {
            ParallelTermination::Completed => "completed",
            ParallelTermination::Deadline => "deadline",
            ParallelTermination::ProvenInfeasible => "proven_infeasible",
        }),
        winner: winner.map(|best| best.worker_id),
        winning_start: winner.map(|best| start_name(best.start)),
        stats: stats_dict(py, &merged_stats(&outcome), None)?.unbind(),
        timings: timings.unbind(),
        workers: Some(workers.unbind()),
    })
}

/// Solve an instance and return the best checked plan.
///
/// Give `max_routes` or `exact_routes` for a fixed fleet. Without either, the search
/// uses the flexible AILS-II fleet. The budget is `iterations` (default 1000) or
/// `time_limit` in seconds. `threads` is 1 or 8.
/// `packing_fallback=True` tries bounded capacity packing after ordinary starts
/// are exhausted for a fixed fleet, with one thread or the independent strategy.
///
/// Returns a `SolveResult`. Not finding a plan is a status, not an exception. Raises
/// `ValueError` for invalid arguments, `SelectorContractError` if a compiled selector
/// fails its contract, and `SolverError` for internal failures. The interpreter lock is
/// released while the search runs. See the Python API reference for all arguments.
#[pyfunction]
#[pyo3(signature = (
    instance, *, max_routes=None, exact_routes=None, selector=None, selector_params=None,
    seed=0, iterations=None, time_limit=None, restarts=None, packing_fallback=false,
    previous=None, threads=1,
    strategy=None, cooperation_base=None, portfolio_rotation=None, profile=false,
    on_incumbent=None
))]
#[allow(clippy::too_many_arguments)]
fn solve(
    py: Python<'_>,
    instance: &Bound<'_, Instance>,
    max_routes: Option<usize>,
    exact_routes: Option<usize>,
    selector: Option<&str>,
    selector_params: Option<&Bound<'_, PyDict>>,
    seed: u64,
    iterations: Option<u64>,
    time_limit: Option<f64>,
    restarts: Option<usize>,
    packing_fallback: bool,
    previous: Option<&Bound<'_, PyAny>>,
    threads: usize,
    strategy: Option<&str>,
    cooperation_base: Option<&str>,
    portfolio_rotation: Option<usize>,
    profile: bool,
    on_incumbent: Option<Py<PyAny>>,
) -> PyResult<SolveResult> {
    let instance = instance.get();
    let fleet = fleet_arg(max_routes, exact_routes)?;
    let budget = match (iterations, time_limit) {
        (Some(_), Some(_)) => return Err(value_error("pass iterations or time_limit, not both")),
        (Some(iterations), None) => Budget::Iterations(iterations),
        (None, Some(limit)) => Budget::Time(Duration::try_from_secs_f64(limit).map_err(|_| {
            value_error("time_limit must be a finite, nonnegative number of seconds")
        })?),
        (None, None) => Budget::Iterations(DEFAULT_ITERATIONS),
    };
    if let Some(callback) = &on_incumbent {
        if !callback.bind(py).is_callable() {
            return Err(PyTypeError::new_err("on_incumbent must be callable"));
        }
    }
    if fleet.is_none() && (previous.is_some() || restarts.is_some() || on_incumbent.is_some()) {
        return Err(value_error(
            "previous, restarts and on_incumbent require max_routes or exact_routes",
        ));
    }
    if packing_fallback && fleet.is_none() {
        return Err(value_error(
            "packing_fallback requires max_routes or exact_routes",
        ));
    }
    let mut chosen = selector.map(selector_arg).transpose()?;
    let parallel = match threads {
        1 => {
            if strategy.is_some()
                || cooperation_base.is_some()
                || portfolio_rotation.is_some()
                || profile
            {
                return Err(value_error(
                    "strategy, cooperation_base, portfolio_rotation and profile require threads=8",
                ));
            }
            None
        }
        WORKER_COUNT => {
            if fleet.is_none() {
                return Err(value_error("threads=8 requires max_routes or exact_routes"));
            }
            let strategy = strategy.map(strategy_arg).transpose()?.unwrap_or_default();
            if packing_fallback && strategy != ParallelStrategy::Independent {
                return Err(value_error(
                    "packing_fallback requires strategy='independent' with threads=8",
                ));
            }
            let cooperative = strategy == ParallelStrategy::Cooperative;
            let base = match cooperation_base.map(strategy_arg).transpose()? {
                Some(_) if !cooperative => {
                    return Err(value_error(
                        "cooperation_base requires strategy='cooperative'",
                    ));
                }
                Some(ParallelStrategy::Cooperative) => {
                    return Err(value_error(
                        "cooperation_base must be independent, diverse, portfolio or portfolio-alternate",
                    ))
                }
                Some(base) => base,
                None => ParallelStrategy::default(),
            };
            if cooperative && !matches!(budget, Budget::Time(_)) {
                return Err(value_error("the cooperative strategy requires time_limit"));
            }
            let effective = if cooperative { base } else { strategy };
            let portfolio = matches!(
                effective,
                ParallelStrategy::Portfolio | ParallelStrategy::PortfolioAlternate
            );
            if portfolio_rotation.is_some_and(|rotation| !portfolio || rotation > 6) {
                return Err(value_error(
                    "portfolio_rotation requires a portfolio and a value from 0 through 6",
                ));
            }
            if portfolio && (selector.is_some() || selector_params.is_some()) {
                return Err(value_error(
                    "the portfolio sets its own selectors and parameters",
                ));
            }
            if !portfolio && selector.is_none() {
                chosen = Some(Some(Selector::En));
            }
            Some(ParallelOptions {
                strategy,
                started_at: None,
                profile,
                cooperation_base: base,
                portfolio_rotation: portfolio_rotation.unwrap_or(0),
            })
        }
        _ => return Err(value_error("threads must be 1 or 8")),
    };
    let chosen = chosen.flatten();
    let selector_parameters = selector_params
        .map(|params| {
            let base = chosen.ok_or_else(|| {
                value_error("selector_params requires a published selector: seed, pfd, ddd or en")
            })?;
            let assignments = params
                .iter()
                .map(|(name, value)| {
                    Ok((
                        name.extract::<String>()?,
                        value.extract::<f64>()?.to_string(),
                    ))
                })
                .collect::<PyResult<Vec<_>>>()?;
            SelectorParameters::parse(
                base.name(),
                assignments
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str())),
            )
            .map_err(value_error)
        })
        .transpose()?;
    let request = Request {
        fleet,
        engine: EngineConfig {
            seed,
            budget,
            selector: chosen,
            selector_parameters,
            ..EngineConfig::default()
        },
        restarts: restarts.unwrap_or(DEFAULT_RESTARTS),
        experiments: DispatchExperiments {
            packing_fallback,
            ..DispatchExperiments::default()
        },
        previous: previous
            .map(|previous| routes_arg(previous, "previous"))
            .transpose()?
            .map(|previous| instance.to_model_ids(&previous)),
        parallel,
    };
    match (request.fleet, &request.parallel) {
        (None, _) => solve_flexible(py, instance, &request),
        (Some(fleet), None) => solve_serial(py, instance, &request, fleet, on_incumbent.as_ref()),
        (Some(fleet), Some(options)) => solve_parallel(
            py,
            instance,
            &request,
            fleet,
            options,
            on_incumbent.as_ref(),
        ),
    }
}

/// Check a plan independently of the solver.
///
/// Recomputes coverage, loads, fleet use and cost. `routes` holds one list of customer
/// IDs per vehicle, without the depot; an empty list is an idle vehicle. With `cost`,
/// the claimed cost must match the recomputed one. Returns a `CheckResult` and raises
/// `RouteError` if the plan is invalid.
#[pyfunction]
#[pyo3(signature = (instance, routes, *, max_routes=None, exact_routes=None, cost=None))]
fn check(
    py: Python<'_>,
    instance: &Bound<'_, Instance>,
    routes: &Bound<'_, PyAny>,
    max_routes: Option<usize>,
    exact_routes: Option<usize>,
    cost: Option<&Bound<'_, PyAny>>,
) -> PyResult<CheckResult> {
    let instance = instance.get();
    let fleet = fleet_arg(max_routes, exact_routes)?.unwrap_or(instance.unlimited());
    let routes = instance.to_nodes(&routes_arg(routes, "routes")?)?;
    let claimed = cost
        .map(|cost| {
            if instance.model.has_integer_costs() {
                if cost.is_instance_of::<PyBool>() || !cost.is_instance_of::<PyInt>() {
                    return Err(PyTypeError::new_err(
                        "cost must be an integer for an instance with integer costs",
                    ));
                }
                cost.extract::<u128>().map(Cost::Integer)
            } else {
                cost.extract::<f64>().map(Cost::Floating)
            }
        })
        .transpose()?;
    let report = guarded(|| checker::check_routes(&instance.model, &routes, fleet, claimed))?
        .map_err(|error| instance.check_error(error))?;
    Ok(CheckResult {
        cost: cost_object(py, report.cost)?,
        loads: report.loads,
        vehicles: report.nonempty_routes,
    })
}

/// Exact optimum by enumeration, for instances with at most eight customers.
///
/// Returns `(cost, routes)`, or `None` if no plan satisfies the fleet limit. Without a
/// fleet argument any number of routes is allowed. Raises `ValueError` for more than
/// eight customers.
#[pyfunction]
#[pyo3(signature = (instance, *, max_routes=None, exact_routes=None))]
fn exact_optimum(
    py: Python<'_>,
    instance: &Bound<'_, Instance>,
    max_routes: Option<usize>,
    exact_routes: Option<usize>,
) -> PyResult<Option<CostAndRoutes>> {
    let instance = instance.get();
    let fleet = fleet_arg(max_routes, exact_routes)?.unwrap_or(instance.unlimited());
    let model = &*instance.model;
    let outcome = py
        .detach(|| guarded(|| checker::exhaustive_optimum(model, fleet)))?
        .map_err(|error| match error {
            CheckError::OracleSize { .. } => value_error(error.to_string()),
            other => SolverError::new_err(other.to_string()),
        })?;
    outcome
        .map(|best| Ok((cost_object(py, best.cost)?, instance.to_ids(&best.routes))))
        .transpose()
}

/// Project a previous plan onto an instance without solving.
///
/// Customers that are not part of the instance are dropped, and customers that the plan
/// does not contain are listed as unassigned. Raises `RouteError` if the plan repeats a
/// customer or contains the depot.
#[pyfunction]
fn project_previous(
    instance: &Bound<'_, Instance>,
    previous: &Bound<'_, PyAny>,
) -> PyResult<Projection> {
    let instance = instance.get();
    let user = routes_arg(previous, "previous")?;
    let previous = instance.to_model_ids(&user);
    match dispatch::project_previous(&instance.model, &previous) {
        Ok(projected) => Ok(instance.projection(&projected)),
        Err(dispatch::ProjectionError::DepotInRoute(_)) => Err(RouteError::new_err(format!(
            "previous plan contains depot {} in a route",
            instance.ids[0]
        ))),
        Err(dispatch::ProjectionError::DuplicateCustomer(_)) => {
            let mut seen = BTreeSet::new();
            let repeated = user
                .iter()
                .flatten()
                .find(|&&id| !seen.insert(id))
                .copied()
                .unwrap_or_default();
            Err(RouteError::new_err(format!(
                "previous plan repeats customer {repeated}"
            )))
        }
    }
}

fn route_text(routes: &[Vec<i64>], cost: &Bound<'_, PyAny>) -> PyResult<String> {
    let cost = if cost.is_instance_of::<PyBool>() {
        return Err(PyTypeError::new_err("cost must be an int or a float"));
    } else if cost.is_instance_of::<PyInt>() {
        cost.extract::<u128>()?.to_string()
    } else if cost.is_instance_of::<PyFloat>() {
        let value = cost.extract::<f64>()?;
        if !value.is_finite() || value < 0.0 {
            return Err(value_error("cost must be finite and nonnegative"));
        }
        value.to_string()
    } else {
        return Err(PyTypeError::new_err("cost must be an int or a float"));
    };
    let mut text = String::new();
    writeln!(text, "{ROUTE_HEADER}").unwrap();
    for (vehicle, route) in routes.iter().enumerate() {
        write!(text, "route {}", vehicle + 1).unwrap();
        for id in route {
            write!(text, " {id}").unwrap();
        }
        writeln!(text).unwrap();
    }
    writeln!(text, "cost {cost}").unwrap();
    Ok(text)
}

/// Format a plan as route-file text, in the format of the command-line tool.
///
/// An integer cost is written as an integer. A float is written in its shortest form
/// that reads back to the same value.
#[pyfunction]
fn format_routes(routes: &Bound<'_, PyAny>, cost: &Bound<'_, PyAny>) -> PyResult<String> {
    route_text(&routes_arg(routes, "routes")?, cost)
}

/// Parse route-file text and return `(routes, cost)`.
///
/// The cost is an `int` if it is written as an integer and a `float` otherwise.
/// Vehicle labels must be unique; routes are returned in file order. Raises
/// `RouteError` for malformed text.
#[pyfunction]
fn parse_routes(py: Python<'_>, text: &str) -> PyResult<(Vec<Vec<i64>>, Py<PyAny>)> {
    let error = |message: String| RouteError::new_err(message);
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    if lines.next() != Some(ROUTE_HEADER) {
        return Err(error(format!("expected the header '{ROUTE_HEADER}'")));
    }
    let mut routes = Vec::new();
    let mut vehicles = BTreeSet::new();
    let mut cost = None;
    for line in lines {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("route") => {
                let label: usize = words
                    .next()
                    .and_then(|word| word.parse().ok())
                    .ok_or_else(|| error(format!("missing or invalid vehicle ID in '{line}'")))?;
                if !vehicles.insert(label) {
                    return Err(error(format!("multiple trips for vehicle {label}")));
                }
                routes.push(
                    words
                        .map(|word| {
                            word.parse::<i64>()
                                .map_err(|_| error(format!("invalid customer ID {word}")))
                        })
                        .collect::<PyResult<Vec<_>>>()?,
                );
            }
            Some("cost") if cost.is_none() => {
                let value = words
                    .next()
                    .ok_or_else(|| error("missing cost value".to_owned()))?;
                if words.next().is_some() {
                    return Err(error("extra tokens after cost".to_owned()));
                }
                cost = Some(if let Ok(integer) = value.parse::<u128>() {
                    cost_object(py, Cost::Integer(integer))?
                } else {
                    match value.parse::<f64>() {
                        Ok(float) if float.is_finite() => cost_object(py, Cost::Floating(float))?,
                        _ => return Err(error(format!("invalid cost {value}"))),
                    }
                });
            }
            _ => return Err(error(format!("unexpected line '{line}'"))),
        }
    }
    Ok((
        routes,
        cost.ok_or_else(|| error("missing cost line".to_owned()))?,
    ))
}

/// Read a route file and return `(routes, cost)`. See `parse_routes`.
#[pyfunction]
fn read_routes(py: Python<'_>, path: PathBuf) -> PyResult<(Vec<Vec<i64>>, Py<PyAny>)> {
    parse_routes(py, &std::fs::read_to_string(path)?)
}

/// Write a plan to a new route file. See `format_routes`.
///
/// Raises `FileExistsError` if the file exists, so that an earlier result is never
/// overwritten.
#[pyfunction]
fn write_routes(path: PathBuf, routes: &Bound<'_, PyAny>, cost: &Bound<'_, PyAny>) -> PyResult<()> {
    use std::io::Write as _;
    let text = route_text(&routes_arg(routes, "routes")?, cost)?;
    let mut file = std::fs::File::create_new(path)?;
    file.write_all(text.as_bytes())?;
    Ok(file.flush()?)
}

/// Names of the removal rules available in this build, starting with `"baseline"`.
#[pyfunction]
fn selectors() -> Vec<&'static str> {
    let mut names = vec!["baseline"];
    names.extend(
        [
            Selector::Seed,
            Selector::Pfd,
            Selector::Ddd,
            Selector::En,
            Selector::Designed,
            Selector::Tuned,
        ]
        .into_iter()
        .filter(|selector| selector.is_available())
        .map(Selector::name),
    );
    names
}

/// The eight worker seeds that an eight-thread solve derives from `seed`.
///
/// Worker 0 uses `seed` itself. Solving with one thread and one of these seeds
/// reproduces that worker of an `independent` solve with an iteration budget.
#[pyfunction]
fn worker_seeds(seed: u64) -> Vec<u64> {
    parallel::worker_seeds(seed).to_vec()
}

/// Identity of a compiled candidate selector, `"designed"` or `"tuned"`.
///
/// Returns a dict with `kind`, `sha256` and, for `tuned`, the published selector it
/// is based on as `base`. Without a name, describes the default candidate.
#[pyfunction]
#[pyo3(signature = (name=None))]
fn candidate_info(py: Python<'_>, name: Option<&str>) -> PyResult<Py<PyDict>> {
    let selector = candidate_arg(name)?;
    let dict = PyDict::new(py);
    dict.set_item("kind", selector.name())?;
    dict.set_item("sha256", candidate::digest(selector))?;
    dict.set_item(
        "base",
        (selector == Selector::Tuned)
            .then(candidate::tuned_base)
            .flatten(),
    )?;
    Ok(dict.unbind())
}

/// Generated Rust source of a compiled candidate selector.
#[pyfunction]
#[pyo3(signature = (name=None))]
fn candidate_source(name: Option<&str>) -> PyResult<&'static str> {
    let selector = candidate_arg(name)?;
    candidate::rust_source(selector)
        .ok_or_else(|| value_error(format!("no {selector} candidate source in this build")))
}

/// Run the contract checks of a compiled candidate selector.
///
/// Returns the number of verified cases and raises `SelectorContractError` on a failure.
#[pyfunction]
#[pyo3(signature = (name=None))]
fn candidate_check(py: Python<'_>, name: Option<&str>) -> PyResult<usize> {
    let selector = candidate_arg(name)?;
    py.detach(|| guarded(|| candidate::qualify(selector)))?
        .map_err(|failure| {
            SelectorContractError::new_err(format!("selector contract failed: {}", failure.name()))
        })
}

/// Describe this build: version, solver options and compiled features.
#[pyfunction]
fn build_info(py: Python<'_>) -> PyResult<Py<PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("version", env!("CARGO_PKG_VERSION"))?;
    dict.set_item("repair_candidate", cfg!(feature = "repair-candidate"))?;
    dict.set_item("threads", (1, WORKER_COUNT))?;
    dict.set_item("selectors", selectors())?;
    dict.set_item("seed_schedule_version", SEED_SCHEDULE_VERSION)?;
    dict.set_item("default_iterations", DEFAULT_ITERATIONS)?;
    dict.set_item("default_restarts", DEFAULT_RESTARTS)?;
    dict.set_item("oracle_customer_limit", 8)?;
    Ok(dict.unbind())
}

/// Native part of the `vrp_craft` package. Import `vrp_craft` instead.
#[pymodule]
mod _native {
    use pyo3::prelude::*;

    #[pymodule_export]
    use super::rich::{rich_check, rich_solve, RichNetwork};

    #[pymodule_export]
    use super::vrpddp::price_vrpddp;

    #[pymodule_export]
    use super::darp::{evaluate_darp, solve_darp};

    #[pymodule_export]
    use super::vrpddp::{solve_vrpddp, solve_vrpddp_traced};

    #[pymodule_export]
    use super::{
        build_info, candidate_check, candidate_info, candidate_source, check, exact_optimum,
        format_routes, parse_routes, project_previous, read_routes, selectors, solve, worker_seeds,
        write_routes, CheckResult, Incumbent, Instance, InstanceError, Projection, RouteError,
        SelectorContractError, SolveResult, SolverError,
    };

    #[pymodule_init]
    fn init(module: &Bound<'_, PyModule>) -> PyResult<()> {
        module.add("__version__", env!("CARGO_PKG_VERSION"))?;
        module.add("WORKER_COUNT", super::WORKER_COUNT)
    }
}
