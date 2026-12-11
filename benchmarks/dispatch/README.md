# Synthetic recurring fixed-fleet benchmark

This Stage 4 engineering check uses the `grid-A` training window from
[the frozen split](../synthetic-split.csv). Its dates, customers, demands and
routes are generated. It tests the exactly-K variant of the
[dispatch contract](../dispatch-contract.md) on the native solver.

The benchmark uses six homogeneous vehicles of capacity 75, with exactly
six nonempty routes required. The same 60 customers and 432 units of demand
recur on every day. The depot stays fixed. Three measured days use
independent coordinate shifts of up to three units per axis from the common
base. One measured day repeats the immediately preceding instance byte for
byte. Costs use rounded EUC_2D with both depot legs.

For each measured day, native AILS-II and all four published selectors
use the same three seeds and budget of 80 iterations in both cold and warm
modes. All warm runs for a given day receive the same previous-day routes.
A separate cold native AILS-II run on each preceding day creates those routes
with the fixed history seed. The direct-reuse control applies the previous
routes unchanged and recomputes their current objective. The standalone
checker validates every saved plan for exact fleet usage, capacity,
one-time customer coverage and cost.

## Reproduce

From the repository root, build and run with Rust 1.85+ and Python 3.10+.

```sh
cargo build --locked --release --bin ails-rust
python3 benchmarks/dispatch/recurring.py --output /tmp/ails-dispatch-repeat
```

Add `--cpu <allowed-id>` to pin the driver and its children on Linux. The
recorded run used CPU 8. The output directory must be new.

Compare route and instance bytes against the recorded run. Timing fields
depend on the machine and other processes.

```sh
diff -r evidence/dispatch/instances /tmp/ails-dispatch-repeat/instances
diff -r evidence/dispatch/routes /tmp/ails-dispatch-repeat/routes
diff evidence/dispatch/paired.csv /tmp/ails-dispatch-repeat/paired.csv
```

## Recorded result

All 120 solves returned independently checked six-route plans and consumed
80 iterations. All 60 supplied previous-day plans were accepted, and all
four direct-reuse controls were feasible. The five solver arms reached the
same cost within each day at every seed and start mode.

| Day | Control | Direct reuse cost | Checked solve cost |
|---|---|---:|---:|
| 2025-01-07 | Perturbed | 596 | 541 |
| 2025-01-08 | Unchanged | 541 | 541 |
| 2025-01-09 | Perturbed | 625 | 551 |
| 2025-01-10 | Perturbed | 629 | 531 |

Median CLI time to first checked feasible plan ranged from 0.177 to 0.192 ms
for cold starts and from 0.160 to 0.169 ms for warm starts in this run.
These timings include instance loading and the solver's setup measurements.
Selector fallbacks occurred in 918 of 1,920 seed calls and 1,861 of 1,920
PFD calls, with zero for DDD and EN. This fixture establishes the CLI path
and checked work budget for a recurring fixed fleet. It provides no
operational evidence or Stage 7 ranking.

The [evidence directory](../../evidence/dispatch/) contains the manifest
and instance hashes, raw trial diagnostics, checked route files, source
history, direct-reuse results and aggregate tables.
