# vrp-craft

![Fixed-fleet vehicle routing in Rust](docs/images/vrp-craft.png)

[Complete implementation and verification log](vrp-craft-complete-log.md)

The project includes a native AILS-II solver, the four published AHD selectors (seed, PFD, DDD and EN), fixed-fleet dispatch with previous-day routes, an independent route checker, a tiny exact CVRP oracle and reproducible Java references. The release also includes offline heuristic design, parameter-only tuning and a held-out synthetic dispatch comparison with OR-Tools Routing and Gurobi.

## Quick start

Build with Rust 1.85+ and Cargo. The crate has no third-party Rust dependencies. The release archive includes pinned Java sources and validation JARs with their SHA-256 digests in `reference-binaries/`. Normal Rust solving and checking require no Java runtime.

```sh
cargo build --locked --release
model=vendor/ails-java/data/E-n22-k4.vrp
target/release/ails-rust solve "$model" --selector seed --max-routes 4 --seed 41 --iterations 30 > routes.txt
target/release/ails-rust check "$model" routes.txt --max-routes 4
```

| Solve option | Behavior |
|---|---|
| `--selector baseline\|seed\|pfd\|ddd\|en\|designed\|tuned` | `baseline` is the default AILS-II Sequential/Concentric selection. Each AHD policy changes the removal selector and uses the same repair, local search and acceptance engine. |
| `--max-routes K` | At most K nonempty routes. Unused vehicles incur zero distance. |
| `--exact-routes K` | Require K nonempty routes. |
| No fleet option | Flexible AILS-II fleet policy. Capacity repair can open extra route slots within the reference bound. |
| `--seed N`, `--iterations N`, `--time-ms N` | Set the seed and choose an iteration or wall-clock budget. Defaults are seed 0 and 1,000 iterations. |
| `--unrounded` | Use unrounded Euclidean distances. Pass the same option when checking the plan. |

A route file starts with `AILS-ROUTES 1 external-ids`, followed by `route VEHICLE_ID CUSTOMER_IDS...` lines and `cost VALUE`. Customer lists exclude depot endpoints. The checker adds both depot legs and verifies objective, capacity, customer coverage, vehicle reuse and the supplied fleet policy. Native search requires symmetric costs within its reference objective range. The checker also supports directed explicit costs.

## Previous-day routes and checked incumbents

```sh
target/release/ails-rust solve "$model" --max-routes 4 --selector ddd \
  --previous routes.txt --time-ms 250 --restarts 8 \
  --write-projection projected.txt --incumbents incumbents.txt > next-routes.txt
```

Use a fixed fleet for previous routes, restarts or incumbent/projection output. The previous plan uses stable external customer IDs. Projection retains prior route order and empty slots, drops absent customers and lists new customers as unassigned. Current-day costs and loads are recomputed. The solver reports the start as accepted, repaired or rejected. A rejected or stalled start can fall back to bounded fresh constructions.

The solver emits the first independently checked feasible incumbent and later strictly better checked incumbents. For timed dispatch the CLI charges file reading and setup to the deadline and retains the last on-time checked incumbent. Deadline checks occur at cooperative boundaries, so process exit or output can extend beyond the budget. Diagnostics on standard error include setup, first checked feasibility, search and end-to-end times in milliseconds.

| Exit code | Meaning |
|---:|---|
| 0 | A feasible plan was returned. |
| 2 | Invalid input or an execution error. |
| 3 | No feasible plan was found within the search limits. |
| 4 | An explicit infeasibility proof was found, such as a demand above capacity or total demand above fleet capacity. |
| 5 | The compiled candidate violated its selector contract; that run has no scored result. |

## Qualification and evidence

Use a JDK 21, Rust 1.85+, Python 3.10+, Bash, patch, sha256sum and standard Linux build tools.

```sh
bash scripts/qualify.sh
bash scripts/dispatch-roundtrip.sh
python3 validation/selectors/differential.py
python3 validation/java-ahd/check.py --sweep 8
```

The tests cover parser and checker cases, an exhaustive tiny oracle, selector draws and ordered removals, Java/Rust phase and move replay, fixed-fleet dispatch, and 2,400 randomized repair/local-search states. See the [API guide](docs/internal-api.md), [Java reference guide](validation/java/README.md), [selector reference guide](docs/selector-reference.md) and [reference map](docs/reference-mapping.md).

The [public benchmark guide](benchmarks/public/README.md) defines paired equal-iteration and equal-time comparisons across the pinned 100 X and ten AGS instances, including Java AILS-II and HGS configurations. [Native corpus evidence](evidence/native-corpus/native-coverage.md) contains 1,100 independently validated route plans from short, equal-work runs of the five native arms. [Pristine Java measurements](evidence/pristine/summary.md) record the fixed-iteration comparison separately. The executable paper-duration profiles and the included measurements have different coverage. See the benchmark guide and the recorded trials for the scope of each run.

The [dispatch benchmark contract](benchmarks/dispatch-contract.md) freezes the protocol for operational comparisons. Public CVRP benchmarks use a flexible fleet. The fixed-fleet tests establish behavior on controlled cases. Operational performance requires representative dispatch days, current fleet policy, and a confirmed deadline.

[Stage 3–5 implementation log](docs/stages-3-5-log.md) · [Benchmark evidence and commands](evidence/README.md) · [Original implementation plan](docs/implementation-plan.md)


## Offline design and held-out dispatch

The default build includes both frozen finalists. The designed policy ranks eligible stops around a random anchor, using local removal savings relative to depot distance. The parameter-only finalist uses the published seed selector at walk threshold 0.5. Both run without a model service.

```sh
cargo build --locked --offline --release --bin ails-rust
target/release/ails-rust candidate-info designed
target/release/ails-rust candidate-check tuned
target/release/ails-rust solve vendor/ails-java/data/E-n22-k4.vrp --selector designed --exact-routes 4 --seed 41 --iterations 30 > /tmp/ails-designed.routes
target/release/ails-rust check vendor/ails-java/data/E-n22-k4.vrp /tmp/ails-designed.routes --exact-routes 4
```

[Candidate language and validation](candidates/README.md) · [Automatic design and replay](evolution/README.md) · [fcmaes parameter search](evolution/tuning/README.md) · [Dispatch runner](benchmarks/operational/README.md) · [Historical input contract](benchmarks/operational/operator-input.md) · [Frozen synthetic results](evidence/operational/analysis/results.md)

[Final implementation log](docs/stages-6-7-log.md) · [Final offline and optional adapter qualification](scripts/qualify-final.sh)
