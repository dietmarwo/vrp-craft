# Rich routing in vrp-craft

Use `vrp_craft.rich` or `ails_rust::rich` when stops have hard start windows, jobs require different vehicles, demand is uncertain, or service consists of driving along a particular road. These features can be combined in one model. This is a single-threaded Rust solver with a Python interface. It requires neither a MIP solver nor a Python callback.

## Install and try it

Rich routing ships with vrp-craft 0.4.0 and later. PyPI has wheels for Linux on x86-64 and aarch64, for Python 3.10 or later. Elsewhere pip builds from source, which needs Rust 1.85 or newer and `sha256sum`.

```sh
python -m pip install vrp-craft
```

From a checkout of the repository:

```sh
python -m pip install .
python examples/rich.py
cargo run --locked --example arc_routing
cargo test --locked --test rich
python benchmarks/rich/qualify.py > qualification.json
```

The [Python example](../examples/rich.py) assigns road maintenance and a delivery to one vehicle. The vehicle reaches the road at time 1, waits until time 2, services the road in reverse, and returns at time 9. Protecting against one extra demand of two units raises its load from 5 to 7, exactly its capacity. Protecting against both raises it to 9 and forces a second vehicle. The exact costs are 10 and 29. The [Rust example](../examples/arc_routing.rs) shows the path witness.

## Smallest useful Python example

```python
from vrp_craft import rich as r

matrix = [[0, 2], [3, 0]]
p = r.Problem(
    cost=matrix, time=matrix,
    tasks=[r.Task([r.Mode(1, 1, cost=0, duration=1)], demand=4, open=3, close=5)],
    vehicles=[r.Vehicle(depot=0, capacity=5, fixed=6, rate=2, start=0, end=7)],
    uncertainty=r.Budgeted(gamma=1, deviations=[1]),
)
result = r.solve(p, exact=True)
assert result.status == "optimal" and result.cost == 16
audit = r.check(p, result.plan)
assert audit.routes[0].finish == 7
again = r.solve(p, warm=result.plan, seed=7, max_work=20_000)
assert again.cost <= result.cost
```

## Model and units

All indices start at zero. Use integer costs, times and loads that fit signed 64-bit arithmetic. Scale real quantities explicitly before building a problem. Rust uses `usize` for indices and Gamma. The Python API accepts lists or tuples.

| Input | Meaning |
|---|---|
| `Problem(cost, time, tasks, vehicles, uncertainty=None)` | The two square matrices describe travel between services. Each pair must describe the same physical leg. A diagonal entry is zero. Set both entries to -1 for an unreachable leg. Asymmetry and nonmetric travel are allowed. |
| `Vehicle(depot, capacity, fixed, rate, start, end)` | A specific physical vehicle. It starts at its depot at shift start, makes at most one trip and returns to that depot by shift end. Vehicles can have different depots. Repeat a vehicle definition to model multiple units. |
| `Task(modes, demand, open, close, eligible=())` | A mandatory job. Its service must start within the inclusive window. Early arrival permits waiting. Service may finish after closing. Empty eligibility allows all vehicles. Otherwise supply unique vehicle indices. |
| `Mode(entry, exit, cost, duration)` | One allowed service operation. Equal vertices model a point. A road operation includes all traversal cost and time during service. Each visit uses exactly one mode. |
| `Visit(task, mode=0)` | A plan is a list of visit lists in vehicle order, with an empty list for each unused vehicle. Cover each task once across the fleet. |

Minimize total cost. Each active route pays `fixed + rate * (travel_cost + service_cost)`, including travel back to its depot. An idle vehicle costs zero. Time and waiting affect feasibility. The objective does not price waiting. Except for paired unreachable entries, all quantities are nonnegative. The checker rejects invalid plans and unrepresentable totals. Rust returns a `Result`. Python reports validation failures as `ValueError`.

## Robust delivery capacity

Each route starts with all its deliveries. Three alternatives are available.

- Omit uncertainty to enforce the sum of nominal task demands.
- `Budgeted(gamma, deviations)` adds the largest `min(gamma, route_length)` deviations on the route. Supply one nonnegative deviation per task. Gamma is an integer. Zero gives nominal capacity.
- `Scenarios(loads)` takes one vector of full demands per scenario, in task order. Each route must fit its nominal load and every scenario total. Keep correlated demand changes in the same row. For example, with demands 3 and 2, rows `[[5, 2], [3, 4]]` need capacity 7, while `[[5, 4]]` needs 9.

These rules protect a fixed plan. They do not reschedule jobs after observing demand. Travel times remain deterministic.

## Required roads and path witnesses

`Network(vertices, edges)` takes `Edge(source, target, length, both=False)` entries. Its shortest-path matrix uses a single length measure for both deadhead cost and time. Construction runs Dijkstra from each vertex and stores distances and path witnesses. It accepts up to 2,048 vertices. Matrix memory grows quadratically, and conversion to Python adds storage.

Use `net.modes(edge_id, cost, duration)` for the service directions of a required road. Keep a list mapping each task to its original edge ID, or to `None` for a point. Supply this mapping to `net.expand(p, plan, required)` with both matrices equal to `net.matrix`. Expansion checks the plan and returns one list of `(edge_id, from_vertex, to_vertex, task_id)` records per vehicle. Transit has no task ID. A point operation has no edge ID. Transit on a required link never counts as service. Parallel links retain their original IDs. The mapping selects the physical link when endpoints coincide.

For a graph with separate cost and travel time, provide paired matrices and service modes directly. Compute paths externally if needed. The helper does not search a Pareto frontier of time and cost.

## Search and interpretation

`solve(problem, *, seed=0, max_work=100000, time_limit=None, exact=False, warm=None, until_limit=False)` releases the Python GIL during native search. In Rust pass a problem, options and optional plan to `rich::solve`. Use `rich::check` to recompute a plan, or Rust's `evaluate_route` for a single trip. The audit includes total and per-route cost, nominal and protected loads, return times and service arrival, start and departure times.

- **Heuristic.** Construction tries cheapest insertion and sampled regret across eligible vehicles, positions and modes. If insertion stalls, a bounded repair can displace one job and reinsert it elsewhere. Local moves relocate, exchange, change direction or reverse short sequences. Seeded restarts and partial removal diversify the search. On small models a vehicle-indexed route pool retains the cheapest sequence for each covered set. The solver reserves a share of the budget to recombine disjoint routes. When construction and recombination find no plan, small models can use remaining work to enumerate open prefixes. Heuristic results carry no proof.
- **Exact.** Set `exact=True` for up to 12 tasks and 64 physical vehicles. For each vehicle, enumerate orders and modes. Preserve prefixes whose direct return is unavailable because a later service may permit return. Combine the cheapest feasible route for every vehicle and task subset using a layered dynamic program with idle choices. This reduction relies on routes having no coupling beyond task coverage. Factorial enumeration can exhaust the budget well below the size guard.
- **Budgets.** One work unit counts a candidate route evaluation, attempted enumeration extension, or master state or transition check. Runs with equal work limits and seed can be replayed without a time limit. The optional limit is cooperative, in seconds for Python. Conversion, validation, individual operations and final checks can add time. Reserve application-level margin. By default the limits are ceilings: a heuristic run ends when its restart schedule is exhausted, which on the generated 72-task cases takes a few hundredths of a second.
- **Searching until the limit.** Set `until_limit=True` (Rust `Options::until_limit`) to continue the same restart schedule until the work or time limit. Its first restarts are those of a default run, so at equal work and seed the result is never worse. Within the exact size guard, work left after recombination goes to route enumeration, which can finish early with an optimal plan, still reported as `feasible`. Exact mode ignores the option. Give it a finite `max_work` or a `time_limit`. On five generated cases with 42 to 72 tasks, two seconds of one `until_limit` run beat the best of 57 to 200 default runs in the same two seconds in 14 of 15 trials.
- **Warm starts.** Supply a complete checked plan. The solver rejects an invalid one and preserves a valid one at zero budget. An interrupted exact run can return no plan. For a tight deadline obtain a feasible start first, then pass it to exact mode if a proof matters.

| Result field | Interpretation |
|---|---|
| `status` | `optimal` and `infeasible` require exact completion. `feasible` gives a checked plan. `no_incumbent` leaves feasibility undecided. |
| `stop` | `complete`, `work_limit`, `time_limit` or `search_exhausted`. |
| `cost`, `plan` | Both absent if no feasible plan was returned. |
| `work`, `improvements` | Charged work and strict improvements after the first accepted plan. |

Use the [qualification script](../benchmarks/rich/README.md) to measure cold and warm performance separately. Tight shifts and missing links can defeat insertion, particularly beyond the exact size guard. Split service, pickup precedence, repeated trips, soft windows and fractional Gamma are outside this model. Use [VRPDDP](vrpddp.md) for divisible deliveries and pickups. The CVRP engine, its eight-thread portfolio and its command line have separate contracts.
