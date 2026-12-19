# vrp-craft for Python

**Rust vehicle routing for Python**

Release 0.7.0 adds `vrp_craft.fixed_route.assign`: with vehicles, departures and itineraries fixed, it assigns released passenger groups to trips at minimum waiting and riding cost. It is opt-in and uses the standard library only; every existing function is unchanged. See the [fixed-route assignment guide](https://github.com/dietmarwo/vrp-craft/blob/main/docs/fixed-route.md).

Release 0.6.2 made the VRPDDP iterated local search about twice as fast; answers at a fixed iteration budget, defaults and result keys were unchanged.

Release 0.6.0 adds opt-in VRPDDP strategies (`warm_*` constructed starts, `population*` and `dual_elite`, all with `workers=2`), `vrpddp.solve_cooperative`, the shared route pool `vrp_craft.route_pool` and a dial-a-ride solver, `vrp_craft.darp`. Every default is unchanged. See [warm starts](https://github.com/dietmarwo/vrp-craft/blob/main/docs/vrpddp-warm.md), [population search](https://github.com/dietmarwo/vrp-craft/blob/main/docs/vrpddp-population.md) and [cooperative routing and dial-a-ride](https://github.com/dietmarwo/vrp-craft/blob/main/docs/cooperative-routing.md).

Release 0.5.0 adds an experimental second VRPDDP search, a Rust port of PyVRP's iterated local search. Select it with `vrpddp.solve(data, strategy="dual", workers=2)`; the default `strategy="classic"` is unchanged. `vrpddp.encode_routes` turns customer or service sequences into a checked answer. See [the guide](https://github.com/dietmarwo/vrp-craft/blob/main/docs/vrpddp.md#native-iterated-local-search).

Release 0.4.0 adds `from vrp_craft import rich` for hard time windows, heterogeneous vehicles, required arcs and robust delivery capacity. It needs no MIP solver. See the [rich routing guide](https://github.com/dietmarwo/vrp-craft/blob/main/docs/rich.md).

Release 0.3.0 adds `from vrp_craft import vrpddp` for routing with divisible deliveries and pickups. Use `vrpddp.solve(data, workers=2, time_limit=5)` with a matrix instance. Add `master=True` for the HiGHS route master and, on instances with short routes, `pricing=True` for exact pricing with a certified lower bound. See the [VRPDDP guide](https://github.com/dietmarwo/vrp-craft/blob/main/docs/vrpddp.md).

## Fixed-fleet CVRP

`vrp_craft` calls the [vrp-craft](https://github.com/dietmarwo/vrp-craft) solver in-process. The solver is a Rust port of the AILS-II metaheuristic for the capacitated vehicle routing problem (CVRP), with what a recurring dispatch needs: a hard vehicle limit, a warm start from yesterday's routes, a wall-clock deadline and a separate checker.

## Install

PyPI has wheels for Linux on x86-64 and aarch64, for Python 3.10 or later. The `master` extra adds HiGHS for the VRPDDP route master.

```sh
python -m pip install "vrp-craft[master]"
```

Elsewhere pip builds from source, which needs Rust 1.85 or later and the `sha256sum` tool. To install a tagged revision from GitHub, use `python -m pip install "git+https://github.com/dietmarwo/vrp-craft@v0.7.0"`.

## Solve from arrays

```python
import vrp_craft

points = [(50, 50), (17, 72), (97, 8), (32, 15), (63, 97), (57, 60), (83, 48), (26, 12), (62, 3)]
demands = [0, 5, 4, 8, 3, 1, 9, 7, 2]          # the depot comes first and has demand 0

instance = vrp_craft.Instance.from_coordinates(points, demands, capacity=15)
result = vrp_craft.solve(instance, max_routes=3, seed=1, iterations=400)

print(result.status, result.cost)   # feasible 391
print(result.routes)                # [[1, 4, 5], [7, 3], [8, 2, 6]]
print(result.loads)                 # [9, 15, 15]
```

Routes list customer positions and leave out the depot. Eight customers are few enough for the built-in exact oracle, which confirms the cost:

```python
print(vrp_craft.exact_optimum(instance, max_routes=3)[0])   # 391
```

## Solve a CVRPLIB file with a deadline

```python
instance = vrp_craft.Instance.from_file("X-n101-k25.vrp")
result = vrp_craft.solve(instance, max_routes=26, selector="en", time_limit=1.0)
vrp_craft.write_routes("today.routes", result.routes, result.cost)
```

## Start from yesterday's plan

```python
yesterday, _ = vrp_craft.read_routes("yesterday.routes")
result = vrp_craft.solve(instance, max_routes=26, previous=yesterday, time_limit=0.25)
print(result.warm_start)            # accepted, repaired or rejected
```

Customers that no longer exist are dropped, and new ones are inserted. Give customers stable IDs with the `ids` argument of `Instance.from_matrix` and `Instance.from_coordinates`.

## Check any plan

```python
report = vrp_craft.check(instance, result.routes, max_routes=26, cost=result.cost)
print(report.cost, report.vehicles, report.loads)
```

`check` recomputes coverage, loads, fleet use and cost without using the solver, and raises `RouteError` with the reason if a plan is invalid.

## What else is there

- **Eight threads:** `solve(..., threads=8)` runs eight searches in one call.
- **Packing fallback:** `solve(..., max_routes=K, packing_fallback=True)` tries bounded capacity packing after ordinary starts are exhausted. With eight threads, use the independent strategy.
- **Progress:** `on_incumbent=callback` reports every improved, checked plan.
- **Statuses:** `feasible`, `no_feasible_found` or `proven_infeasible` with the proof.
- **Same plans as the command line:** equal seeds and iteration budgets give the plan that the `ails-rust` tool writes.
- **Typed:** the package ships type stubs.

The [Python API reference](https://github.com/dietmarwo/vrp-craft/blob/main/docs/python-api.md) describes every function, argument and result field.

## Fixed-fleet CVRP limits

One depot, one vehicle capacity, mandatory single-visit customers and one trip per vehicle. For time windows or mixed fleets use the separate `rich` API. This CVRP solver does not split deliveries. The search needs symmetric costs. A search that finds no plan proves nothing; only the status `proven_infeasible` is a proof.

## License

MIT. See the [repository](https://github.com/dietmarwo/vrp-craft) for the references and third-party licenses.
