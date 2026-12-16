# Constructed starts for VRPDDP

All eight opt-in strategies require the in-process extension and exactly two workers. They retain checked elite exchange. One worker visits each delivery and pickup together. The other can move the two services independently. The ordinary `dual` strategy keeps a supplied solution as a safety incumbent and still starts both searches randomly. Use `dual_elite` for a compatible supplied trajectory without the constructors below.

## Run

Build and install a wheel from this checkout. Use an instance in the [matrix format](vrpddp.md).

```python
from vrp_craft import vrpddp

stats = {}
result = vrpddp.solve(data, workers=2, strategy="warm_trim",
                      seed=530, time_limit=5.0, stats=stats)
assert vrpddp.validate_solution(data, result) == result["objective_value"]
for worker in stats.get("ils_workers", []):
    print(worker["mode"], worker["warm_started"], worker.get("warm"), worker["cost"])
```

For deterministic work use `time_limit=None` with finite `iterations`. Time-limited runs depend on scheduling. For the CLI use `--workers 2 --strategy warm_trim`. A zero budget can return a checked solution without traces. Constructors and restarts use the same search deadline as descent. The optional route master still has its own reservation.

## Profiles

| Strategy | Construction | Stagnant iterations before reconstruction | ILS neighbor limit |
|---|---|---:|---:|
| warm_nn | Nearest-neighbor tour with optimal cuts in both directions | — | 50 |
| warm_tour | Stronger shared tour search | — | 50 |
| warm_diverse | Independent tour seeds | — | 50 |
| warm_split | Also allow capacity-aware service moves on the separate worker | — | 50 |
| warm_regret | Also reinsert services independently | — | 50 |
| warm_restart | Same, with reconstruction | 1,200 | 50 |
| warm_trim | Reduced construction and fewer restarts | 2,400 | 30 |
| warm_fast | Reduced construction and narrowest search | 4,000 | 18 |

A dash keeps the ordinary long-horizon fallback to the incumbent. Distinct construction seeds encourage different solutions. They can still lead to the same routes. Timed workers can also finish construction at different points.

## Construction and validation

1. Start with the depot's nearest customer. Strong search tests up to seven starts, using up to 16 nearby customers to restrict 2-opt and one- or two-customer block relocation. Try different places to open the cycle, including cuts with small depot detours. Reduced search uses at most three starts and omits the block-relocation pass.
2. For each customer order, calculate the best feasible route boundaries in both directions. With pickups P and peak load M, appending a delivery d followed by pickup p gives peak max(M + d, P + p). Charge every supplied arc including the same-customer diagonal. Optimality is conditional on the paired order.
3. For the separate worker, prioritize paired services near capacity bottlenecks and route ends. Prefix and suffix slack determine feasible insertion cuts on other routes. Strong construction tries up to 64 removals per pass and three passes. Reduced construction tries 20 and one pass. Allow an equal-cost split.
4. Remove a small group of related or scattered customers. Treat the two services as independent insertions, including a new route when permitted. Prefer services with few options, then the largest loss from missing the cheapest cut. Full effort uses regret-3 on up to 25 customers. Reduced effort uses regret-2 on up to 14. A rebuilt initial plan can cost up to 10% more than its predecessor for diversity. The better checked solution remains protected.
5. For initialization, a cheaper compatible external solution takes precedence. Incompatible solutions can still be the final safety incumbent. Validate coverage, service order, every load and the full distance before accepting a trajectory. Only the joint worker requires contiguous delivery–pickup pairs.
6. On stagnation, keep the global and worker incumbents. Clear acceptance history, vary the seed and rebuild. On alternate restarts the separate worker reconstructs from its own search best. If construction fails, resume from the search best. Each timed construction has a local limit of a quarter of remaining search time, capped at 100 ms initially and 40 ms on restart. Deadline polling is cooperative.

## Measurements

`warm_started` indicates that a checked state initialized descent. The `warm` map includes tour calls and completions, initial tour and start costs, a vehicle-order-independent start hash for diagnostics, and applicable split, regret, reconstruction and time-limit counters. Unobserved counters can be absent. `rebuilt` counts completed reconstructions even when they recover the previous cover. Worker cost includes any protected incumbent. Events record published ILS improvements and may omit an intermediate solution saved during construction.

Use the paired benchmark to compare the same instance at two budgets. The benchmark prints a JSON record after each verified call. It includes setup time in the API timing. It cannot certify performance under an external supervisor.

```sh
python -m benchmarks.vrpddp.warm_starts --seconds 2.5 --double --strategies dual dual_elite warm_restart warm_trim warm_fast
```
