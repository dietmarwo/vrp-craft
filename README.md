<p align="center">
  <img src="docs/images/vrp-craft.png" alt="vrp-craft: fixed-fleet vehicle routing in Rust" width="100%">
</p>

# vrp-craft

**Vehicle routing in Rust with Python bindings.**

**Release 0.7.0** adds `vrp_craft.fixed_route.assign`, an exact minimum-cost boarding assignment for supplied shuttle trips ([guide](docs/fixed-route.md)). It is an opt-in Python function; the Rust solver and every existing function are unchanged. See the [changelog](CHANGELOG.md).

**Release 0.6.2** made the VRPDDP iterated local search 2.1 to 2.8 times faster at a fixed iteration budget, with identical answers.

**Release 0.6.1** made VRPDDP pricing, the priced VRPDDP master, rich routing and dial-a-ride faster.

**Release 0.6.0** added opt-in experiments; every default is unchanged.

- **VRPDDP constructed starts.** Tour construction with optimal route cuts, selective splitting, regret insertion and restarts. See the [warm-start guide](docs/vrpddp-warm.md).
- **VRPDDP population search.** Route inheritance, bidirectional path relinking and exact local repair with two workers. See the [population guide](docs/vrpddp-population.md).
- **Cooperative VRPDDP search, a shared route pool and dial-a-ride.** `vrpddp.solve_cooperative`, `vrp_craft.route_pool` and a continuous-time dial-a-ride solver, `vrp_craft.darp`. See [cooperative routing](docs/cooperative-routing.md).

In the measurements so far none of the new VRPDDP strategies beats `strategy="dual"` reliably; see the changelog.

**Rich routing.** Release 0.4.0 adds [rich routing](docs/rich.md), a separate model that combines hard time windows, a finite heterogeneous fleet, required arcs and robust delivery capacity. Use `vrp_craft.rich` or `ails_rust::rich`. A bounded heuristic and, for up to 12 tasks, an exact solver run without external solvers.

**Divisible deliveries and pickups (VRPDDP).** A customer can receive goods on one route and return goods on another. Release 0.3.0 adds a search, a route master and, for short routes, exact pricing with a certified lower bound. Release 0.5.0 adds an opt-in second search, a Rust port of PyVRP's iterated local search, selected with `strategy="dual"` and similar; the original search stays the default. See the [VRPDDP guide](docs/vrpddp.md) for `vrp_craft.vrpddp`, the `vrpddp` executable and `ails_rust::vrpddp`.

```sh
python -m pip install "vrp-craft[master]"
```

## Fixed-fleet CVRP

vrp-craft is a Rust port of the AILS-II metaheuristic for the capacitated vehicle routing problem (CVRP), together with the four removal heuristics published for AILS-AHD (seed, PFD, DDD and EN). The port is verified move by move against the Java reference. On top of it sits what a recurring dispatch operation needs: a hard vehicle limit, reoptimization from yesterday's routes, a wall-clock deadline, and a separate checker that recomputes cost, load, coverage and fleet use for each plan.

The crate has no third-party Rust dependencies. The repository is named `vrp-craft`; the Cargo package and command-line tool keep their tested name, `ails-rust`. The Python package is `vrp_craft`; its bindings are a separate crate that adds PyO3.

- **Solver.** AILS-II with the baseline removal rule, the four published selectors, and two frozen finalists from this project's own experiments (`designed` and `tuned`).
- **Fixed fleet.** At most K or exactly K nonempty routes, enforced in construction, repair, local search and incumbent acceptance.
- **Warm starts.** Yesterday's plan is projected onto today's customers by stable ID, then accepted, repaired or rejected.
- **Checker and oracle.** An independent route checker, plus an exhaustive optimum for instances of up to eight customers.
- **Eight threads.** With `--threads 8`, one process runs eight searches on a shared instance under one deadline and returns one checked plan.
- **Faster repair, opt-in.** The `repair-candidate` build feature speeds up capacity repair. At equal work it returns byte-identical plans.
- **Nearly full fleets, opt-in.** `--packing-fallback` tries bounded demand packing when ordinary construction runs out of restarts. See [When the fleet is nearly full](#when-the-fleet-is-nearly-full).
- **Python.** The `vrp_craft` package calls the solver in-process, from a file or from arrays, and returns the same plans as the command line.
- **Evidence.** Java/Rust differential harnesses, public CVRPLIB runs, a held-out synthetic dispatch benchmark against OR-Tools Routing and Gurobi, two eight-thread studies, a [comparison with OR-Tools and HiGHS](evidence/open-source-comparison/README.md) at one and eight threads, and a [qualification of the packing fallback](evidence/packing/README.md). The raw records for stages 0–7 are in the repository. The later studies include their logs and summaries; the packing study also includes its scored trial journal. The raw event streams of the later studies are kept separately.

## Quick start

You need Rust 1.85 or later and the `sha256sum` tool on your `PATH`, which the build uses to fingerprint the compiled selector candidates. It is standard on Linux; on macOS it comes with GNU coreutils. Solving and checking need nothing else at run time.

```sh
git clone https://github.com/dietmarwo/vrp-craft
cd vrp-craft
cargo build --locked --release

model=vendor/ails-java/data/E-n22-k4.vrp
target/release/ails-rust solve "$model" --selector en --exact-routes 4 --seed 41 --iterations 30 > routes.txt
target/release/ails-rust check "$model" routes.txt --exact-routes 4
```

The second command prints `verified cost=375 vehicles=4`. The solver writes the plan to standard output and one line of diagnostics to standard error.

A route file starts with `AILS-ROUTES 1 external-ids`, followed by one `route VEHICLE_ID CUSTOMER_IDS...` line per vehicle and a final `cost VALUE` line. Customer lists leave out the depot; the checker adds both depot legs.

## Using eight threads for a dispatch

One fixed-fleet solve can run eight searches in a single process. Build the release binary as above. The example gives each worker an independent EN search and the whole dispatch a one-second deadline.

```sh
solver=target/release/ails-rust
model=vendor/ails-java/data/E-n22-k4.vrp
out=$(mktemp -d)
"$solver" solve "$model" --max-routes 4 --seed 41 --threads 8 \
  --strategy independent --selector en --time-ms 1000 \
  --incumbents "$out/events" --parallel-stats "$out/stats.json" > "$out/routes"
"$solver" check "$model" "$out/routes" --max-routes 4
```

- **Serial stays the default.** Without `--threads 8`, the CLI and the library behave as before.
- **Shared data, private searches.** The calling thread searches alongside seven scoped threads. All eight share the instance, the costs and the neighbor lists. Routes, random streams and adaptation are private to each worker.
- **Budgets.** `--iterations` and `--restarts` apply to each worker. `--time-ms` is one deadline for the whole dispatch, including loading the model.
- **Reproducibility.** With `independent` and an iteration budget, the final plan is the same on every run. With a time budget, thread scheduling can change the result and the order of incumbent events.
- **Requirements.** The only accepted thread count is eight, and a fleet option is required.
- **Strategies.** `independent` is the default and the one that was qualified. The others are experimental. `diverse` and `portfolio` cost slightly more than `independent` in selection. `portfolio-alternate` and `cooperative` were only screened during development.

The [eight-thread qualification](evidence/parallel8/README.md) compared eight independent EN workers in one process with eight concurrent copies of the serial EN solver on the same eight CPUs:

- Both returned checked routes on all 120 primary one-second trials.
- The single process needed 82.8% less peak memory (21.7 against 126.5 MiB of sampled proportional set size).
- Its mean cost was 0.088% lower, with a 95% interval that includes zero.
- Two of the eight small-day latency checks exceeded the 2 ms tail allowance. Both were warm starts with an at-most fleet.

The comparison does not measure speedup over a single thread. The [benchmark guide](benchmarks/parallel8/README.md) has the reproduction commands, and the [plan](benchmarks/parallel8/protocol.md) has the questions and gates that were fixed in advance.

**When to use eight threads.** For short dispatches, one thread is the better default. The [comparison at one and eight threads](evidence/open-source-comparison/README.md) found:

- **Small days:** the same cost at both settings on all 120 feasible trials at one second. The first checked plan arrived after a median 4.7 ms with one thread and 16.6 ms with eight.
- **Tight fleets:** eight workers can find a start where one runs out of restarts. On X-n101-k25 with 25 vehicles, one thread found no plan on any of three seeds and eight workers found one on two.
- **Larger days:** on 100 and 250 customers, eight threads cost 8.3% more on average, with a median of 0.43%. Two runs that never improved their first plan account for most of the mean. They are among the results [marked for a recheck](evidence/open-source-comparison/recheck.md).

### Faster repair for eight-thread runs

On the two largest routine instances, repair during search took about 62% of worker time. The `repair-candidate` build feature replaces that scan with a faster one. It keeps ordered lists of overloaded and under-capacity routes, computes the eligible neighbor positions once per changed route, and ranks candidate moves through stable slots. The algorithm, fleet policy, seeds and checker are unchanged.

```sh
cargo build --locked --release --features repair-candidate --bin ails-rust
```

The command line stays the same. The [repair study](evidence/repair8/README.md) compared this build with the previous eight-thread build on 20 reserved X instances:

- **Same plans at equal work.** All 400 matched fixed-work pairs produced identical route bytes and identical work counters for all eight workers.
- **Less time.** End-to-end elapsed time fell by 41.5% (95% interval 33.3 to 48.9). Repair time fell by 51.7% (45.4 to 57.6).
- **Slightly cheaper plans at a deadline.** At one second, both builds returned checked plans in all 100 pairs. Mean cost was 0.53% lower with the feature (0.28 to 0.81), because the workers complete more iterations. In 11 of the 100 pairs the cost was higher, by at most 0.26%.
- **Memory and latency.** Peak memory rose by at most 4.7%. All eight small-day latency checks passed.

The feature is off by default, so that deploying it is an explicit choice. The study used one eight-CPU Linux host and Rust 1.90.0, and it measured eight-thread runs only. The [repair benchmark guide](benchmarks/repair8/README.md) describes the checks, the research switches and the replay commands.

## When the fleet is nearly full

On a tightly packed instance, ordinary construction can use up its restarts without finding a feasible start, and the solve ends with exit code 3. With `--packing-fallback`, a worker that reaches this point with time left tries up to two bounded demand-packing passes. Each route starts with the heaviest remaining demand, and a distance-ordered subset sum fills the remaining capacity. A complete candidate goes through the same checker as every other plan, and the search then continues as usual.

```sh
target/release/ails-rust solve benchmarks/public/data/X-n101-k25.vrp --max-routes 25 \
  --selector en --seed 31001 --time-ms 990 --packing-fallback --incumbents events.txt > routes.txt
```

The option is off by default. It needs a fleet option and works serially or with `--threads 8 --strategy independent`. In Python, pass `packing_fallback=True`. Each worker is limited to 65,536 states, 2 million transitions, 4 million other counted operations and 8 MiB of extra buffers. A miss is not a proof of infeasibility.

The [qualification](evidence/packing/README.md) compared three policies in 5,472 timed trials on a newly drawn synthetic cohort. A is standard dispatch with eight restarts. B allows up to one million restarts within the same deadline. C adds the fallback after eight restarts. The table counts trials with a checked plan before the deadline:

| Feasible workload | Trials per arm | A | B | C |
|---|---:|---:|---:|---:|
| Tight fleet, cold start | 1,152 | 740 | 867 | 1,152 |
| Tight fleet, warm start | 288 | 288 | 288 | 288 |
| Loose fleet, cold start | 288 | 288 | 288 | 288 |

- **Where it helps.** All 285 extra plans against B came on cold days with 0–0.1% fleet slack, at 100, 250 and 500 customers. C lost none of the plans that A or B found. The impossible controls received no plan and no false proof.
- **Primary test.** At most K routes, one thread, one second: 144 timely plans for C, 103 for B and 89 for A. The gain over B was 28.5 percentage points (95% interval 16.7 to 41.7).
- **Cost.** The fallback is mainly a way to get a feasible plan. On all shared successes, the mean final saving against B was 1.64% and the median was zero.
- **Read the incumbent stream.** In the primary test, 9 of C's 144 timely plans had no checked normal exit before the cutoff. A caller with a hard deadline should keep the cheapest checked plan from `--incumbents` or `on_incumbent` rather than wait for the process to end.
- **Do not commit to the first plan.** With eight workers, the first published plan was more than 5% costlier than the control's first plan in nine comparisons. Each time, a better plan followed within 1.18 ms.
- **Scope.** One AMD EPYC 9V45 host, Rust 1.90.0 and one synthetic cohort. No operator workload was measured.

A second, independent option, `--initial-publication moves`, offers checked improvements during the initial local search. On X-n573-k30 at one second it shortened the median time to the first improvement from about 257 ms to 20 ms ([publication checkpoint](evidence/packing/publication.md)). It is also off by default and was not tested together with the fallback. The [experiment guide](benchmarks/packing/README.md) describes the Rust API, the limits and the replay commands.

## Command line

```text
ails-rust solve INSTANCE [options]
ails-rust check INSTANCE ROUTES [--max-routes K | --exact-routes K] [--unrounded]
ails-rust candidate-info | candidate-source | candidate-check [designed|tuned]
```

`INSTANCE` is a CVRPLIB file with coordinates or an explicit matrix.

| Solve option | Behavior |
|---|---|
| `--selector NAME` | `baseline` (default) is the AILS-II sequential/concentric removal. `seed`, `pfd`, `ddd`, `en`, `designed` and `tuned` replace the removal rule and share the same repair, local search and acceptance engine. |
| `--max-routes K` | At most K nonempty routes. Unused vehicles cost nothing. |
| `--exact-routes K` | Exactly K nonempty routes. |
| No fleet option | Flexible AILS-II fleet. Capacity repair may open extra routes within the reference bound. |
| `--iterations N` or `--time-ms N` | Iteration budget (default 1,000) or wall-clock budget in milliseconds. |
| `--seed N` | Random seed, default 0. Equal seeds and iteration budgets give identical plans. |
| `--unrounded` | Unrounded Euclidean distances. Pass the same option to `check`. |
| `--previous ROUTES` | Start from an earlier plan. Requires a fleet option. |
| `--restarts N` | Extra fresh constructions if no feasible start is found, default 8. Requires a fleet option. |
| `--packing-fallback` | After the ordinary starts are used up with time left, try up to two bounded demand-packing passes. Requires a fleet option; with eight threads, the `independent` strategy. Off by default. |
| `--initial-publication MODE` | `off` (default), `sweep`, `moves` or `routes`. Offer checked improvements during the initial local search. Requires a fleet option. |
| `--incumbents FILE` | Write each checked incumbent as it is found. Requires a fleet option. |
| `--write-projection FILE` | Write the projected start derived from `--previous`. |
| `--selector-params NAME=VALUE,...` | Override the constants of a published selector. See the [candidate guide](candidates/README.md). |
| `--threads 8` | Run eight workers in one process. Requires a fleet option. The selector defaults to `en` in this mode. |
| `--strategy NAME` | With eight threads: `independent` (default), `diverse`, `portfolio`, `portfolio-alternate` or `cooperative`. The two portfolios choose their own selectors and reject `--selector`. |
| `--cooperation-base NAME` | Starting strategy for the experimental `cooperative` search, which requires `--time-ms`. |
| `--portfolio-rotation N` | Development only. Rotate the selector assignment of workers 1–7 by 0 to 6 slots. |
| `--parallel-stats FILE` | Write per-worker and dispatch diagnostics as JSON. |
| `--parallel-profile` | Add detailed phase timing to the diagnostics. Use with `--parallel-stats`. |

`--incumbents`, `--write-projection` and `--parallel-stats` refuse to overwrite an existing file, so that a rerun cannot destroy earlier results.

| Exit code | Meaning |
|---:|---|
| 0 | A feasible, checked plan was written. |
| 2 | Invalid input or an execution error. |
| 3 | No feasible plan was found within the budget. This is not a proof of infeasibility. |
| 4 | Infeasibility was proved directly, for example a demand above capacity or total demand above fleet capacity. |
| 5 | A compiled `designed` selector violated its contract. The run has no result. |

### Build features

| Cargo feature | Effect |
|---|---|
| None (default) | The serial solver and eight-thread dispatch with the original repair scan. |
| `repair-candidate` | The selected repair changes, fixed at compile time. Same plans at equal work, in less time. |
| `repair-experiments` | Research build. The `REPAIR_MASK` environment variable switches each of the 20 repair experiments on or off for a process. |
| `repair-profile` | Adds repair counters, timers and state capture to eight-thread solves, and builds the `repair_replay` binary. Includes `repair-experiments`. The diagnostics add overhead, so do not use this build for timing. |
| `move-replay` | Records applied moves in the `replay` binary for the Java parity harness. |

## Reoptimizing yesterday's routes

```sh
target/release/ails-rust solve "$model" --max-routes 4 --selector ddd \
  --previous routes.txt --time-ms 250 \
  --write-projection projected.txt --incumbents incumbents.txt > next-routes.txt
```

The previous plan uses the same external customer IDs as today's instance. Projection keeps the earlier route order, drops customers that no longer appear and lists new customers as unassigned. Costs and loads are recomputed from today's data. The diagnostics report the start as `accepted`, `repaired` or `rejected`; a rejected start falls back to fresh constructions. A previous plan that repeats a customer or lists the depot is also reported as `rejected`.

With `--time-ms`, reading the instance and setup count against the deadline. The solver keeps the last incumbent that was found and checked in time. Deadline checks happen at cooperative points in the search, and instance setup itself is not interruptible, so setup on a very large instance can outlast a short budget.

## Using it from Python

The `vrp_craft` package is built with [PyO3](https://pyo3.rs). PyPI has wheels for Linux on x86-64 and aarch64, for Python 3.10 or later. Elsewhere pip builds from source, which needs Rust 1.85 or later and `sha256sum`.

```sh
python -m pip install vrp-craft
```

From a checkout, `python -m pip install .` does the same.

```python
import vrp_craft

instance = vrp_craft.Instance.from_file("vendor/ails-java/data/E-n22-k4.vrp")
result = vrp_craft.solve(instance, exact_routes=4, selector="en", seed=41, iterations=30)
print(result.status, result.cost, result.vehicles)    # feasible 375 4

report = vrp_craft.check(instance, result.routes, exact_routes=4, cost=result.cost)
print(report.loads)                                   # [5600, 5900, 5400, 5600]
```

- **Arrays.** `Instance.from_matrix` and `Instance.from_coordinates` build a problem from Python data, with stable customer IDs if you pass `ids`.
- **Same plans.** At equal seeds and iteration budgets, `solve` returns exactly the plan that `ails-rust solve` writes. The package tests compare the two.
- **Same features.** Fixed and flexible fleets, warm starts with `previous`, deadlines with `time_limit`, eight threads with `threads=8`, progress through `on_incumbent`, the checker and the exact oracle.
- **Statuses, not exit codes.** `result.status` is `feasible`, `no_feasible_found` or `proven_infeasible`, the last with its proof.

The [Python API reference](docs/python-api.md) describes every function, argument and result field. The [package page](python/README.md) has more examples.

## Using the library

```toml
[dependencies]
ails-rust = { git = "https://github.com/dietmarwo/vrp-craft" }
```

```rust
use ails_rust::checker::Fleet;
use ails_rust::dispatch::{solve_dispatch, DispatchConfig};
use ails_rust::engine::{Budget, EngineConfig};
use ails_rust::instance::Instance;
use ails_rust::selectors::Selector;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let model = Instance::read("vendor/ails-java/data/E-n22-k4.vrp", true, 100)?;
    let config = DispatchConfig {
        engine: EngineConfig {
            seed: 41,
            budget: Budget::Iterations(30),
            selector: Some(Selector::En),
            ..Default::default()
        },
        fleet: Fleet::AtMost(4),
        max_restarts: 8,
    };
    let run = solve_dispatch(&model, &config, None, |incumbent| {
        println!("cost {} at iteration {}", incumbent.cost, incumbent.iteration);
    })?;
    println!("status {:?}", run.status);
    Ok(())
}
```

The [library guide](docs/internal-api.md) describes the entry points, result fields and timing rules.

## What the experiments established

The first five rows come from the [complete implementation and verification log](docs/complete-log.md) for stages 0–7. The next two come from the [eight-thread log](evidence/parallel8/README.md) and the [repair log](evidence/repair8/README.md), the next from the [comparison with OR-Tools and HiGHS](evidence/open-source-comparison/README.md), and the last from the [packing qualification](evidence/packing/README.md). Each log also records how its figures were measured.

| Question | Recorded result |
|---|---|
| Does the port match the reference? | At equal iteration counts, seeded Java AILS-II and Rust returned the same objective on all 110 public instances (100 X, ten AGS) at seed 17. Step-by-step replays matched on every compared record, including 16,811 applied moves in the baseline replay. |
| How fast is it relative to Java? | In the routine paired runs, Java setup plus search took 4.03 times as long as Rust for the same 25 iterations on one host. |
| Did a newly designed selector beat parameter tuning? | No. On the synthetic held-out fixed-fleet workload, the designed and the parameter-tuned selector returned identical checked costs on all 400 mutually feasible one-second trials. On the ordinary recurring days, the published selectors and the AILS-II baseline matched those costs as well. |
| How does it compare with general solvers at a one-second deadline? | On 12 ordinary synthetic days with 14 to 24 customers, mean route cost was 4.07% lower than Gurobi from a cold start (95% interval 1.25 to 7.11) and 3.60% lower from a warm start (0.78 to 7.18). Against OR-Tools Routing the differences were −0.12% cold and +0.45% warm, with intervals that include zero. At 10 and 60 seconds on the prespecified case, all four solvers returned the same cost and Gurobi proved it optimal. |
| How soon is a checked plan available? | Median time to the first independently verified plan, including process start, was 5.89 ms cold, against 61.43 ms for Gurobi and 95.64 ms for OR-Tools Routing. |
| Is one eight-thread process as good as eight solver processes? | On 24 reserved X instances at one second, both returned checked plans in all 120 trials. The single process used 82.8% less peak memory. Its mean cost was 0.088% lower (95% interval −0.011 to +0.240), which does not establish a quality gain. Two of eight small-day latency checks exceeded the allowance. |
| Does the faster repair pay off with eight threads? | On 20 reserved X instances, the `repair-candidate` build returned identical plans in all 400 fixed-work pairs and cut elapsed time by 41.5% (33.3 to 48.9). At a one-second deadline its mean cost was 0.53% lower (0.28 to 0.81). All 14 merge gates passed. |
| How does it compare with open-source solvers at one and eight threads? | Against OR-Tools Routing and a HiGHS arc model, vrp-craft most often had a checked plan by the deadline; the counts are in the table below. On the small days it tied OR-Tools in cost on 109 of 114 shared trials at one thread and on 108 of 114 at eight. Only HiGHS proved the infeasible days infeasible. |
| Does a packing fallback help when the fleet is nearly full? | On tight synthetic days with a cold start, the fallback returned a checked plan in time in all 1,152 trials, against 867 with up to one million restarts and 740 with standard dispatch, and it lost none of their plans. In the primary one-thread, one-second test the gain over extra restarts was 28.5 percentage points (16.7 to 41.7). Warm starts and loose fleets needed no fallback. |

The dispatch results come from four small synthetic series and a size-limited Gurobi license. They show that the routing search works at a short deadline. They do not show that changing the selector code helps, and they are no basis for replacing a production solver. The two eight-thread studies ran on eight logical CPUs of one Linux host, with public X instances and synthetic dispatch days. They compare eight-thread configurations with each other, not with a single thread, OR-Tools or Gurobi.

### Against OR-Tools and HiGHS

The [comparison](evidence/open-source-comparison/README.md) ran vrp-craft with the `repair-candidate` build, OR-Tools Routing 9.15 and a compact arc model in HiGHS 1.16.1, each at one and at eight threads, in 1,368 timed trials. Every plan was checked independently, and only plans checked before the deadline count. The table gives the number of trials with such a plan.

| Workload | Trials | vrp-craft 1 | vrp-craft 8 | OR-Tools 1 | OR-Tools 8 | HiGHS 1 | HiGHS 8 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Small feasible days, 1 s | 120 | 120 | 120 | 114 | 114 | 72 | 70 |
| Larger recurring days, 1 s | 36 | 36 | 36 | 12 | 12 | 6 | 6 |
| Public E and X, 1 s | 24 | 21 | 23 | 15 | 12 | 3 | 3 |
| Public E and X, 5 s | 24 | 21 | 23 | 15 | 15 | 5 | 4 |

- **Cost on shared successes.** On the small days vrp-craft and OR-Tools were within 0.1% on average. On the larger recurring days vrp-craft was cheaper in all 12 shared trials at each setting. On the six X cases at five seconds, serial vrp-craft was cheaper than OR-Tools in all nine shared trials, by 4.7% on average.
- **Proofs.** HiGHS proved all 24 infeasible control trials per setting, and the optimum of E-n13-k4 in all six five-second runs. The route heuristics prove nothing.
- **Setup of the comparison.** The eight-thread OR-Tools runs are eight independent Routing models in one process. HiGHS solves one mixed-integer model with one or eight threads. A different formulation or a longer budget could change the HiGHS results.
- **Scope.** Three seeds, one virtual machine and a selected set of cases. This is too little for a general ranking. The harness and the C++ adapters are not in the repository.
- **Open point.** A [recheck](evidence/open-source-comparison/recheck.md) of vrp-craft alone on another host confirmed the X-n101-k25 result. On X-n573-k30 at one second it found about 51,500 where the comparison reports 77,915, so the X cost averages that include this case need a repeat.

**Not yet measured:** real historical dispatch days with an agreed deadline and minimum worthwhile saving, the full paper-duration public benchmark, and the 1,000-proposal design campaign. The importer and runner for real days are included; see the [historical input contract](benchmarks/operational/operator-input.md).

## Reproducing the evidence

The complete qualification needs Linux, Rust 1.85+, JDK 21, Python 3.10+, C and C++ compilers, GNU `patch`, `sha256sum` and `taskset`. It runs offline.

```sh
sha256sum --quiet -c SHA256SUMS      # every file matches the recorded digest
bash scripts/qualify.sh              # stages 0–5: tests, Java differentials, public route audit
cargo test --locked --all-features --all-targets -- --test-threads=1   # adds the eight-thread and repair tests
python3 -m unittest discover -s benchmarks/repair8 -p 'test_*.py'
python3 -m unittest discover -s benchmarks/packing -p 'test_*.py'
bash scripts/qualify-python.sh        # the Python package; needs network access for pip and Cargo
```

The scripts rebuild and test the project and recheck the stored routes. They do not rerun the timed benchmark campaigns; those figures come from the original frozen runs. See the [qualification notes](scripts/README.md). The [packing guide](benchmarks/packing/README.md) adds an untimed constructor sweep over the 100 public X instances and a fixed-work parity check against release 0.1.0.

Each timed study pinned the solver it measured, and the four records refer to four different revisions:

| Record | Pins | Status on this tree |
|---|---|---|
| `evidence/operational/freeze.json` | The serial solver of stages 0–7, commit [`be55b6b`](https://github.com/dietmarwo/vrp-craft/tree/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92), and its deployment binary | Does not match, because the eight-thread work changed `Cargo.toml` and `src/`. |
| `evidence/parallel8/freeze.json` | The first eight-thread revision, before the repair work | Does not match, because the repair work changed 13 of its 61 files. |
| `evidence/repair8/build.json` | The baseline and candidate sources of the repair study, which are those of release 0.1.0 | The packing work, version metadata and the registration of the VRPDDP and rich routing modules changed the source tree. Rebenchmark before quoting timings for this build. |
| `evidence/packing/qualification/freeze.json` | The SHA-256 of the timed executable, built with Rust 1.90.0 from release 0.1.0 plus the packing changes, and of the runner, the input manifest and the schedule | The recorded executable predates the VRPDDP module and the release candidate metadata. |

`bash scripts/qualify-final.sh` runs the stage 6–7 checks and then verifies the first record, so on this tree it stops at the freeze check. To repeat the complete stage 0–7 qualification, run it in a checkout of `be55b6b`, for example `git worktree add --detach ../vrp-original be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92`. Its live OR-Tools and Gurobi adapter tests are skipped unless the packages pinned in `benchmarks/operational/comparator-requirements.txt` and a usable Gurobi license are installed.

The records are historical and stay as they are. A change to `Cargo.toml`, `build.rs` or `src/` is a new solver revision that needs its own timed study before any of the recorded figures apply to it. The eight-thread and repair figures therefore describe release 0.1.0 and earlier revisions. The [eight-thread guide](benchmarks/parallel8/README.md), the [repair guide](benchmarks/repair8/README.md) and the [packing guide](benchmarks/packing/README.md) describe how to run one. The Python bindings are a separate crate under `bindings/python/` with its own lockfile, so they leave the pinned files unchanged. After changing any file, run `bash scripts/update-checksums.sh`.

## Repository layout

| Path | Contents |
|---|---|
| `src/`, `build.rs`, `tests/`, `fixtures/` | Solver library, command-line tool, checker, oracle and tests |
| `bindings/python/`, `python/`, `pyproject.toml` | The PyO3 bindings crate, the `vrp_craft` package with its type stubs and tests, and the package build configuration |
| `candidates/` | The two frozen selector specifications compiled into the default build |
| `vendor/ails-java/`, `reference-binaries/`, `validation/` | Pinned Java AILS-II source, reference JARs, reconstructed selector reference and parity harnesses |
| `benchmarks/` | Public CVRPLIB inputs and runners, the HGS adapter, the synthetic dispatch generator, the operational benchmark, and the eight-thread (`parallel8`), repair (`repair8`) and packing (`packing`) runners |
| `evolution/` | Offline heuristic-design campaign, recorded proposals, replay and parameter tuning |
| `evidence/` | Raw trial records, checked routes, paired analyses and the frozen deployment binary for stages 0–7; logs, gates and summary tables for the two eight-thread studies; the comparison with OR-Tools and HiGHS; the packing log with its scored journal, frozen schedule and reports |
| `scripts/` | Qualification, round-trip and checksum scripts |
| `docs/` | Guides, the implementation plan and the logs |

## Documentation

- [Documentation index](docs/README.md)
- [Python API](docs/python-api.md) · [Python package page](python/README.md)
- [Library guide](docs/internal-api.md) · [Selector reference](docs/selector-reference.md) · [Reference map and known differences from Java](docs/reference-mapping.md)
- [Candidate language](candidates/README.md) · [Heuristic design and replay](evolution/README.md) · [Parameter tuning with fcmaes](evolution/tuning/README.md)
- [Public benchmarks](benchmarks/public/README.md) · [Dispatch benchmark](benchmarks/operational/README.md) · [Evidence guide](evidence/README.md)
- [Eight-thread benchmark](benchmarks/parallel8/README.md) · [Repair benchmark](benchmarks/repair8/README.md)
- [Implementation plan](docs/implementation-plan.md) · [Complete log](docs/complete-log.md) for stages 0–7
- [Eight-thread plan](benchmarks/parallel8/protocol.md) · [Eight-thread log](evidence/parallel8/README.md) · [Repair log](evidence/repair8/README.md)
- [Comparison with OR-Tools and HiGHS](evidence/open-source-comparison/README.md) · [Recheck of two cases](evidence/open-source-comparison/recheck.md)
- [Packing guide](benchmarks/packing/README.md) · [Packing plan](benchmarks/packing/plan.md) · [Packing qualification log](evidence/packing/README.md) · [Publication checkpoint](evidence/packing/publication.md)
- [Changelog](CHANGELOG.md) · [Releasing](RELEASING.md)

## Fixed-fleet CVRP limits

- One depot, homogeneous capacity, mandatory single-visit customers and one trip per vehicle. For time windows or mixed fleets use the separate `rich` API. This CVRP solver does not split deliveries.
- The search needs symmetric costs within the reference objective range. The checker also accepts directed explicit costs.
- A heuristic search that finds no plan proves nothing; only exit code 4 is a proof of infeasibility.
- Timing figures describe fresh-process runs on one host per study, an AMD EPYC 9V45 or 9V74 under Linux. They are not hardware-independent ratios.
- On a tightly packed instance, construction can run out of restarts. With 25 vehicles on X-n101-k25, one thread with the EN selector returns no plan (exit 3) for seeds 31001 to 31003 within the default eight restarts. With `--packing-fallback` all three return a checked plan; see [When the fleet is nearly full](#when-the-fleet-is-nearly-full).
- Eight-thread dispatch accepts exactly eight threads and needs a fixed fleet. It was measured on eight logical CPUs of one Linux host. Speedup over a single thread was not measured.

## References and licenses

vrp-craft is released under the [MIT License](LICENSE).

- **AILS-II.** V. R. Máximo, J.-F. Cordeau and M. C. V. Nascimento, [doi:10.1287/ijoc.2023.0106](https://doi.org/10.1287/ijoc.2023.0106). The Java source at commit [`e631331`](https://github.com/vinymax10/AILS-CVRP/tree/e631331c76f001e652af9895e27f0fd8da8698c0) is vendored unchanged under `vendor/ails-java/` with its own license and author list.
- **AILS-AHD.** Xie et al., [arXiv:2602.23092v2](https://arxiv.org/abs/2602.23092v2). The seed, PFD, DDD and EN selectors follow the listings in that paper. The Java version used for comparison here is a reconstruction from those listings, not an author release.
- **HGS-CVRP.** T. Vidal, [v1.0.0](https://github.com/vidalt/HGS-CVRP/tree/35b32d8e9552074f52444d51ea1fe8aec9055467), included under `benchmarks/public/hgs/upstream/` with its license as a public baseline.
- **PyVRP.** N. A. Wouda, L. Lan and W. Kool, [doi:10.1287/ijoc.2023.0055](https://doi.org/10.1287/ijoc.2023.0055). The VRPDDP iterated local search in `src/vrpddp/ils/` adapts [PyVRP 0.14.1](https://github.com/PyVRP/PyVRP/tree/v0.14.1) under the MIT License; the notices are in [`PYVRP-LICENSE.md`](src/vrpddp/ils/PYVRP-LICENSE.md). PyVRP itself is needed only for the [replay and comparison tools](benchmarks/vrpddp_parity/README.md).
- **Benchmark instances.** The X and AGS sets are distributed by [CVRPLIB](https://galgos.inf.puc-rio.br/cvrplib/).
- **Comparators.** OR-Tools Routing and Gurobi are optional, are not redistributed, and are needed only to rerun the live comparisons of stages 6–7. [OR-Tools 9.15](https://github.com/google/or-tools/releases/tag/v9.15) and [HiGHS 1.16.1](https://github.com/ERGO-Code/HiGHS/releases/tag/v1.16.1) were used through C++ adapters for the open-source comparison.
