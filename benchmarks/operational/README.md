# Fixed-fleet dispatch qualification

The synthetic workload measures whether a frozen code-designed selector improves checked route cost over a parameter-only selector within a common dispatch deadline. The [preregistration](preregistration.md) defines the primary comparison and analysis. The dates, fleets, stops, loads and source plans in the synthetic manifest are generated. Historical operation requires the inputs described in [operator-input.md](operator-input.md).

## Workload

The [frozen chronology](../synthetic-split.csv) assigns a separate seven-day window and template family to training, selection and held-out evaluation. Each partition contains four independently seeded recurring series. Each series has a fixed depot, available homogeneous fleet, per-vehicle capacity and stable external customer IDs. Its first day supplies history. The six measured days include three ordinary recurring days, one byte-identical replay, one stress day with a feasible witness and one small packing case with a proof of infeasibility. Exactly-K and at-most-K are each used by two series. Ordinary and stress days update correlated regional demand, travel coordinates and subsets of stops. Stress includes clustered and dispersed rush orders with capacity utilization near 100%.

The synthetic source plan uses region allocation, deterministic nearest-neighbor ordering and intra-route improvement. A source plan becomes available only after service on its source day. Its original route bytes and cost are checked against that day before any trials. Every warm arm gets the same source plan. The native solver projects it by external ID and can attempt repair. External comparators accept projected routes if they form a complete feasible plan and otherwise use their own cold construction. The deterministic repair control tries the original plan, removes obsolete or overloaded stops and reinserts pending stops under today's demand and fleet. It stops if the bounded insertion procedure fails. The reuse control preserves the route sequence and recomputes cost under today's data. Warm reporting includes the first improvement over the projected plan when it passes today's constraints.

Gurobi and OR-Tools Routing solve the same integer cost, mandatory coverage, depot, capacity and nonempty-route contract as native Rust. Their models and configurations are documented with the adapters. Candidate executables expose embedded identities through `candidate-info`. HGS remains a public benchmark comparator under its qualified Stage 5 profile. Operational Java requires a fleet-adapted contract qualification.

## Repeat a training or public comparison

Use Linux with a monotonic wall clock and process affinity, Rust 1.85+ and Python 3.11+. Install the optional pinned comparator packages in a virtual environment using `comparator-requirements.txt`. Gurobi additionally needs a license that covers the tested model size. The native seed, replay and repair example does not require either optional package.

```sh
cargo build --locked --release --bin ails-rust
python3 benchmarks/operational/workload.py --partition train --output /tmp/dispatch-train
python3 benchmarks/operational/run.py \
  --workload /tmp/dispatch-train/manifest.json --output /tmp/dispatch-example \
  --first-recurring --arms seed,reuse,repair --seeds 31001
python3 benchmarks/operational/workload.py --public X-n106-k14 --output /tmp/dispatch-public
python3 benchmarks/operational/run.py \
  --workload /tmp/dispatch-public/manifest.json --output /tmp/dispatch-public-run \
  --arms baseline,seed --seeds 31001
```

A public import uses the fleet count in the instance name as an at-most limit where available. `--public-fleet` supplies an explicit limit and `--public-exact` requests exactly that many nonempty routes. A public instance has no preceding dispatch plan. Treat public results as coverage checks outside the chronological comparison. For large public cases, verify Gurobi license coverage separately if model construction consumes the timed window before reporting license status.

## Repeat a sealed evaluation

Pass the archived executable and adapter configuration to `run.py` with the same `--freeze` file used to generate `workload.py --partition held-out`. The freeze verifies executable and source hashes before the held-out workload opens. Default budgets are 1,000 ms and ten paired seeds. Run the predeclared longer-deadline slice using `--first-recurring --deadlines-ms 10000,60000 --seeds 31001`. `--standard` selects all three deadlines and all ten seeds. `--cases` selects explicit case IDs for smaller runs. Use `--cpus` with distinct available CPU IDs to control hardware placement. `--jobs` limits worker count. Each series-day, seed and deadline block keeps every arm on the same logical CPU, with execution order shuffled using the recorded seed. Repeat the same command with `--resume` to reuse completed blocks and rerun interrupted blocks. Selectors, mode, workload and clock settings must match the archived manifest.

## Evidence and timing

`manifest.json` identifies the workload, seed and arm order, solver binaries, optional package versions, machine, affinity and threading policy. `trials.csv` reports checked cost as of the deadline, feasibility, source-plan provenance, status, wall time, first feasible or improving plan and peak solver RSS. Each scored incumbent appears in `incumbents.csv` and has its exact route bytes and SHA-256. The per-trial directory includes the solver's raw stream and logs, including diagnostic work counts, warm acceptance, bound or gap when supplied, and any route that failed checkpoint verification.

A fresh solver process begins under a shared monotonic deadline. Instance-specific loading, solver startup, warm preparation, export and standalone Rust checking are inside the measured window. The runner polls for complete route blocks approximately every millisecond. An incumbent counts only after its complete file passes the independent capacity, coverage, objective and fleet check before cutoff. A process still running at the deadline is stopped, and a plan that passed earlier remains eligible. The process wall time can include kill and reap after cutoff. RSS uses Linux `wait4`, which can retain the launcher’s pre-exec RSS floor for short native runs. Treat small native RSS comparisons as approximate. If an external comparator is unavailable, any checked warm replay remains diagnostic and carries no competitive endpoint. The optional Gurobi model archive is best collected in a separate replay to keep model serialization outside the compared workload.
