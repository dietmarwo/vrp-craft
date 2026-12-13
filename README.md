<p align="center">
  <img src="docs/images/vrp-craft.png" alt="vrp-craft: fixed-fleet vehicle routing in Rust" width="100%">
</p>

# vrp-craft

**Fixed-fleet capacitated vehicle routing in native Rust, with every reported plan independently checked.**

vrp-craft is a Rust port of the AILS-II metaheuristic for the capacitated vehicle routing problem (CVRP), together with the four removal heuristics published for AILS-AHD (seed, PFD, DDD and EN). The port is verified move by move against the Java reference. On top of it sits what a recurring dispatch operation needs: a hard vehicle limit, reoptimization from yesterday's routes, a wall-clock deadline, and a separate checker that recomputes cost, load, coverage and fleet use for each plan.

The crate has no third-party Rust dependencies. The repository is named `vrp-craft`; the Cargo package and command-line tool keep their tested name, `ails-rust`.

- **Solver.** AILS-II with the baseline removal rule, the four published selectors, and two frozen finalists from this project's own experiments (`designed` and `tuned`).
- **Fixed fleet.** At most K or exactly K nonempty routes, enforced in construction, repair, local search and incumbent acceptance.
- **Warm starts.** Yesterday's plan is projected onto today's customers by stable ID, then accepted, repaired or rejected.
- **Checker and oracle.** An independent route checker, plus an exhaustive optimum for instances of up to eight customers.
- **Evidence.** Java/Rust differential harnesses, public CVRPLIB runs, a held-out synthetic dispatch benchmark against OR-Tools Routing and Gurobi, and the raw records behind every number below.

The [eight-worker repair study](evidence/repair8/README.md) compares a fixed candidate with the previous native independent EN release. Use the [repair benchmark guide](benchmarks/repair8/README.md) for the build switch, checks and replay commands.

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

Build the release binary as above, then run one fixed-fleet solve with eight workers. The following example uses an independent EN search per worker and a common one-second deadline.

```sh
solver=target/release/ails-rust
model=vendor/ails-java/data/E-n22-k4.vrp
out=$(mktemp -d)
"$solver" solve "$model" --max-routes 4 --seed 41 --threads 8 \
  --strategy independent --selector en --time-ms 1000 \
  --incumbents "$out/events" --parallel-stats "$out/stats.json" > "$out/routes"
"$solver" check "$model" "$out/routes" --max-routes 4
```

Without `--threads 8` the CLI keeps its serial defaults. With eight threads the caller searches alongside seven scoped threads, sharing the model and nearest-neighbor data. Independent and diverse searches default to EN in the CLI. Fixed iteration and restart budgets apply to each worker. A time budget applies to the entire dispatch, including loading the model. Thread scheduling can change the order of incumbent events and the outcome of timed solves.

In the [eight-thread qualification](evidence/parallel8/README.md), native independent EN and eight concurrent copies of the original EN solver both returned checked routes on all 120 primary trials. The native process used 82.8% less peak sampled proportional memory. The cost difference was inconclusive. Two small warm-start groups exceeded the tail-latency allowance. See the [benchmark guide](benchmarks/parallel8/README.md) for reproduction commands.

## Command line

```text
ails-rust solve INSTANCE [options]
ails-rust check INSTANCE ROUTES [--max-routes K | --exact-routes K] [--unrounded]
ails-rust candidate-info | candidate-source | candidate-check [designed|tuned]
```

`INSTANCE` is a CVRPLIB file with coordinates or an explicit matrix.

| Solve option | Behavior |
|---|---|
| `--threads 8` | Enable native eight-worker search. Requires a fleet option. |
| `--strategy NAME` | With eight threads choose `independent`, `diverse`, `portfolio`, `portfolio-alternate` or `cooperative`. The two portfolios choose their own selectors. |
| `--cooperation-base NAME` | Initial strategy for experimental time-limited cooperative search. |
| `--portfolio-rotation N` | Development only. Rotate selector assignments for workers 1–7 by 0–6 slots. |
| `--parallel-stats FILE` | Write an exclusive JSON file with per-worker and dispatch diagnostics. |
| `--parallel-profile` | Enable detailed phase timing. Use with `--parallel-stats`. |
| `--selector NAME` | `baseline` (default) is the AILS-II sequential/concentric removal. `seed`, `pfd`, `ddd`, `en`, `designed` and `tuned` replace the removal rule and share the same repair, local search and acceptance engine. |
| `--max-routes K` | At most K nonempty routes. Unused vehicles cost nothing. |
| `--exact-routes K` | Exactly K nonempty routes. |
| No fleet option | Flexible AILS-II fleet. Capacity repair may open extra routes within the reference bound. |
| `--iterations N` or `--time-ms N` | Iteration budget (default 1,000) or wall-clock budget in milliseconds. |
| `--seed N` | Random seed, default 0. Equal seeds and iteration budgets give identical plans. |
| `--unrounded` | Unrounded Euclidean distances. Pass the same option to `check`. |
| `--previous ROUTES` | Start from an earlier plan. Requires a fleet option. |
| `--restarts N` | Extra fresh constructions if no feasible start is found, default 8. Requires a fleet option. |
| `--incumbents FILE` | Write each checked incumbent as it is found. Requires a fleet option. |
| `--write-projection FILE` | Write the projected start derived from `--previous`. |
| `--selector-params NAME=VALUE,...` | Override the constants of a published selector. See the [candidate guide](candidates/README.md). |

`--incumbents` and `--write-projection` refuse to overwrite an existing file, so that a rerun cannot destroy earlier results.

| Exit code | Meaning |
|---:|---|
| 0 | A feasible, checked plan was written. |
| 2 | Invalid input or an execution error. |
| 3 | No feasible plan was found within the budget. This is not a proof of infeasibility. |
| 4 | Infeasibility was proved directly, for example a demand above capacity or total demand above fleet capacity. |
| 5 | A compiled `designed` selector violated its contract. The run has no result. |

## Reoptimizing yesterday's routes

```sh
target/release/ails-rust solve "$model" --max-routes 4 --selector ddd \
  --previous routes.txt --time-ms 250 \
  --write-projection projected.txt --incumbents incumbents.txt > next-routes.txt
```

The previous plan uses the same external customer IDs as today's instance. Projection keeps the earlier route order, drops customers that no longer appear and lists new customers as unassigned. Costs and loads are recomputed from today's data. The diagnostics report the start as `accepted`, `repaired` or `rejected`; a rejected start falls back to fresh constructions. A previous plan that repeats a customer or lists the depot is also reported as `rejected`.

With `--time-ms`, reading the instance and setup count against the deadline. The solver keeps the last incumbent that was found and checked in time. Deadline checks happen at cooperative points in the search, and instance setup itself is not interruptible, so setup on a very large instance can outlast a short budget.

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

All figures come from the [complete implementation and verification log](docs/complete-log.md), which also records how each was measured.

| Question | Recorded result |
|---|---|
| Does the port match the reference? | At equal iteration counts, seeded Java AILS-II and Rust returned the same objective on all 110 public instances (100 X, ten AGS) at seed 17. Step-by-step replays matched on every compared record, including 16,811 applied moves in the baseline replay. |
| How fast is it relative to Java? | In the routine paired runs, Java setup plus search took 4.03 times as long as Rust for the same 25 iterations on one host. |
| Did a newly designed selector beat parameter tuning? | No. On the synthetic held-out fixed-fleet workload, the designed and the parameter-tuned selector returned identical checked costs on all 400 mutually feasible one-second trials. On the ordinary recurring days, the published selectors and the AILS-II baseline matched those costs as well. |
| How does it compare with general solvers at a one-second deadline? | On 12 ordinary synthetic days with 14 to 24 customers, mean route cost was 4.07% lower than Gurobi from a cold start (95% interval 1.25 to 7.11) and 3.60% lower from a warm start (0.78 to 7.18). Against OR-Tools Routing the differences were −0.12% cold and +0.45% warm, with intervals that include zero. At 10 and 60 seconds on the prespecified case, all four solvers returned the same cost and Gurobi proved it optimal. |
| How soon is a checked plan available? | Median time to the first independently verified plan, including process start, was 5.89 ms cold, against 61.43 ms for Gurobi and 95.64 ms for OR-Tools Routing. |

The dispatch results come from four small synthetic series and a size-limited Gurobi license. They show that the routing search works at a short deadline. They do not show that changing the selector code helps, and they are no basis for replacing a production solver.

**Not yet measured:** real historical dispatch days with an agreed deadline and minimum worthwhile saving, the full paper-duration public benchmark, and the 1,000-proposal design campaign. The importer and runner for real days are included; see the [historical input contract](benchmarks/operational/operator-input.md).

## Reproducing the evidence

The complete qualification needs Linux, Rust 1.85+, JDK 21, Python 3.10+, C and C++ compilers, GNU `patch`, `sha256sum` and `taskset`. It runs offline.

```sh
sha256sum --quiet -c SHA256SUMS      # every file matches the recorded digest
bash scripts/qualify.sh              # stages 0–5: tests, Java differentials, public route audit
bash scripts/qualify-final.sh        # on the historical checkout pinned by the original freeze
```

The scripts rebuild and test the project and recheck the stored routes. They do not rerun the timed benchmark campaigns; those figures come from the original frozen runs. The live OR-Tools and Gurobi adapter tests are skipped unless the packages pinned in `benchmarks/operational/comparator-requirements.txt` and a usable Gurobi license are installed. See the [qualification notes](scripts/README.md).

`evidence/operational/freeze.json` pins the hashes of `Cargo.toml`, `build.rs`, every file under `src/` and the deployment binary used for the held-out runs. A change to any of them is a new solver revision: `scripts/qualify-final.sh` will report the mismatch until a new freeze is sealed. Keep the historical freeze intact. The earlier [eight-worker qualification](benchmarks/parallel8/README.md) also has its own frozen solver identity. Verify the repair candidate with the [repair qualification](benchmarks/repair8/README.md). After changing any other file, run `bash scripts/update-checksums.sh`.

## Repository layout

| Path | Contents |
|---|---|
| `src/`, `build.rs`, `tests/`, `fixtures/` | Solver library, command-line tool, checker, oracle and tests |
| `candidates/` | The two frozen selector specifications compiled into the default build |
| `vendor/ails-java/`, `reference-binaries/`, `validation/` | Pinned Java AILS-II source, reference JARs, reconstructed selector reference and parity harnesses |
| `benchmarks/` | Public CVRPLIB inputs and runners, the HGS adapter, the synthetic dispatch generator and the operational benchmark |
| `evolution/` | Offline heuristic-design campaign, recorded proposals, replay and parameter tuning |
| `evidence/` | Raw trial records, checked routes, paired analyses and the frozen deployment binary |
| `scripts/` | Qualification, round-trip and checksum scripts |
| `docs/` | Guides, the implementation plan and the logs |

## Documentation

- [Documentation index](docs/README.md)
- [Library guide](docs/internal-api.md) · [Selector reference](docs/selector-reference.md) · [Reference map and known differences from Java](docs/reference-mapping.md)
- [Candidate language](candidates/README.md) · [Heuristic design and replay](evolution/README.md) · [Parameter tuning with fcmaes](evolution/tuning/README.md)
- [Public benchmarks](benchmarks/public/README.md) · [Dispatch benchmark](benchmarks/operational/README.md) · [Evidence guide](evidence/README.md)
- [Implementation plan](docs/implementation-plan.md) · [Complete log](docs/complete-log.md)

## Limits

- One depot, homogeneous capacity, mandatory single-visit customers and one trip per vehicle. Time windows, split deliveries and heterogeneous fleets are not supported.
- The search needs symmetric costs within the reference objective range. The checker also accepts directed explicit costs.
- A heuristic search that finds no plan proves nothing; only exit code 4 is a proof of infeasibility.
- Timing figures describe fresh-process runs on one host, an AMD EPYC 9V45 under Linux. They are not hardware-independent ratios.

## References and licenses

vrp-craft is released under the [MIT License](LICENSE).

- **AILS-II.** V. R. Máximo, J.-F. Cordeau and M. C. V. Nascimento, [doi:10.1287/ijoc.2023.0106](https://doi.org/10.1287/ijoc.2023.0106). The Java source at commit [`e631331`](https://github.com/vinymax10/AILS-CVRP/tree/e631331c76f001e652af9895e27f0fd8da8698c0) is vendored unchanged under `vendor/ails-java/` with its own license and author list.
- **AILS-AHD.** Xie et al., [arXiv:2602.23092v2](https://arxiv.org/abs/2602.23092v2). The seed, PFD, DDD and EN selectors follow the listings in that paper. The Java version used for comparison here is a reconstruction from those listings, not an author release.
- **HGS-CVRP.** T. Vidal, [v1.0.0](https://github.com/vidalt/HGS-CVRP/tree/35b32d8e9552074f52444d51ea1fe8aec9055467), included under `benchmarks/public/hgs/upstream/` with its license as a public baseline.
- **Benchmark instances.** The X and AGS sets are distributed by [CVRPLIB](https://galgos.inf.puc-rio.br/cvrplib/).
- **Comparators.** OR-Tools Routing and Gurobi are optional, are not redistributed, and are needed only to rerun the live comparisons.
