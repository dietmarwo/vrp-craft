# Python API

For time windows, heterogeneous vehicles, required arcs and robust delivery capacity, see the [rich routing API](rich.md).

For divisible delivery and pickup routing, see the [VRPDDP API and examples](vrpddp.md). Use `python -m pip install .` in the patched checkout. This development checkout uses the local identifier `vrp-craft@v0.4.0-alpha.1` pending release. The v0.2.0 installation below is for the existing CVRP API.

## CVRP

The `vrp_craft` package calls the Rust solver in-process through [PyO3](https://pyo3.rs). It covers everything the `ails-rust` command-line tool does: solving with a flexible or fixed fleet, warm starts, deadlines, eight threads, the independent checker, the exact oracle and the route file format.

At equal seeds and iteration budgets, `solve` returns exactly the plan that the command-line tool writes. The package tests compare the two byte for byte.

```python
import vrp_craft

instance = vrp_craft.Instance.from_file("vendor/ails-java/data/E-n22-k4.vrp")
result = vrp_craft.solve(instance, exact_routes=4, selector="en", seed=41, iterations=30)

print(result.status, result.cost, result.vehicles)   # feasible 375 4
print(result.routes[0])                              # [15, 22, 20, 17]

report = vrp_craft.check(instance, result.routes, exact_routes=4, cost=result.cost)
print(report.loads)                                  # [5600, 5900, 5400, 5600]
```

## Contents

- [Installation](#installation)
- [Node IDs and routes](#node-ids-and-routes)
- [Instance](#instance)
- [solve](#solve)
- [SolveResult](#solveresult)
- [Incumbent](#incumbent)
- [check and CheckResult](#check-and-checkresult)
- [exact_optimum](#exact_optimum)
- [project_previous and Projection](#project_previous-and-projection)
- [Route files](#route-files)
- [Selectors and candidates](#selectors-and-candidates)
- [Build information and constants](#build-information-and-constants)
- [Exceptions](#exceptions)
- [Threads, interrupts and reproducibility](#threads-interrupts-and-reproducibility)
- [Differences from the command line](#differences-from-the-command-line)
- [Typing](#typing)

## Installation

PyPI has wheels for Linux on x86-64 and aarch64, for Python 3.10 or later.

```sh
python -m pip install vrp-craft
```

Elsewhere pip builds from source. You need Rust 1.85 or later and the `sha256sum` tool, which the solver's build script uses. It is tested on Linux. A tagged revision installs with `python -m pip install "git+https://github.com/dietmarwo/vrp-craft@v0.3.0"`.

From a checkout:

```sh
python -m pip install .
```

pip downloads [maturin](https://www.maturin.rs) for the build, and Cargo downloads PyO3. The solver crate itself has no third-party dependencies. The wheel uses Python's stable ABI, so one build works for Python 3.10 and every later version.

To compile the solver with its faster capacity-repair scan, pass the `repair-candidate` feature. Plans at equal work are identical; only the time differs. See the [repair results](../evidence/repair8/README.md).

```sh
python -m pip install . --config-settings=build-args="--features repair-candidate"
```

`vrp_craft.build_info()["repair_candidate"]` tells which build is installed.

For development, `maturin develop --release` builds into the active virtual environment, and `bash scripts/qualify-python.sh` runs the complete package check.

## Node IDs and routes

Every node has an integer ID. A **route** is a list of customer IDs in visiting order. It leaves out the depot; the vehicle starts and ends there. A **plan** is a list of routes, one per vehicle. An empty route is an idle vehicle.

| Instance created by | IDs |
|---|---|
| `from_file`, `from_text` | The node numbers of the file. In CVRPLIB files the depot is usually 1. |
| `from_matrix`, `from_coordinates` | The positions `0 .. n-1` by default, with the depot at 0. |
| `from_matrix`, `from_coordinates` with `ids` | The given IDs. Use this for stable customer IDs across days. |

`instance.ids` lists the IDs in instance order, and `instance.depot` is the ID of the depot.

Costs are Python integers when the instance has integer costs and floats otherwise. A plan's cost includes the legs from the depot to the first customer and from the last customer back.

Arguments that take sequences accept any iterable: lists, tuples, NumPy arrays, generators. Results are plain lists.

## Instance

An immutable problem: one depot, customers with demands, one vehicle capacity and travel costs. An instance can be shared between threads and reused for any number of solves.

### Instance.from_file

```python
Instance.from_file(path, *, rounded=True, neighbor_limit=100)
```

Reads a CVRPLIB file with coordinates or an explicit matrix.

| Argument | Meaning |
|---|---|
| `path` | A `str` or `os.PathLike`. |
| `rounded` | `True` rounds Euclidean distances to the nearest integer, as the X instances require. `False` keeps them unrounded, like `--unrounded` on the command line. |
| `neighbor_limit` | Length of each node's nearest-neighbor list, which the local search uses. The command-line tool uses 100. |

Raises `OSError` if the file cannot be opened and [`InstanceError`](#exceptions) if its content is invalid.

### Instance.from_text

```python
Instance.from_text(text, *, rounded=True, neighbor_limit=100)
```

Parses the text of a CVRPLIB file. The arguments are those of `from_file`.

### Instance.from_matrix

```python
Instance.from_matrix(matrix, demands, capacity, *, ids=None, neighbor_limit=100)
```

Builds an instance from a square matrix of nonnegative integer costs.

| Argument | Meaning |
|---|---|
| `matrix` | `n` rows of `n` integers. Row and column 0 belong to the depot. |
| `demands` | `n` nonnegative integers. `demands[0]` is the depot and must be 0. |
| `capacity` | Positive integer capacity of each vehicle. |
| `ids` | `n` unique integers, depot first. Defaults to `0 .. n-1`. |

The search needs a symmetric matrix. `check` also accepts a directed one. Scale fractional costs to integers before building the matrix.

Raises `InstanceError` for inconsistent sizes, a nonzero depot demand, negative demands, a capacity below 1 or repeated IDs. Raises `TypeError` for non-integer entries and `OverflowError` for negative costs.

### Instance.from_coordinates

```python
Instance.from_coordinates(coordinates, demands, capacity, *, rounded=True, ids=None, neighbor_limit=100)
```

Builds an instance from planar points with Euclidean costs.

| Argument | Meaning |
|---|---|
| `coordinates` | `n` pairs `(x, y)` of finite numbers. `coordinates[0]` is the depot. |
| `rounded` | `True` gives integer costs, each distance rounded to the nearest integer. `False` gives float costs. |
| `demands`, `capacity`, `ids`, `neighbor_limit` | As for `from_matrix`. |

Instances with more than 2,048 nodes compute distances on demand instead of storing a matrix.

### Instance attributes and methods

| Member | Type | Meaning |
|---|---|---|
| `name` | `str` | Name from the file, or `""`. |
| `size` | `int` | Number of nodes, including the depot. |
| `customers` | `int` | Number of customers, `size - 1`. |
| `capacity` | `int` | Vehicle capacity. |
| `demands` | `list[int]` | Demand per node in instance order. The first entry is the depot. |
| `ids` | `list[int]` | Node IDs in instance order. The first entry is the depot. |
| `depot` | `int` | ID of the depot. |
| `integer_costs` | `bool` | `True` if all costs are integers. |
| `symmetric` | `bool` | `True` if the cost from a to b always equals the cost from b to a. |
| `min_routes` | `int` | Total demand divided by the capacity, rounded up. No plan uses fewer routes. |
| `demand(id)` | `int` | Demand of one node. Raises `ValueError` for an unknown ID. |
| `distance(a, b)` | `int` or `float` | Cost from node `a` to node `b`, by ID. |

## solve

```python
solve(
    instance, *,
    max_routes=None, exact_routes=None,
    selector=None, selector_params=None,
    seed=0,
    iterations=None, time_limit=None,
    restarts=None, packing_fallback=False,
    previous=None,
    threads=1,
    strategy=None, cooperation_base=None, portfolio_rotation=None, profile=False,
    on_incumbent=None,
) -> SolveResult
```

Searches for a plan and returns the best one that passed the independent checker. All arguments after `instance` are keyword-only.

### Fleet

| Argument | Meaning |
|---|---|
| `max_routes=K` | At most K nonempty routes. Unused vehicles cost nothing. |
| `exact_routes=K` | Exactly K nonempty routes. |
| Neither | The flexible AILS-II fleet. Capacity repair may open extra routes within the reference bound. |

Passing both raises `ValueError`. `restarts`, `packing_fallback=True`, `previous`, `on_incumbent` and `threads=8` need one of the two.

### Search

| Argument | Default | Meaning |
|---|---|---|
| `selector` | `None` | Removal rule: `"baseline"`, `"seed"`, `"pfd"`, `"ddd"`, `"en"`, `"designed"` or `"tuned"`. `None` means `"baseline"` with one thread and `"en"` with eight. A portfolio strategy assigns its own selectors, so `selector` must stay `None` there. |
| `selector_params` | `None` | A dict that overrides constants of `seed`, `pfd`, `ddd` or `en`. See [Selectors and candidates](#selectors-and-candidates). |
| `seed` | `0` | Random seed, from 0 to 2⁶⁴ − 1. |
| `restarts` | `8` | Extra fresh constructions if no feasible start is found. Fixed fleet only. With eight threads the limit applies to each worker. |
| `packing_fallback` | `False` | Try bounded capacity packing after the ordinary starts are exhausted with budget remaining. Fixed fleet only. With eight threads, requires the independent strategy. |
| `previous` | `None` | An earlier plan to start from, as routes of IDs. Fixed fleet only. See [Warm starts](#warm-starts). |

### Budget

| Argument | Meaning |
|---|---|
| `iterations=N` | Stop after N iterations. With eight threads each worker runs N iterations. |
| `time_limit=S` | Stop after S seconds, a float. With eight threads this is one deadline for the whole call. |
| Neither | 1,000 iterations. |

Passing both raises `ValueError`. The clock starts when `solve` is called, so building the instance is not part of the budget.

With a fixed fleet the deadline also covers construction. A `time_limit` that is too short for a first plan gives the status `no_feasible_found`. `iterations=0` returns the checked starting plan.

### Eight threads

`threads` is 1 or 8. With 8, the calling thread searches alongside seven others. All share the instance; each has its own routes and random streams.

| Argument | Meaning |
|---|---|
| `strategy` | `"independent"` (default), `"diverse"`, `"portfolio"`, `"portfolio-alternate"` or `"cooperative"`. Only `independent` was qualified; the others are experimental. |
| `cooperation_base` | Starting strategy of `cooperative`, which also requires `time_limit`. Any strategy except `cooperative`; default `independent`. |
| `portfolio_rotation` | Development only. Rotates the selector assignment of workers 1–7 by 0 to 6 slots. Needs a portfolio. |
| `profile` | `True` adds phase timings to every entry of `result.workers`. It adds overhead. |

These four arguments raise `ValueError` with `threads=1`. The [eight-thread log](../evidence/parallel8/README.md) and the [comparison at one and eight threads](../evidence/open-source-comparison/README.md) describe when eight threads help. For short dispatches one thread is the better default.

### Warm starts

`previous` is yesterday's plan in today's IDs. The solver projects it onto the instance: it keeps the earlier route order, drops customers that no longer exist and treats new customers as unassigned. Then it accepts, repairs or rejects the start.

| `result.warm_start` | Meaning |
|---|---|
| `"none"` | No previous plan was given. |
| `"accepted"` | The plan was valid as it stood. |
| `"repaired"` | The projection changed the plan or it violated today's limits, and the solver repaired it. |
| `"rejected"` | The plan could not be used. The search started from fresh constructions. A plan that repeats a customer or contains the depot is rejected. |

`result.projection` holds the projected start, or `None` if the plan was rejected before projection.

### Incumbent callback

`on_incumbent` is called with an [`Incumbent`](#incumbent) for the first checked plan and for every strictly cheaper one. It runs on the thread that called `solve`.

If the callback raises, `solve` raises the same exception. With eight threads the search stops at once. With one thread the search cannot be interrupted: it runs to the end of its budget without further calls, and then the exception is raised.

### Return value and errors

`solve` returns a [`SolveResult`](#solveresult). Not finding a plan is a status, not an exception.

| Raises | When |
|---|---|
| `ValueError` | Invalid or conflicting arguments, an unknown selector or strategy, or an instance whose costs the search does not support, such as a directed matrix. |
| `TypeError`, `OverflowError` | Arguments of the wrong type or outside the integer range, such as a negative seed. |
| [`SelectorContractError`](#exceptions) | A compiled `designed` or `tuned` selector violated its contract. |
| [`SolverError`](#exceptions) | An internal failure: a plan failed the independent check, or a worker failed. |
| Any exception | Raised by `on_incumbent`. |

## SolveResult

Returned by `solve`. All attributes are read-only.

### Plan

| Attribute | Type | Meaning |
|---|---|---|
| `status` | `str` | `"feasible"`, `"no_feasible_found"` or `"proven_infeasible"`. |
| `feasible` | `bool` | `True` if `status` is `"feasible"`. |
| `routes` | `list[list[int]]` or `None` | The best plan, one list of customer IDs per vehicle. |
| `cost` | `int`, `float` or `None` | Its cost. |
| `loads` | `list[int]` or `None` | Load of each route, in the order of `routes`. |
| `vehicles` | `int` | Number of nonempty routes; 0 without a plan. |
| `proof` | `dict` or `None` | Why the instance is infeasible, for `"proven_infeasible"`. |
| `to_text()` | `str` | The plan as [route file](#route-files) text. Raises `ValueError` without a plan. |

`"no_feasible_found"` proves nothing: the search ran out of budget or restarts. Only `"proven_infeasible"` is a proof. `proof["kind"]` names it:

| `kind` | Other keys | Meaning |
|---|---|---|
| `"no_vehicles"` | `customers` | The fleet limit is 0 and there are customers. |
| `"not_enough_customers"` | `customers`, `required_routes` | `exact_routes` exceeds the number of customers. |
| `"customer_demand"` | `customer`, `demand`, `capacity` | One customer's demand exceeds the capacity. `customer` is its ID. |
| `"total_demand"` | `demand`, `fleet_capacity` | The total demand exceeds the capacity of the whole fleet. |

### Run

| Attribute | Type | Meaning |
|---|---|---|
| `seed` | `int` | The seed that was used. |
| `selector` | `str` or `None` | The removal rule that was used. `None` for a portfolio; see `workers`. |
| `threads` | `int` | 1 or 8. |
| `iterations` | `int` | Completed iterations. With eight threads, the sum over all workers. |
| `best_iteration` | `int` or `None` | Iteration at which the best plan was found, counted by the worker that found it. |
| `restarts` | `int` | Extra constructions that were needed. With eight threads, the sum over all workers. |
| `warm_start` | `str` | See [Warm starts](#warm-starts). |
| `projection` | [`Projection`](#project_previous-and-projection) or `None` | The projected previous plan. |
| `stats` | `dict` | Search counters, below. |
| `timings` | `dict` | Times in seconds, below. |

`stats` has these keys. With eight threads they are sums over all workers.

| Key | Meaning |
|---|---|
| `accepted_moves` | Local-search moves that were applied. |
| `repairs` | Calls of the capacity repair. |
| `failed_repairs` | Repairs that did not restore feasibility. |
| `selector_calls` | Calls of the removal selector. |
| `selector_fallbacks` | Calls in which a published selector failed and a fixed fallback selection was used. |
| `selector_seconds` | Time spent in the selector. |
| `candidate_sha256` | Digest of the compiled candidate. Present only for `designed` and `tuned` with one thread. |

`timings` has these keys, in seconds from the call of `solve`:

| Key | Meaning |
|---|---|
| `setup` | Validation, the direct infeasibility checks and the projection of `previous`. 0 for the flexible fleet. |
| `first_feasible` | Time of the first checked plan, or `None`. |
| `search` | Time after setup: construction, repair and search. |
| `end_to_end` | Total time inside the solver. |

### Eight-thread attributes

These are `None` with one thread.

| Attribute | Type | Meaning |
|---|---|---|
| `strategy` | `str` | The strategy that was used. |
| `termination` | `str` | `"completed"`, `"deadline"` or `"proven_infeasible"`. |
| `winner` | `int` | ID of the worker that found the best plan. Ties go to the lowest ID. |
| `winning_start` | `str` | Start of the winning plan: `"cold"`, `"warm"` or `"perturbed_warm"`. |
| `workers` | `list[dict]` | One summary per worker, in worker order. |

With eight threads `timings` has six more keys:

| Key | Meaning |
|---|---|
| `shutdown_overrun` | Time between the deadline and the moment all workers had stopped. 0 with an iteration budget. |
| `publication` | Time the calling thread spent in `on_incumbent`. |
| `waiting` | Time the calling thread waited for the other workers after its own search ended. |
| `first_dispatched` | Time at which the first incumbent was passed on, or `None`. |
| `last_dispatched` | Time at which the last incumbent was passed on, or `None`. |
| `max_notification_delay` | Longest time between a worker's check of a plan and its hand-over on the calling thread. |

Each entry of `workers` has these keys:

| Key | Meaning |
|---|---|
| `worker_id` | 0 to 7. Worker 0 runs on the calling thread. |
| `seed` | The worker's seed; see [`worker_seeds`](#build-information-and-constants). |
| `selector` | The worker's removal rule. |
| `warm_start` | What the worker did with `previous`. |
| `start` | The start its search used: `"cold"`, `"warm"`, `"perturbed_warm"` or `None`. |
| `winning_start` | The start that led to its best plan, or `None`. |
| `best_cost` | Cost of its best checked plan, or `None`. |
| `best_iteration` | Iteration of that plan, or `None`. |
| `first_cost` | Cost of its first checked plan, or `None`. |
| `first_feasible` | Time of its first checked plan in seconds, or `None`. |
| `iterations` | Completed iterations. |
| `restarts` | Extra constructions. |
| `construction_attempts` | Constructions it started. |
| `accepted_moves`, `repairs`, `failed_repairs`, `selector_calls`, `selector_fallbacks` | As in `stats`, for this worker. |
| `coalesced` | Improvements that a newer one replaced before the calling thread passed them on. |
| `profile` | Present with `profile=True`; see below. |

`profile` is a dict of phase times in seconds and counters:

| Key | Meaning |
|---|---|
| `construction` | Building starting plans. |
| `initial_repair` | Repairing starting plans. |
| `check` | Independent checks of the worker's plans. |
| `initial_local_search` | The first round of local search, before the first perturbation. |
| `local_search` | Local search during the iterations. |
| `repair` | Capacity repair during the iterations. |
| `selector` | The removal selector. |
| `completed_iterations` | Iterations completed. |
| `max_stagnant_iterations` | Longest run of iterations without an improvement. |
| `imports`, `improving_imports` | Plans taken over from other workers, for `cooperative`. |

## Incumbent

The argument of `on_incumbent`. All attributes are read-only.

| Attribute | Type | Meaning |
|---|---|---|
| `cost` | `int` or `float` | Cost of the plan. |
| `routes` | `list[list[int]]` | The plan. It has passed the independent checker. |
| `iteration` | `int` | Iteration at which it was found. 0 is the starting plan. |
| `elapsed` | `float` | Seconds since `solve` was called. |
| `worker_id` | `int` or `None` | Worker that found it. `None` with one thread. |
| `emission_index` | `int` or `None` | Position among that worker's improvements, from 0. `None` with one thread. |
| `start` | `str` or `None` | Start that led to it: `"cold"`, `"warm"` or `"perturbed_warm"`. `None` with one thread. |

## check and CheckResult

```python
check(instance, routes, *, max_routes=None, exact_routes=None, cost=None) -> CheckResult
```

Verifies a plan independently of the solver. It recomputes that every customer is visited exactly once, that no route exceeds the capacity, that the fleet limit holds, and the cost.

| Argument | Meaning |
|---|---|
| `routes` | The plan, as routes of customer IDs. |
| `max_routes`, `exact_routes` | Fleet limit to enforce. Without either, any number of routes is accepted. |
| `cost` | A claimed cost. It must match the recomputed one: exactly for integer costs, within a small tolerance for floats. For integer costs it must be an `int`. |

Returns a `CheckResult`:

| Attribute | Type | Meaning |
|---|---|---|
| `cost` | `int` or `float` | The recomputed cost. |
| `loads` | `list[int]` | Load of each route. |
| `vehicles` | `int` | Number of nonempty routes. |

Raises [`RouteError`](#exceptions) if the plan is invalid. The message names the customer ID, route or limit that failed. Unlike the search, the checker also accepts directed costs.

## exact_optimum

```python
exact_optimum(instance, *, max_routes=None, exact_routes=None) -> tuple[cost, routes] | None
```

Enumerates all plans of an instance with at most eight customers and returns the cheapest as `(cost, routes)`. It returns `None` if no plan satisfies the fleet limit. Without a fleet argument any number of routes is allowed.

The oracle computes cost and capacity separately from the solver and the checker, which makes it useful in tests. Raises `ValueError` for more than eight customers.

## project_previous and Projection

```python
project_previous(instance, previous) -> Projection
```

Projects a previous plan onto an instance without solving. This is the first step of a [warm start](#warm-starts).

| `Projection` attribute | Type | Meaning |
|---|---|---|
| `routes` | `list[list[int]]` | The previous routes in their order, without customers that no longer exist. An emptied route stays as an empty list. |
| `unassigned` | `list[int]` | Customers of the instance that the previous plan does not contain, in instance order. |

Raises [`RouteError`](#exceptions) if the plan repeats a customer or contains the depot. `solve` does not raise in that case; it reports the warm start as rejected.

## Route files

The command-line tool reads and writes plans as text:

```text
AILS-ROUTES 1 external-ids
route 1 15 22 20 17
route 2 18 21 19 16 13
cost 375
```

Each `route` line has a vehicle label followed by customer IDs. The four functions below use this format.

| Function | Meaning |
|---|---|
| `format_routes(routes, cost) -> str` | The plan as text. Vehicles are labeled 1, 2, … in order. An `int` cost is written as an integer, a `float` in its shortest form that reads back to the same value. |
| `parse_routes(text) -> (routes, cost)` | The plan from text. Routes come in file order and the labels are dropped. The cost is an `int` if it is written as an integer, otherwise a `float`. |
| `read_routes(path) -> (routes, cost)` | `parse_routes` on a file. |
| `write_routes(path, routes, cost)` | `format_routes` into a new file. Raises `FileExistsError` if the file exists, so an earlier result is never overwritten. |

`parse_routes` and `read_routes` raise [`RouteError`](#exceptions) for malformed text, including a repeated vehicle label. `format_routes` and `write_routes` raise `TypeError` for a cost that is not an `int` or a `float`, and `ValueError` for a negative or non-finite one. File problems raise `OSError`.

`SolveResult.to_text()` is `format_routes(result.routes, result.cost)`.

## Selectors and candidates

`selectors()` returns the removal rules of this build, starting with `"baseline"`.

| Selector | Rule |
|---|---|
| `baseline` | The sequential and concentric removal of AILS-II. |
| `seed`, `pfd`, `ddd`, `en` | The four selectors published for AILS-AHD. |
| `designed`, `tuned` | The two frozen finalists of this project's experiments, compiled into the build. |

The [selector reference](selector-reference.md) describes each rule.

`selector_params` overrides constants of a published selector. Omitted constants keep their published values.

| Selector | Parameter | Default | Allowed |
|---|---|---:|---|
| `seed` | `walk_threshold` | 0.5 | 0 to 1 |
| `pfd` | `walk_threshold` | 0.8 | 0 to 1 |
| `pfd` | `initial_frequency` | 0.5 | above 0, up to 16 |
| `pfd` | `rank_decay` | 1 | above 0, up to 16 |
| `pfd` | `frequency_decay` | 0.95 | above 0, up to 16 |
| `ddd` | `shell_step` | 1 | 0.5, 1, 2, 4, 8, 16, 32 or 64 |
| `ddd` | `shell_decay` | 0.9 | above 0, up to 1 |
| `ddd` | `demand_weight` | 1 | 0 to 64 |
| `ddd` | `noise_weight` | 1 | 0 to 64 |
| `ddd` | `distance_offset` | 1 | above 0, up to 64 |
| `en` | `shell_step` | 2 | 0.5, 1, 2, 4, 8, 16, 32 or 64 |

An unknown name, a value outside its range, or `selector_params` without one of these four selectors raises `ValueError`.

Three functions describe the compiled candidates. `name` is `"designed"` or `"tuned"`; without it they use the default candidate.

| Function | Returns |
|---|---|
| `candidate_info(name=None)` | A dict with `kind`, the `sha256` of the candidate source, and `base`: the published selector a `tuned` candidate builds on, otherwise `None`. |
| `candidate_source(name=None)` | The Rust source that was generated for the candidate. |
| `candidate_check(name=None)` | The number of verified contract cases. Raises `SelectorContractError` on a failure. |

The [candidate guide](../candidates/README.md) describes the candidate language.

## Build information and constants

| Name | Meaning |
|---|---|
| `__version__` | Version of the package, equal to the version of the solver crate. |
| `WORKER_COUNT` | 8, the number of workers of an eight-thread solve. |
| `worker_seeds(seed)` | The eight seeds that an eight-thread solve derives from `seed`. Worker 0 uses `seed` itself. |
| `build_info()` | A dict that describes the build, below. |

With `independent` and an iteration budget, each worker repeats what a one-thread solve does with that worker's seed and the `en` selector. `worker_seeds` makes this replay possible:

```python
eight = vrp_craft.solve(instance, max_routes=4, threads=8, seed=41, iterations=30)
seeds = vrp_craft.worker_seeds(41)
one = vrp_craft.solve(instance, max_routes=4, selector="en", seed=seeds[3], iterations=30)
assert one.cost == eight.workers[3]["best_cost"]
```

`build_info()` has these keys:

| Key | Meaning |
|---|---|
| `version` | The package version. |
| `repair_candidate` | `True` if the solver was compiled with the faster repair scan. |
| `threads` | The accepted thread counts, `(1, 8)`. |
| `selectors` | The same list as `selectors()`. |
| `seed_schedule_version` | Version of the rule behind `worker_seeds`. |
| `default_iterations` | 1000. |
| `default_restarts` | 8. |
| `oracle_customer_limit` | 8, the limit of `exact_optimum`. |

## Exceptions

| Exception | Base | Raised when |
|---|---|---|
| `InstanceError` | `ValueError` | Instance data or an instance file is invalid. |
| `RouteError` | `ValueError` | A plan fails the check, a previous plan cannot be projected, or route text is malformed. |
| `SolverError` | `RuntimeError` | The solver failed internally. No result of the call is valid. |
| `SelectorContractError` | `SolverError` | A compiled selector violated its contract. The run has no result. |

Invalid arguments raise the built-in `ValueError`, `TypeError` or `OverflowError`. File problems raise `OSError`.

## Threads, interrupts and reproducibility

- **Interpreter lock.** `solve`, `exact_optimum` and `candidate_check` release the interpreter lock while they compute. Other Python threads keep running, and several solves can run at the same time in different threads.
- **Thread count.** A one-thread solve uses the calling thread only. An eight-thread solve adds seven threads for the duration of the call.
- **Ctrl-C.** A one-thread solve finishes its budget before `KeyboardInterrupt` is raised. An eight-thread solve started from the main thread stops at its next incumbent, or at the end of its budget if no further incumbent arrives. Use `time_limit` if you need a bound.
- **Reproducibility.** Equal instance, arguments and seed give the same plan for an iteration budget. That holds with eight threads for `independent`. With `time_limit`, results depend on the machine and on thread scheduling.
- **Seeds across builds.** The default build and the `repair-candidate` build return the same plans at equal work.

## Differences from the command line

| Command line | Python |
|---|---|
| `--max-routes K`, `--exact-routes K` | `max_routes=K`, `exact_routes=K` |
| `--iterations N` | `iterations=N` |
| `--time-ms N`, counted from process start, including loading | `time_limit=N / 1000`, counted from the call of `solve` |
| `--unrounded` | `rounded=False` when the instance is created |
| `--previous FILE` | `previous=routes`, for example from `read_routes` |
| `--incumbents FILE` | `on_incumbent=callback` |
| `--write-projection FILE` | `result.projection` |
| `--selector-params a=1,b=2` | `selector_params={"a": 1, "b": 2}` |
| `--threads 8`, `--strategy`, `--cooperation-base`, `--portfolio-rotation` | `threads=8`, `strategy`, `cooperation_base`, `portfolio_rotation` |
| `--parallel-stats FILE`, `--parallel-profile` | `result.workers` and `result.timings`; `profile=True` |
| `check INSTANCE ROUTES` | `check(instance, routes, cost=cost)` |
| `candidate-info`, `candidate-source`, `candidate-check` | `candidate_info`, `candidate_source`, `candidate_check` |

Statuses correspond to exit codes:

| Exit code | Python |
|---:|---|
| 0 | `status == "feasible"` |
| 2 | An exception |
| 3 | `status == "no_feasible_found"` |
| 4 | `status == "proven_infeasible"` |
| 5 | `SelectorContractError` |

There is one deliberate difference. With the flexible fleet, an instance for which no starting plan can be built gives `no_feasible_found` in Python and exit code 2 on the command line.

The repair diagnostics of the `repair-profile` research build are not available from Python.

## Typing

The package ships type stubs and a `py.typed` marker. The stubs name the string values, for example `Literal["feasible", "no_feasible_found", "proven_infeasible"]` for `status`. A test compares the stubs and this page with the installed package.
