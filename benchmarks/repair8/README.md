# Eight-worker repair experiments

This directory compares two native independent EN dispatches. The starting revision is the eight-thread patch with SHA-256 `71a9d14c47e38e58f71978a98aa759ab2c5d61278b15b23fb5128e42480c3016` applied to `be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92`. Its archived release binary has SHA-256 `edf7b8c8fbfbe2788d836e902da68ab2923f10b3e1a81341aebb87e8c0b27ac0`. Keep this tree separate for the comparison.

That starting revision is not a commit of this repository, because the eight-thread and repair changes were merged together. To rebuild the baseline, apply the eight-thread patch to a checkout of `be55b6b`. Without the patch, a default build of the current tree takes the same control path through repair, but it is not the archived baseline binary. The [repair log](../../evidence/repair8/README.md) has the decision and the results.

## Run the candidate

The study used Rust 1.90.0. Rust embeds some absolute source paths. A clean rebuild under a different path can produce a different executable hash. Use the archived binaries for a byte-identical audit and record a separate freeze for fresh builds. The ordinary solver accepts its existing options. The `repair-candidate` feature fixes the selected experiments in the binary. `repair-experiments` allows per-process overrides for research. `repair-profile` adds counters, timers and capture with additional overhead. Use a fresh release binary without diagnostics for timed confirmation.

```bash
cargo build --locked --offline --release --features repair-candidate --bin ails-rust
solver=target/release/ails-rust
model=benchmarks/public/data/X-n1001-k43.vrp
taskset -c 0-7 "$solver" solve "$model" --threads 8 --strategy independent --selector en \
  --max-routes 43 --restarts 8 --seed 41001 --time-ms 5000 > /tmp/repair.routes
"$solver" check "$model" /tmp/repair.routes --max-routes 43
```

Use an allowed eight-CPU mask everywhere. The caller performs one search and seven scoped peers perform the others. There is no inner pool. Run one benchmark job at a time on the same eight logical CPUs as the external observer and checker. Set `OMP_NUM_THREADS=1`, `OPENBLAS_NUM_THREADS=1` and `MKL_NUM_THREADS=1`. The comparison is Linux-specific, including task affinity and procfs memory accounting. The test harness's `--test-threads=1` merely serializes test cases.

## Reproduce the correctness gates

Use an installed JDK with java, javac and jar on PATH. Rust and Python require no third-party packages. The generated differential uses the production fixed-fleet entry point. The Java fixtures cover the reference path, which intentionally runs an extra intra-route phase.

```bash
export CARGO_NET_OFFLINE=true PYTHONDONTWRITEBYTECODE=1
cargo test --locked --all-features --all-targets -- --test-threads=1
REPAIR_TEST_MASK=262143 cargo test --locked --release --features repair-profile \
  --test repair_equivalence -- --test-threads=1
cargo build --locked --features move-replay --bin replay
python3 validation/improvement/check.py --full
python3 validation/parity/accepted_moves.py --rust-binary "$PWD/target/debug/replay"
python3 -m unittest discover -s benchmarks/repair8 -p 'test_*.py'
```

The tests exercise cold stalls, private retries, healthy warm bypasses, callback reentry, cancellation, ties, route opening, complete work vectors, eight-worker route hashes and repeated starts. A fixed-work mismatch invalidates the comparison even when both results are feasible.

## Inspect the repair path

The candidate uses decimal mask `524690`, which selects 2, 5, 8, 9 and their combined scan from 20. The decimal environment variable `REPAIR_MASK` selects switches in research builds. Experiment N is bit N−1, so 2 and 5 together use 18. Zero selects the instrumentable control. This control establishes the effect of individual edits. The actual qualification baseline is rebuilt from the previous revision. Changing the mask on an already running process is unsupported.

| Experiment | Code under test |
|---|---|
| 1–2 | Skip feasible Shift depot loops, then use ordered depot lists grouped by residual capacity |
| 3–6 | Exact load transfer, incremental overload count, cached neighbors, paired Cross evaluation |
| 7–9 | Reusable scratch, slot storage and bounded triangular route-pair index |
| 10–12 | Stable survivor merge, lazy slot invalidation, stable insertion sort for small lists |
| 13–14 | Destination predecessor cache and outgoing arc costs |
| 15–18 | Positions, batched ordinary rounded Cross, partial relinking and intra-route filtering |
| 19 | Share deterministic cold attempt zero in the research build. Each worker keeps its private restart RNG and later attempts. |
| 20 | Combine retained changes and remove each in turn. The optional joint depot and neighbor filter requires both 2 and 5. |

Experiments 9–11 compare with the slot layout from 8. The dense index is bounded to 2 MiB per worker and falls back to a sparse map. Ranking preserves previous stable order and strict per-pair replacement. Indexed scans visit eligible depots in original order. A feasible source can still identify the reverse Shift from its overloaded neighbor. A fully loaded receiver cannot reduce total overload through a transfer.

```bash
cargo build --locked --release --features repair-profile --bin ails-rust --bin repair_replay
out=$(mktemp -d)
model=benchmarks/public/data/X-n251-k28.vrp
args=(solve "$model" --threads 8 --strategy independent --selector en --max-routes 28 --seed 51011 --restarts 8 --iterations 16)
for mode in counters timers; do
  taskset -c 0-7 env REPAIR_MASK=0 target/release/ails-rust "${args[@]}" \
    --repair-stats "$out/$mode.json" --repair-profile "$mode" --repair-sample-every 32 > "$out/$mode.routes"
done
taskset -c 0-7 env REPAIR_MASK=0 REPAIR_CAPTURE_BUDGET=512 target/release/ails-rust \
  "${args[@]}" --capture-repairs "$out/corpus" > "$out/control.routes"
REPAIR_MASK=18 target/release/repair_replay verify "$out/corpus" "$model"
taskset -c 0-7 env REPAIR_MASK=18 target/release/repair_replay bench "$out/corpus" "$model" --repeats 3
```

Outputs are exclusive. Use a fresh directory. Capture stores model identity, exact incremental costs, dirty masks, route slots, worker seed, phase, expected ordered moves and post-state fingerprint. The balanced retained corpus overrepresents rare states. The site/outcome counters describe natural frequencies. Region times cover sampled whole calls. An empty bucket with zero samples supplies no timing evidence. Report diagnostic overhead independently. Use uninstrumented wall time for decisions.

## Reproduce the campaign

Run from the repository root under the same eight-CPU mask. The accompanying evidence contains the archived input manifests including previous-day route bytes. Take `inputs` from the previous eight-worker evidence archive or the copy in the repair evidence. Preserve all history hashes. Use an adjacent checkout containing only the previous patch as `base`. The local commit ID in research records identifies that checkout. The patch ZIP checksum and source hashes identify its contents across machines.

```bash
tools=benchmarks/repair8
base=../baseline
inputs=../inputs
out=../fresh-repair
mkdir -p "$out/bin"
(cd "$base" && cargo build --locked --release --bin ails-rust)
cp "$base/target/release/ails-rust" "$out/bin/baseline"
cargo build --locked --release --features repair-experiments --bin ails-rust
cp target/release/ails-rust "$out/bin/experiments"
cargo build --locked --release --features repair-profile --bin ails-rust --bin repair_replay
cp target/release/ails-rust "$out/bin/profile"
cp target/release/repair_replay "$out/bin/replay"
python3 "$tools/fixed.py" aa --baseline "$out/bin/baseline" --inputs "$inputs/development" --output "$out/aa-balanced.json"
python3 "$tools/fixed.py" calibrate --baseline "$out/bin/baseline" --output "$out/calibration"
common=(--inputs "$inputs" --baseline "$out/bin/baseline")
python3 "$tools/discover.py" attribution "${common[@]}" --binary "$out/bin/profile" --output "$out/attribution"
python3 "$tools/discover.py" attribution "${common[@]}" --binary "$out/bin/profile" --sample 32 --output "$out/attribution-sampled"
python3 "$tools/discover.py" screen "${common[@]}" --binary "$out/bin/experiments" --output "$out/screen"
python3 "$tools/replay_matrix.py" --inputs "$inputs" --attribution "$out/attribution" \
  --binary "$out/bin/replay" --output "$out/replay"
```

The first screen covers experiments 1–19. The combined scan can be screened with the additional option `--experiments 20`, using 2 and 5 together as its control. After choosing the experiments on development data, pass the proposed decimal mask to `discover.py integration --mask MASK` with the same inputs, baseline, experiment binary and a fresh output directory. This measures the full combination and each removal against the separate selection suite. Use `analysis.py --evidence "$out" --inputs "$inputs" --output "$out/diagnostics"` to regenerate the development tables. See the decision record for the selected mask and exclusions.

For an exact replay of the recorded qualification, reuse the archived `calibration/counts.json` and `selection.json` in a new output directory. For a fresh campaign, approve the baseline-only counts and lock a selection record before building. A single frozen candidate proceeds to the confirmation cases.

```bash
python3 "$tools/deadlines.py" prepare-inputs --release-inputs "$inputs" --output "$out/confirmation"
python3 "$tools/freeze.py" --baseline-tree "$base" --selection "$out/selection.json" --output "$out/freeze"
bash "$tools/qualify.sh" "$out" "$out/confirmation/manifest.json" --correctness-passed
```

Only supply `--correctness-passed` after the external correctness tests pass. Reinvoke the same qualification command after interruption. Fixed pairs are committed atomically. The deadline ledger retains interrupted attempts and restarts the whole pair. The schedule uses five paired seeds, 600 normal fixed-work launches, 200 additional profiled launches and 2,040 deadline trials. The independent checker scores only plans observed and verified before the parent cutoff. Missed or exhausted starts remain in coverage denominators.

To inspect an extracted evidence archive without solving, point `out` at its root and run the two commands below. The audit reads model and solution bytes and recomputes cost, load, fleet and coverage. The reporter resamples whole public instances and recurring series with seed 63011. Raw trial counts, uncertainty and per-case regressions accompany the gates.

```bash
python3 benchmarks/repair8/audit.py "$out/deadlines" --fixed "$out/fixed"
python3 benchmarks/repair8/report.py "$out/deadlines" --fixed "$out/fixed" --out "$out/regenerated" --correctness-passed
```
