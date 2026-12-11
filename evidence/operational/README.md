# Held-out synthetic dispatch evidence

[Primary and secondary results](analysis/results.md) · [Paired day-level observations](analysis/paired-days.csv) · [Feasibility, cost and latency by solver](analysis/solver-summary.csv) · [Preregistration](../../benchmarks/operational/preregistration.md)

The training, selection and held-out bundles are in `inputs/`. The immutable `freeze.json` pins both finalists, instance data used to choose them, the reference configurations, preregistration, solver code and exact Linux x86-64 binary. Reproduce the archived measurements with a compatible Linux host. Rebuilding locally can change binary bytes; a new campaign should seal its own executable and dependencies.

The synthetic workload uses one fixed K per series, three or four homogeneous vehicles and recurring day-level changes. There are four held-out series and six scored dates per series. Score warm and cold starts separately. Each day/seed/deadline block runs every arm on the same logical CPU, one solver at a time. Seven CPUs processed primary blocks, and one separate CPU measured the two longer deadline blocks. The driver starts the clock before spawning the solver and accepts a route only after a separate Rust checker returns before the cutoff. The OS elapsed time and the verification time can differ. The run manifest records versions, thread limits, affinity and startup policy. A wait4 measurement can include the launcher's inherited maximum RSS on Linux. Use care with small-process RSS comparisons.

`primary/`, `long/`, `public100/` and `public100-k26/` contain the original experiment manifest, workload and outcome/anytime CSVs. The file `trials.tar.gz` in each directory preserves every per-trial route snapshot, solver stdout/stderr, command and checkpoint. The audit streams the compressed raw files and recomputes routes and objectives. The Gurobi MPS files under `models/` were exported separately using the measured model builder. The selection-phase comparator archive includes adapter versions, the validation ledger and license-size probes. Competing solvers received only the same previous-day data for their warm arm. Previous-plan reuse and deterministic repair have warm treatments only.

The primary profile contains 24 held-out days, ten seeds, two starts, nine solver arms, plus two previous-plan controls in warm mode (4,800 trials). The secondary block covers the prespecified first ordinary case at 10 and 60 seconds with designed, tuned, OR-Tools Routing and Gurobi, one seed and both starts (16 trials). A separate 100-customer public input exercises the restricted-license coverage boundary outside the held-out results. The 25-vehicle nominal cap and a separate 26-vehicle sensitivity check both use five seconds, one seed and a cold start.

An initial portion of the engineering run overlapped final independent Stage 6 replay work. Before inspecting held-out rankings, we recorded every already-started primary block and both supplementary blocks. We then reran each recorded block in full with separate CPU assignments from all other measured workloads. The final CSVs use the uncontended repeats. The earlier attempts are recorded in `qualification-repeats/`; the selected block list is independent of route cost.

## Reproducible commands

Install the optional comparator dependencies from `benchmarks/operational/comparator-requirements.txt` in a Python environment with a usable Gurobi license. Native runs and archive verification can run independently. Adjust the CPUs below to the host's available logical CPUs. These commands create new run directories. The frozen bundle is already included; regeneration requires the exact matching freeze.

```sh
op=benchmarks/operational
ev=evidence/operational
python3 "$op/workload.py" --partition held-out --freeze "$ev/freeze.json" --output /tmp/dispatch-heldout
python3 "$op/run.py" --workload /tmp/dispatch-heldout/manifest.json --freeze "$ev/freeze.json" \
  --binary "$ev/deployment/ails-rust" --adapter-config "$ev/comparator-validation/finalists.json" \
  --cpus 0,1,2,3,4,5,6 --jobs 7 --deadlines-ms 1000 \
  --seeds 31001,31002,31003,31004,31005,31006,31007,31008,31009,31010 --output /tmp/dispatch-primary
python3 "$op/run.py" --workload /tmp/dispatch-heldout/manifest.json --freeze "$ev/freeze.json" \
  --binary "$ev/deployment/ails-rust" --adapter-config "$ev/comparator-validation/finalists.json" \
  --cpus 7 --jobs 1 --first-recurring --arms designed,tuned,ortools,gurobi --deadlines-ms 10000,60000 \
  --seeds 31001 --output /tmp/dispatch-long
python3 "$op/report.py" /tmp/dispatch-primary/trials.csv /tmp/dispatch-long/trials.csv --out /tmp/dispatch-analysis
python3 "$op/audit.py" "$ev/primary" "$ev/long" "$ev/public100" "$ev/public100-k26"
```

Append `--resume` to an interrupted run using the same options and binaries. Wall-clock trial results can vary between runs. The independent re-audit recovers the recorded feasibility and costs exactly from the published snapshots.
