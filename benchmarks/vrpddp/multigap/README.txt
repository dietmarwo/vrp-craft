Multi-gap VRPDDP repair benchmark
================================

The standalone solver selects two existing routes and six movable service
IDs. It keeps the order of fixed services, enumerates assignments of the
removed services and uses a dynamic program to optimize insertion in the
chosen gaps. Only a completed region has an exact optimum. At most one
verified repair is applied. Production search and package defaults are
unchanged. Keep build products, instances and results outside the checkout.

Build and test from the repository root with Rust and Python 3.10+.
Install the corresponding vrp-craft Python package with its native extension
in the test environment. The scripts use Linux for CPU affinity and timing.

    bench=benchmarks/vrpddp/multigap
    out=$(mktemp -d)
    python "$bench/build.py" --source . --out "$out/build"
    "$out/build/oracle" --test-threads=1 --nocapture

Each immediate subdirectory of PANEL contains input.json and full.json,
the matrix instance and a verified incumbent from ordinary search. For
net comparisons add short50.json, short200.json and short500.json produced
with the same seed and correspondingly shorter native allowances. For the
separate archived mode use old.json. Use depot-delimited service routes.
The independent checker must expose check_feasibility(instance, solution).
Choose an available CPU and generate a new output file for each run.

    taskset -c "$CPU" python "$bench/screen.py" --binary "$out/build/benchmark" \
      --panel "$PANEL" --method timed --modes gross,net --output "$out/timed.jsonl"
    taskset -c "$CPU" python "$bench/screen.py" --binary "$out/build/benchmark-work" \
      --panel "$PANEL" --method fixed --modes gross --output "$out/fixed.jsonl"
    python "$bench/review.py" summarize --ledger "$out/timed.jsonl" \
      --output "$out/summary.json"
    python "$bench/review.py" audit --panel "$PANEL" --checker "$CHECKER" \
      --ledger "$out/timed.jsonl" "$out/fixed.jsonl" --output "$out/audit.jsonl"

R0 runs the native descent. R1 selects a contiguous window per route.
R2 selects multiple gaps. R2N reuses the R1 removals with additional
positions open, so each common completed region has a nested comparison.
RR randomizes the region. Report the paired controls for each cost and
budget. The script replay200.sh repeats the 200 ms block in counterbalanced
order on an independently timed panel. An optional native.json and
short200.stats.json with cpu, cost and stats enable shared-prefix checks.

The fixed-work labels 50, 200 and 500 correspond to 75,000, 300,000
and 750,000 units. Descent counts candidate positions and repair counts
expansions. Compare elapsed time independently. A timeout falls back to
the starting solution, so net scoring still includes displaced ordinary
search. Python validates timed returns and the independent publication
audit runs separately. Never add the savings from overlapping regions.
