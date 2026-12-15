//! Conversion between the Python dataclasses and the independent rich routing API.

use super::*;
use ails_rust::rich as model;
use pyo3::conversion::FromPyObjectOwned;

/// Use PyO3's numeric conversions while rejecting bool, a subclass of Python int.
struct Number<T>(T);

impl<'py, T: FromPyObjectOwned<'py>> FromPyObject<'_, 'py> for Number<T> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        if obj.is_instance_of::<PyBool>() {
            return Err(PyTypeError::new_err("expected a number, got bool"));
        }
        obj.extract::<T>().map(Self).map_err(Into::into)
    }
}

fn extract_input<'py, T: FromPyObjectOwned<'py>>(
    input: &Bound<'py, PyAny>,
    name: &str,
) -> PyResult<T> {
    input.extract().map_err(|error| {
        let error = Into::<PyErr>::into(error);
        value_error(format!("{name}: {}", error.value(input.py())))
    })
}

fn field<'py, T: FromPyObjectOwned<'py>>(obj: &Bound<'py, PyAny>, name: &str) -> PyResult<T> {
    extract_input(&obj.getattr(name)?, name)
}

fn number<'py, T: FromPyObjectOwned<'py>>(obj: &Bound<'py, PyAny>, name: &str) -> PyResult<T> {
    let Number(value) = field(obj, name)?;
    Ok(value)
}

fn matrix(rows: Vec<Vec<Number<i64>>>) -> Vec<Vec<i64>> {
    rows.into_iter()
        .map(|row| row.into_iter().map(|Number(value)| value).collect())
        .collect()
}

struct Input<T>(T);

impl FromPyObject<'_, '_> for Input<model::Mode> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        Ok(Self(model::Mode {
            entry: number(&obj, "entry")?,
            exit: number(&obj, "exit")?,
            cost: number(&obj, "cost")?,
            duration: number(&obj, "duration")?,
        }))
    }
}

impl FromPyObject<'_, '_> for Input<model::Task> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        let modes: Vec<Input<model::Mode>> = field(&obj, "modes")?;
        let eligible: Vec<Number<usize>> = field(&obj, "eligible")?;
        Ok(Self(model::Task {
            modes: modes.into_iter().map(|Input(mode)| mode).collect(),
            demand: number(&obj, "demand")?,
            open: number(&obj, "open")?,
            close: number(&obj, "close")?,
            eligible: eligible
                .into_iter()
                .map(|Number(vehicle)| vehicle)
                .collect(),
        }))
    }
}

impl FromPyObject<'_, '_> for Input<model::Vehicle> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        Ok(Self(model::Vehicle {
            depot: number(&obj, "depot")?,
            capacity: number(&obj, "capacity")?,
            fixed: number(&obj, "fixed")?,
            rate: number(&obj, "rate")?,
            start: number(&obj, "start")?,
            end: number(&obj, "end")?,
        }))
    }
}

#[derive(FromPyObject)]
enum UncertaintyArg {
    Budgeted {
        gamma: Number<usize>,
        deviations: Vec<Number<i64>>,
    },
    Scenarios {
        loads: Vec<Vec<Number<i64>>>,
    },
}

impl FromPyObject<'_, '_> for Input<model::Problem> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        let tasks: Vec<Input<model::Task>> = field(&obj, "tasks")?;
        let vehicles: Vec<Input<model::Vehicle>> = field(&obj, "vehicles")?;
        let uncertainty = match field(&obj, "uncertainty")? {
            None => model::Uncertainty::Nominal,
            Some(UncertaintyArg::Budgeted { gamma, deviations }) => model::Uncertainty::Budgeted {
                gamma: gamma.0,
                deviations: deviations.into_iter().map(|Number(value)| value).collect(),
            },
            Some(UncertaintyArg::Scenarios { loads }) => {
                model::Uncertainty::Scenarios(matrix(loads))
            }
        };
        Ok(Self(model::Problem {
            cost: matrix(field(&obj, "cost")?),
            time: matrix(field(&obj, "time")?),
            tasks: tasks.into_iter().map(|Input(task)| task).collect(),
            vehicles: vehicles.into_iter().map(|Input(vehicle)| vehicle).collect(),
            uncertainty,
        }))
    }
}

impl FromPyObject<'_, '_> for Input<model::Visit> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        Ok(Self(model::Visit {
            task: number(&obj, "task")?,
            mode: number(&obj, "mode")?,
        }))
    }
}

fn plan_arg(input: &Bound<'_, PyAny>, name: &str) -> PyResult<model::Plan> {
    let routes: Vec<Vec<Input<model::Visit>>> = extract_input(input, name)?;
    Ok(routes
        .into_iter()
        .map(|route| route.into_iter().map(|Input(visit)| visit).collect())
        .collect())
}

type StopRecord = (i64, i64, i64);
type RouteRecord = (i64, i64, i64, i64, Vec<StopRecord>);
type AuditRecord = (i64, Vec<RouteRecord>);
type PlanRecord = Vec<Vec<(usize, usize)>>;
type OutcomeRecord = (
    Option<PlanRecord>,
    Option<i64>,
    u64,
    u64,
    &'static str,
    &'static str,
);

#[pyfunction]
pub fn rich_check(
    py: Python<'_>,
    problem: &Bound<'_, PyAny>,
    plan: &Bound<'_, PyAny>,
) -> PyResult<AuditRecord> {
    let Input(problem) = extract_input(problem, "problem")?;
    let plan = plan_arg(plan, "plan")?;
    let audit = py
        .detach(|| guarded(|| model::check(&problem, &plan)))?
        .map_err(value_error)?;
    Ok((
        audit.cost,
        audit
            .routes
            .into_iter()
            .map(|route| {
                (
                    route.cost,
                    route.nominal,
                    route.load,
                    route.finish,
                    route
                        .stops
                        .into_iter()
                        .map(|stop| (stop.arrival, stop.start, stop.departure))
                        .collect(),
                )
            })
            .collect(),
    ))
}

#[pyfunction]
#[pyo3(signature = (problem, seed, max_work, time_limit, exact, warm, until_limit))]
#[allow(clippy::too_many_arguments)]
pub fn rich_solve(
    py: Python<'_>,
    problem: &Bound<'_, PyAny>,
    seed: &Bound<'_, PyAny>,
    max_work: &Bound<'_, PyAny>,
    time_limit: Option<&Bound<'_, PyAny>>,
    exact: &Bound<'_, PyAny>,
    warm: Option<&Bound<'_, PyAny>>,
    until_limit: &Bound<'_, PyAny>,
) -> PyResult<OutcomeRecord> {
    let Input(problem) = extract_input(problem, "problem")?;
    let Number(seed) = extract_input(seed, "seed")?;
    let Number(max_work) = extract_input(max_work, "max_work")?;
    let time_limit = time_limit
        .map(|value| {
            let Number(seconds) = extract_input(value, "time_limit")?;
            Duration::try_from_secs_f64(seconds)
                .map_err(|_| value_error("time_limit must be a finite, nonnegative duration"))
        })
        .transpose()?;
    let exact = extract_input(exact, "exact")?;
    let warm = warm.map(|plan| plan_arg(plan, "warm")).transpose()?;
    let until_limit = extract_input(until_limit, "until_limit")?;
    let options = model::Options {
        seed,
        max_work,
        time_limit,
        exact,
        until_limit,
    };
    let outcome = py
        .detach(|| guarded(|| model::solve(&problem, &options, warm.as_deref())))?
        .map_err(value_error)?;
    let plan = outcome.plan.map(|plan| {
        plan.into_iter()
            .map(|route| {
                route
                    .into_iter()
                    .map(|visit| (visit.task, visit.mode))
                    .collect()
            })
            .collect()
    });
    Ok((
        plan,
        outcome.cost,
        outcome.work,
        outcome.improvements,
        outcome.status,
        outcome.stop,
    ))
}

impl FromPyObject<'_, '_> for Input<model::Edge> {
    type Error = PyErr;

    fn extract(obj: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        Ok(Self(model::Edge {
            from: number(&obj, "source")?,
            to: number(&obj, "target")?,
            length: number(&obj, "length")?,
            both: field(&obj, "both")?,
        }))
    }
}

#[pyclass(frozen, module = "vrp_craft._native")]
pub struct RichNetwork {
    network: model::Network,
}

#[pymethods]
impl RichNetwork {
    #[new]
    fn new(
        py: Python<'_>,
        vertices: &Bound<'_, PyAny>,
        edges: &Bound<'_, PyAny>,
    ) -> PyResult<Self> {
        let Number(vertices) = extract_input(vertices, "vertices")?;
        let edges: Vec<Input<model::Edge>> = extract_input(edges, "edges")?;
        let edges = edges.into_iter().map(|Input(edge)| edge).collect();
        let network = py
            .detach(|| guarded(|| model::Network::new(vertices, edges)))?
            .map_err(value_error)?;
        Ok(Self { network })
    }

    #[getter]
    fn matrix(&self) -> Vec<Vec<i64>> {
        self.network.matrix().to_vec()
    }

    fn modes(
        &self,
        edge: &Bound<'_, PyAny>,
        cost: &Bound<'_, PyAny>,
        duration: &Bound<'_, PyAny>,
    ) -> PyResult<Vec<(usize, usize, i64, i64)>> {
        let Number(edge) = extract_input(edge, "edge")?;
        let Number(cost) = extract_input(cost, "cost")?;
        let Number(duration) = extract_input(duration, "duration")?;
        Ok(self
            .network
            .modes(edge, cost, duration)
            .map_err(value_error)?
            .into_iter()
            .map(|mode| (mode.entry, mode.exit, mode.cost, mode.duration))
            .collect())
    }

    fn path(
        &self,
        source: &Bound<'_, PyAny>,
        target: &Bound<'_, PyAny>,
    ) -> PyResult<Vec<(usize, usize, usize)>> {
        let Number(source) = extract_input(source, "source")?;
        let Number(target) = extract_input(target, "target")?;
        self.network.path(source, target).map_err(value_error)
    }

    fn expand(
        &self,
        py: Python<'_>,
        problem: &Bound<'_, PyAny>,
        plan: &Bound<'_, PyAny>,
        required: &Bound<'_, PyAny>,
    ) -> PyResult<Vec<Vec<model::Traversal>>> {
        let Input(problem) = extract_input(problem, "problem")?;
        let plan = plan_arg(plan, "plan")?;
        let required: Vec<Option<Number<usize>>> = extract_input(required, "required")?;
        let required: Vec<_> = required
            .into_iter()
            .map(|edge| edge.map(|edge| edge.0))
            .collect();
        py.detach(|| guarded(|| self.network.expand(&problem, &plan, &required)))?
            .map_err(value_error)
    }
}
