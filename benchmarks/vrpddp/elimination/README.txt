Standalone VRPDDP route-elimination benchmark
==============================================

This harness references the unmodified native model and separate-mode descent.
It reads immutable checked incumbents, then tries eliminating one vehicle with
direct insertion or a bounded chain of displacements. E0 runs the same native
descent from the unchanged starting cover. E1, E2 and E3 use at most zero, one
and two successive displacements. ER0, ER1 and ER use randomly ordered donors
with the same corresponding limits and a fixed independent seed.

Build from the repository root with the same Rust compiler as the control.
Keep build products outside the checkout, as the root SHA256SUMS covers every
untracked file that Git does not ignore:

    out=$(mktemp -d)
    rustc --edition=2021 -C opt-level=3 -D warnings \
      benchmarks/vrpddp/elimination/main.rs -o "$out/elimination-driver"
    rustc --edition=2021 -C opt-level=3 -D warnings --test \
      benchmarks/vrpddp/elimination/main.rs -o "$out/elimination-tests"
    "$out/elimination-tests" --nocapture --test-threads=1

The tests retain the native solver regressions and include an independent
exhaustive tiny traversal, checked placement equivalence, deadline and
interruption injection, and explicit capacity, adjacency and overflow cases.

Run with the vrp_craft Python package installed and a single pinned CPU:

    taskset -c CPU python benchmarks/vrpddp/elimination/run.py \
      --binary "$out/elimination-driver" --checker NAGY_CHECKER.py \
      --panel PANEL --output RESULTS

PANEL contains a directory per case with input.json and full.json.
The net block also needs short50.json, short200.json and short500.json.
Each witness uses objective_value and depot-wrapped routes. Pass --cases for
a subset or --expected-cases to declare a different number of cases. Use
--old-inputs and --old-routes for a separately archived panel with embedded
solution objects and input hashes.

The timed treatment includes request preparation, process launch, the entire
Rust operation and Python verification of the returned cover. The unchanged
source cover is checked beforehand. An exhausted operator or outer deadline
returns the saved starting cover for the gate and records the private Rust
diagnostic when available. The archived Nagy checker runs in a separately
timed, route-hash-cached publication audit for all covers. Its elapsed time
is reported separately from the treatment clock.

The fixed-work block compares raw operators at 20,000 attempted placements.
It runs the same single ordinary descent without a wall deadline for every arm
and records its work counters separately. This block is a diagnostic and does
not estimate wall-time savings. Runs can be reproduced with the same seed and
fixed placement limit. Timed runs can visit different search prefixes.

Output consists of append-only runs.jsonl and an aggregate summary.json per
block. Preserve the input files and outputs. To compare treatment outcomes
against the same starting witnesses in E0, run:

    python benchmarks/vrpddp/elimination/analyze.py RESULTS/runs.jsonl \
      --output paired.json

Separate gross/work and net captures may be supplied as multiple input logs.
Positive gain percentages denote lower cost. The shortened-search loss
percentage is positive when running ordinary search for less time raises cost.

To replay only the 200 ms budget on separately generated matched controls,
the repeated panel needs input.json, full.json and short200.json:

    taskset -c CPU python benchmarks/vrpddp/elimination/run.py \
      --binary "$out/elimination-driver" --checker NAGY_CHECKER.py \
      --panel REPEATED_PANEL --output REPEATED_RESULTS \
      --blocks gross net --budgets 200 --arms E0 E1 E2 E3 ER0 ER1 ER

Keep these repeated results separate from the primary input count. Use new
output directories so earlier logs and witness hashes are preserved.
