# Operational comparator implementations

## Install and verify

From the repository root, use Python 3.12 and the pinned comparator packages. Both adapters run in cold subprocesses, so imports and license initialization use the dispatch budget.

```bash
python3.12 -m venv .venv-comparators
.venv-comparators/bin/python -m pip install -r benchmarks/operational/comparator-requirements.txt
.venv-comparators/bin/python -m unittest discover -s benchmarks/operational -p test_adapters.py -v
```

The optional packages are independent. If a dependency is missing, its arm records `unavailable`. The Gurobi PyPI package includes a restricted license for non-production evaluation. The evaluation environment accepted 2,000 linear rows and 2,000 variables and returned error 10010 at 2,001 of either. A licensed installation can cover larger models. The adapter records the license failure and the original model dimensions, which depend on fleet policy, demands and compatible customer arcs. [Gurobi restricted license documentation](https://support.gurobi.com/hc/en-us/articles/360051597492-How-do-I-resolve-a-Model-too-large-for-size-limited-Gurobi-license-error)

## Inputs, time and previous routes

Both solvers use today's same depot-first integer matrix, customer IDs, nonnegative indivisible demands and homogeneous fleet. All customers are mandatory. Each nonempty route starts and ends at the depot and represents one vehicle. Travel cost includes both depot legs, using the supplied matrix direction and rounding. Each vehicle has a hard capacity. `at-most` allows unused fleet slots and `exactly` requires every slot to contain a route.

The runner starts an absolute monotonic deadline before spawning the worker. Loading the instance, projecting previous stable IDs, checking the previous plan, importing the solver, constructing the model, solving, and staging independently checked routes all spend that same budget. Each solve is pinned to one logical CPU. OR-Tools uses its CP search and a single CP-SAT worker setting. Gurobi uses `Threads=1`. The in-process solver limit uses the remaining budget and the parent enforces the cutoff. The Gurobi adapter reserves at most five milliseconds and up to one percent of remaining time to retrieve and stage its final incumbent and bound. Route callbacks can preserve earlier dispatchable results when final process exit exceeds the cutoff.

Warm runs receive the same projected prior-day routes. If the projection is feasible today, each adapter stages it immediately after its solver initialization and submits it as a start. OR-Tools loads indexed customer routes into a complete assignment. Gurobi receives a full MIP start containing selected and unselected arcs, running loads and zero-demand order values. An incomplete or infeasible projection falls back to cold search within the same clock. The separate `repair` arm measures deterministic repair of such projections. Reported time to first improvement compares against the checked warm objective when present. [OR-Tools Routing Tasks](https://developers.google.com/optimization/routing/routing_tasks)

## OR-Tools Routing

The routing manager uses one slot per available vehicle, capped by the number of customers under `at-most`. The capacity dimension has zero slack, a fixed zero starting load and the same hard upper bound at every vehicle. Under `exactly`, a second dimension counts customer stops and requires an end count of at least one per vehicle, including routes containing only zero-demand stops. No customer disjunctions are defined. The objective uses only the supplied matrix arc costs. The callback reads full successive improving assignments. `ROUTING_FAIL` records search failure, and `ROUTING_INFEASIBLE` records a solver proof. Routine Routing runs report checked incumbents with the solver status. [OR-Tools Routing Options](https://developers.google.com/optimization/routing/routing_options)

| Configuration | First solution | Local search |
| --- | --- | --- |
| `insertion_gls` | Parallel cheapest insertion | Guided local search |
| `savings_gls` | Savings | Guided local search |
| `insertion_tabu` | Parallel cheapest insertion | Tabu search |

## Gurobi model

The supplied formulation is `directed-arcs-load-mtz-zero-demand-order-v1`. It uses directed binary arc decisions \(x_{ij}\) and integer cost coefficients \(c_{ij}\). The objective is \(\min\sum c_{ij}x_{ij}\). Self-arcs and customer-to-customer arcs with \(d_i+d_j>Q\) are omitted. Each customer has exactly one selected incoming and outgoing arc. At the depot, departure and arrival counts agree. Departure count equals \(K\) under `exactly`. Under `at-most` it lies between \(\max(1,\lceil\sum_i d_i/Q\rceil)\) and \(K\) on days with customers.

Each customer has a cumulative load variable \(d_i\leq u_i\leq Q\). Every customer arc imposes

\[
u_j \geq u_i+d_j-Q(1-x_{ij}).
\]

On a selected path from the depot this bounds total load by \(Q\), and summing along any selected customer cycle with positive total demand produces a contradiction. Among the \(Z\) zero-demand customers, add order variables \(1\leq p_i\leq Z\) when \(Z>1\). Each ordered pair of distinct zero-demand customers imposes

\[
p_j \geq p_i+1-Z(1-x_{ij}).
\]

This removes all-zero customer cycles. Together, the two sets of inequalities force every customer route to connect to the depot. The formulation uses continuous auxiliary variables and no lazy constraints. The Gurobi gap tolerances are zero. The adapter records the checked incumbent, solver bound, relative gap, status, model size and node count where available. A checked zero objective with a zero bound has gap zero. Bounds recorded during search survive when the enclosing cutoff interrupts final status collection. [Gurobi callback codes](https://docs.gurobi.com/projects/optimizer/en/current/reference/numericcodes/callbacks.html)

| Configuration | Gurobi parameter |
| --- | --- |
| `balanced` | `MIPFocus=0` |
| `feasibility` | `MIPFocus=1` |
| `bounds` | `MIPFocus=3` |

The tiny oracle enumerates customer permutations and route breaks and agrees with Gurobi on 17 directed microinstances. The set includes a cheap disconnected cycle of zero-demand stops, zero objective, both fleet policies and bins that are infeasible even though their aggregate capacity suffices. The archive utility exports the same formulation once per distinct instance hash and fleet policy. The external index maps each case to its model, checksum and model dimensions. Model export runs offline.

```bash
.venv-comparators/bin/python benchmarks/operational/archive_gurobi.py \
  MANIFEST.json OUTPUT_DIRECTORY --config bounds
```

## Validation selection

All six configurations were run at a one-second cutoff on each of the 24 synthetic selection cases, with both starts and seed 10001, for 288 timed runs. Runs for a case shared a CPU, and their order was shuffled deterministically. On an AMD EPYC 9V45, four pinned CPUs completed the sweep in 58 seconds elapsed, using 0.0274 OR-Tools and 0.0317 Gurobi subprocess hours. The Rust checker verified 2,508 staged incumbents. The largest Gurobi models used 840 variables and 815 rows, and all 144 Gurobi trials had license coverage. Validation included four proved-infeasible cases for status checks. Selection ranked configurations by eligible feasible incidence, then by mean checked cost relative to the best configuration on common feasible pairs. Ties used the predeclared configuration order.

Of the 40 eligible case/start pairs, `insertion_gls` was feasible on 36, tied on coverage with the other OR-Tools settings and ranked first on checked cost. The two stress instances it missed also invalidated the previous plan. Gurobi `bounds` was feasible on 40, followed by `balanced` on 38 and `feasibility` on 37. The frozen finalists were `insertion_gls` and `bounds`. The raw archive in `evidence/operational/comparator-validation/` contains the exact validation worker, Rust checker, input manifest, solver streams and MPS files. The adjacent JSON files record the validation statistics and finalist choices.

```bash
.venv-comparators/bin/python benchmarks/operational/select_comparators.py \
  SELECTION_MANIFEST.json OUTPUT_DIRECTORY --checker target/release/ails-rust --cpus 0,1,2,3
```
