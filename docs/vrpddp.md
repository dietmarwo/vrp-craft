# Divisible deliveries and pickups

Use the VRPDDP solver when one vehicle can deliver to a customer and another can collect goods from the same customer. The delivery and pickup are each indivisible. The number of vehicles is unrestricted. For fixed-fleet, one-visit CVRP, use the existing [dispatch API](python-api.md).

## Try it from Python

Install with `python -m pip install "vrp-craft[master]"`. PyPI has wheels for Linux on x86-64 and aarch64. Elsewhere pip builds from source, which needs Rust and `sha256sum`. The `master` extra adds HiGHS for recombining complete routes and for exact pricing. The wheel contains the Rust extension. It needs neither Cargo nor an external executable.

```python
from vrp_craft import vrpddp

data = {
    "num_customers": 2,
    "vehicle_capacity": 10,
    "customers": [
        {"id": 1, "delivery_demand": 8, "pickup_demand": 2},
        {"id": 2, "delivery_demand": 2, "pickup_demand": 8},
    ],
    "distance_matrix": [[0, 6, 7], [6, 0, 1], [7, 1, 0]],
}

stats = {}
answer = vrpddp.solve(data, time_limit=0.25, workers=2, seed=41, stats=stats)
assert vrpddp.validate_solution(data, answer) == answer["objective_value"]
print(answer["routes"], stats["cost"])
again = vrpddp.solve(data, time_limit=0.25, warm_start=answer, master=True)
assert again["objective_value"] <= answer["objective_value"]
```

The matrix is symmetric and includes the depot at index zero. All entries are nonnegative integers. Distances come directly from that matrix. Each service quantity is an integer in the closed interval from zero to capacity. IDs run from 1 to n. The route representation uses i for delivery to i and n+i for pickup at i. Both map to the same location. For the example, route `[0, 1, 3, 2, 4, 0]` costs 14. Its loads are 10, 2, 4, 2 and 10. Reversing a consecutive pickup and delivery for the same customer into pickup-first order is forbidden.

The JSON output contains `objective_value`, depot-wrapped `routes` and `routes_detailed`. The validator recomputes cost from the matrix, walks the load, checks each expanded service exactly once and verifies every detailed record. A warm start must use the same expanded IDs and be feasible for this precise instance. A routes-only warm start is sufficient. Invalid supplied data raises an exception.

## Native iterated local search

Release 0.6.0 adds more opt-in strategies to the table below: constructed
starts (`warm_*`, see [warm starts](vrpddp-warm.md)), population search
(`population*`, see [population search](vrpddp-population.md)) and
`dual_elite`. None of them has beaten `dual` reliably so far.

Release 0.5.0 adds a second, experimental search: a Rust port of the iterated
local search of PyVRP 0.14.1 for this problem. Choose it with `strategy`. The
default, `"classic"`, runs the original search unchanged. The installed
package has no PyVRP dependency. PyVRP is needed only to rerun the
comparisons in [the replay guide](../benchmarks/vrpddp_parity/README.md).

```python
from vrp_craft import vrpddp

info = {}
answer = vrpddp.solve(data, workers=2, seed=530, strategy="dual",
                      time_limit=1.0, stats=info)
assert vrpddp.validate_solution(data, answer) == answer["objective_value"]
for worker in info.get("ils_workers", []):
    print(worker["mode"], worker["cost"], worker["iterations"])
```

| Python strategy | Rust `Strategy` | Workers | Search |
|---|---|---:|---|
| `classic` | `Classic` | 1 or more | Existing search, unchanged default |
| `joint` | `Joint` | 1 | Delivery immediately followed by pickup at the same customer |
| `separate` | `Separate` | 1 | Independently assignable pickup and delivery activities |
| `dual` | `Dual` | 2 | Independent joint and separate searches on a shared clock |
| `dual_elite` | `DualElite` | 2 | Joint and separate searches exchanging compatible checked covers |
| `joint_classic` | `JointClassic` | 2 | Joint search alongside one classic worker |
| `separate_classic` | `SeparateClassic` | 2 | Separate search alongside one classic worker |
| `population` | `Population` | 2 | [Split-aware population and separate search](vrpddp-population.md) |
| `population_joint` | `PopulationJoint` | 2 | Full population with an uninterrupted joint trajectory |
| `population_inherit` | `PopulationInherit` | 2 | Inheritance, decoding and descent |
| `population_relink` | `PopulationRelink` | 2 | Adds path relinking |
| `adaptive` | `Adaptive` | 2 | Narrower neighborhoods and earlier penalty adjustment |

Pass the matching `workers` count; any other count raises `ValueError`. On
the command line use, for example, `vrpddp --strategy dual --workers 2`. The
Rust-only executable and an external executable passed as `binary` support
only `classic`. From Rust call
`solve_with_strategy(&instance, &options, warm, Strategy::Dual)` for a
standard `Outcome` or `solve_traced` for an additional vector of ILS
diagnostics. A paired run starts exactly one additional worker. The `dual_elite` workers exchange checked covers. The other paired
strategies search independently. For Python time allocation, see the
[cooperative profiles](cooperative-routing.md#comparing-cooperative-search-profiles). The original `cooperate` option applies to the
multiworker classic solver. The optional route master can combine checked
routes from both archives after the workers return. Every incumbent cover is
checked before it can replace the independent safety solution.

The joint restriction is useful for small demands. Heavy customers can
benefit from splitting the visits. Separate activities have no additional
same-route or precedence constraint. `encode_routes(data, paths, joint=True)`
expands customer IDs. With the default `joint=False`, pass expanded service
IDs. Paths omit depot endpoints. The converter puts an adjacent delivery
before its own pickup, checks the original loads, coverage and distances, and
returns a depot-wrapped, detailed answer. It accepts nonzero diagonal costs
in the input matrix and counts them when visits occur at one location.

Local search uses relocate, swap and tail-exchange moves. Capacity penalties
allow overloaded intermediate states. The late-acceptance controller stores
raw distance and excess terms, so changing a coefficient also changes how
older states are evaluated. Mode-specific reference parameters are pinned to
PyVRP 0.14.1. The adaptive experiment uses 16 and 24 neighbors, a penalty
scaled to depot distance and capacity, and batches of 64 iterations. When the
mean demand per activity exceeds one tenth of capacity it uses two separate
searches with distinct seeds. It remains a distinct experiment.

For reproducible work counts set `time_limit=None` and a finite `iterations`,
disable the optional master and use a fixed seed. The iteration limit applies
per worker. An ILS warm start is a checked safety bound. It does not replace
the randomized reference trajectory. A zero-work call may return no worker
trace. The trace records improving and attempted moves in the order relocate
one, relocate two, swap 1/1, swap 2/1, swap 2/2 and swap tails. Times are
elapsed seconds. A wall-clock run can stop at a different iteration on
different machines. The solver checks its deadline cooperatively. Allow time
for the caller's validation, serialization and output.

**Measurements** (Linux x86-64, CPython 3.12, Rust 1.100, recorded when the
search was added):

- *Fixed work.* With 1,000 iterations and seed 530, both encodings repeat
  PyVRP 0.14.1's trajectory exactly on a 9- and a 200-customer case:
  witnesses, objectives, attempted and accepted moves, penalty batches and
  best events. The package workflow repeats this check on every pull request.
- *Wall clock.* On 96 generated instances with 100 to 200 customers, four
  demand patterns and uniform or clustered locations, `dual` with about 51
  seconds per run was cheaper than the better of a joint and a separate PyVRP
  run on 19 instances, equal on 77 and dearer on none. Its mean cost was
  0.051% lower. The two arms ran in separate waves with slightly different
  elapsed times, so this shows a faithful port, not a better search.
- *Choosing a strategy.* In the same study a solver built on the classic
  search and the route master did better on average than `dual` on the one
  pattern where each customer's delivery and pickup differ strongly, by more
  than 40% of the capacity on average. `dual` did better on average on the
  other three patterns. Compare both on representative instances.

*Move screen.* Before it builds a move, the search computes the exact
distance change of all six operators for a candidate position in one pass. It
runs the operator loop only when one of them could beat the current load
penalties. Almost all positions end there. Answers and counters at a fixed
iteration budget are the same as in 0.6.1. On generated instances with 100
to 199 customers a 51 second run completed 1.8 to 2.2 times the iterations.

The ILS implementation adapts the [upstream search](https://github.com/PyVRP/PyVRP/tree/v0.14.1/pyvrp).
See the [MIT notices](../src/vrpddp/ils/PYVRP-LICENSE.md), which the wheel
includes as a license file.

## Commands

```sh
python benchmarks/vrpddp/generate.py mixed --seed 9187 --output /tmp/matrix.json
vrpddp --instance /tmp/matrix.json --workers 2 --time-limit 5 --seed 41 \
  --master --output /tmp/answer.json --stats /tmp/stats.json

python benchmarks/vrpddp/bands.py --size 100 --capacity 160 --output /tmp/band.json
vrpddp --instance /tmp/band.json --workers 2 --time-limit 50 --seed 41 \
  --master --pricing --output /tmp/answer.json --stats /tmp/stats.json

cargo build --locked --release --bin vrpddp
target/release/vrpddp --instance /tmp/matrix.json --workers 1 --seed 41 \
  --no-time-limit --iterations 500 --output /tmp/rust.json
```

The first command after generation is the installed Python entry point. The second solver is the Rust-only executable. It can export route columns via `--pool PATH --pool-limit 16000`. Python can use the executable with `--binary PATH` when comparing builds. The installed Python default is the in-process binding, which releases the GIL during native search.

## Rust API

```rust
use ails_rust::vrpddp::{solve, Instance, Options};
use std::time::Duration;

fn main() -> Result<(), String> {
    let problem = Instance::new(
        10, vec![8, 2], vec![2, 8],
        vec![vec![0,6,7], vec![6,0,1], vec![7,1,0]],
    )?;
    let options = Options {
        seed: 41, workers: 2, time_limit: Some(Duration::from_millis(250)),
        ..Options::default()
    };
    let run = solve(&problem, &options, None)?;
    assert_eq!(problem.evaluate(&run.best.routes)?, run.best);
    let next = solve(&problem, &options, Some(&run.best))?;
    assert!(next.best.cost <= run.best.cost);
    Ok(())
}
```

`ails_rust::vrpddp::Pricer` exposes the exact pricing step on its own. Rust routes omit both depot endpoints. Use `Instance::evaluate` to validate a complete solution. The fast `route_cost` method checks a single sequence's load, arcs and cost. Full coverage and duplicate detection belong to `evaluate`. Configure `iterations` per worker. For repeatable fixed work set Rust `time_limit: None` or Python `time_limit=None`, a finite iteration count, one worker and no master. A wall-clock budget or cooperative scheduling can change the answer across runs. Zero search time keeps a validated start.

## Search and interpretation

1. Start with one delivery-then-pickup route per customer. Compare a checked warm start, paired savings and separate-service savings. Only an improvement can displace the best solution.
2. Search around a service and its geographic neighbors. Move single services and blocks, exchange and reverse segments, swap route tails, rejoin separated pairs and periodically repartition small groups exactly. Prefix and suffix summaries account for load peaks. Validate new best plans with an independent direct walk.
3. Adjust perturbations when progress stalls. Tabu memory discourages immediate returns. Workers use different seed streams and can exchange better verified plans under a shared clock. Set `cooperate=False` for independent searches.
4. When requested, retain a bounded pool of alternative feasible routes plus the incumbent. Columns with the same services compete on cost. The optional Python master enforces exactly one selected route for each of the 2n services. It runs in a time-bounded child and accepts only checked improvements. A missing solver, timeout or rejected master result leaves the native incumbent available.

Inspect `rust_cost`, `master_cost`, `master_status`, `pool_size`, `iterations` and `elapsed_seconds` in the statistics. An optimal master solves only the retained columns. Local exact repair covers only its selected customers. Neither certifies a global optimum. Use an external deadline margin for interpreter startup, input, pool merging, verification, serialization and termination. This library does not supervise a competition submission.

See [tests and comparisons](../benchmarks/vrpddp/README.md) for the independent small-instance oracle and paired experiments.

## Exact pricing

When every route holds only a few services, the best routes can be found exactly instead of collected from the search. Pass `pricing=True` together with `master=True`, or `--master --pricing` on the command line.

1. **Short search.** The native search runs for 12% of the budget, at most six seconds, and supplies a start and its route pool.
2. **Column generation.** A linear program chooses routes so that every service is covered once. Its dual values price each service. The Rust pricer then finds every route whose cost is below the sum of the prices of its services. Those routes join the linear program, and the loop repeats until no such route exists. The linear program then covers every feasible route, and its value, rounded up, is a lower bound on the cost of any solution. `stats["lower_bound"]` reports it.
3. **Integer masters.** HiGHS solves set-partitioning programs over the routes of lowest reduced cost, 2,500 first, then twice as many each round, starting from the best known solution. A route whose reduced cost exceeds the gap between the best solution and the lower bound cannot improve it. When one master holds every other route and is solved to optimality, its answer is optimal. `master_status` is then `"optimal"`, and the solve returns early.

The pricer is a depth-first search over routes that cannot repeat a service. A dynamic program over the picked-up load and the peak load bounds the best completion of every partial route, allowing repeated services, and prunes the search. Quantities are divided by their common divisor first.

**When it applies.** All quantities positive, at most 255 load levels after that division, and at most 16 services per route, counted as the most deliveries plus the most pickups that fit in a vehicle. Demands from a fifth of the capacity upward qualify. Otherwise `pricing_status` is `"unsupported"` and the plain master runs as without the option. It also needs the native extension and `highspy`.

**Results.** One run per case and budget, seed 41, two workers, on a two-CPU Intel Xeon at 2.30 GHz with Python 3.12.13. The budgets leave the margins of a 60-second and a 10-second external limit. The plain master is the same solve without `pricing`. Lower cost is better.

| Case | Customers | Plain master, 51.75 s | With pricing, 51.75 s | Lower bound | Pricing time to finish |
|---|---:|---:|---:|---:|---:|
| band20-u100 | 100 | 5,665 | **5,657** optimal | 5,642 | 10.0 s |
| band20-c100 | 100 | 3,817 | **3,811** optimal | 3,804 | 11.1 s |
| band20-u199 | 199 | 11,385 | **11,361** optimal | 11,355 | 14.9 s |
| band20-c199 | 199 | 8,522 | **8,482** | 8,472 | 51.4 s |
| band10-u100 | 100 | 5,783 | **5,781** optimal | 5,769 | 10.1 s |
| band10-c199 | 199 | 7,010 | **6,922** | 6,896 | 51.4 s |
| high-60 | 60 | 18,102 | 18,102 optimal | 18,102 | 7.7 s |
| mixed-64 | 64 | 10,377 | 10,407, not supported | — | 44.6 s |

`band20` cases draw each quantity from 20% to 97% of the capacity, `band10` from 10% to 98%. `u` spreads customers uniformly, `c` around a few centres. `high-60` and `mixed-64` come from the original generator with seed 73501. The mixed case has routes too long for the pricer, so both columns ran the plain master and differ by run-to-run variation alone. The exact solve returned the optimum on five of the seven supported cases and stopped as soon as it had. Its bound is within 0.4% of the answer on the other two.

At 6.75 seconds, pricing improved three supported cases, tied one and lost on the three 199-customer cases, by 0.6% to 2.7%. Column generation does not finish there in time, and the search had less of the budget. Use pricing from about 30 seconds. The raw runs are in [`evidence/vrpddp-pricing/`](../evidence/vrpddp-pricing/README.md). Regenerate them with `benchmarks/vrpddp/pricing.py`.

**Bounds and tolerances.** The lower bound and the optimal status rely on the linear solver's tolerances. The bound subtracts one tolerance of 1e-4 per service before rounding up, so that small negative reduced costs cannot make it too high.

## Literature

- [Nagy et al., Transportation Science, 2015](https://doi.org/10.1287/trsc.2013.0501) motivates selective splitting, shift, swap and reactive tabu memory.
- [Polat, Computers & Operations Research, 2017](https://doi.org/10.1016/j.cor.2017.03.009) motivates cooperative variable neighborhood search.
- The pricing step follows the standard column generation scheme for set-partitioning routing models. The implementation here is independent. The published benchmark records have not been reproduced.

## Building the Python distribution

Use a clean Linux checkout, a supported Rust toolchain, Python 3.10+, `sha256sum` and maturin. The existing binding crate depends on the local solver by path. No Rust registry upload is involved.

```sh
python -m pip install 'maturin>=1.9.4,<2' auditwheel
maturin build --release --locked --sdist --interpreter python3 \
  --compatibility manylinux_2_34 --out dist
auditwheel show dist/*.whl
python -m venv /tmp/vrp-wheel-test
/tmp/vrp-wheel-test/bin/python -m pip install --no-index dist/*.whl
/tmp/vrp-wheel-test/bin/python -m unittest discover -s python/tests
```

For x86-64 Linux the candidate targets CPython 3.10+ using the stable ABI and glibc 2.34 or newer. Build and audit a matching wheel on each additional target before distribution. The source distribution uses Cargo's include list to avoid shipping the benchmark corpus. Review the contents and rebuild from the source archive before publishing. A PyPI upload is separate from these local checks.

See [constructed warm starts](vrpddp-warm.md) for two-worker initialization and restart strategies.
