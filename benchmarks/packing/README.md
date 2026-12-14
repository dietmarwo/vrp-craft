# Fixed-fleet packing experiment

Run from the repository root on Linux with Python 3.12, a Rust 1.90 or compatible toolchain, eight solver CPUs and one observer CPU. No commercial solver is required. Existing defaults are unchanged.

## Solve one instance

```sh
cargo build --release --locked --features repair-candidate --bin ails-rust
b=target/release/ails-rust
x=benchmarks/public/data/X-n101-k25.vrp
out=$(mktemp -d)
"$b" solve "$x" --max-routes 25 --selector en --restarts 8 --seed 31001 \
  --time-ms 990 --packing-fallback --incumbents "$out/events" > "$out/plan"
"$b" check "$x" "$out/plan" --max-routes 25
```

The solver first tries its usual projected start, cold start and ordinary restarts. With `--packing-fallback`, a worker that exhausts these attempts without a retained plan can use up to two packing passes. Each route starts with the heaviest demand. A distance-ordered subset sum fills the remaining space. A failed packing triggers a fresh attempt with random anchors using a separate deterministic stream. Loads are scaled by the demand GCD. Zero-demand stops are inserted separately. Exact fleets use splits if necessary. A complete candidate goes through the existing checker before normal improvement.

One worker may use 65,536 DP states, 2 million transitions, 4 million other counted operations and 8 MiB of additional buffer space across both passes. Peak bytes describe buffer accounting, not process RSS. The stop callback runs at most 256 counted units apart and around allocations. Allocation time and system scheduling can still cause a late return. The worker skips packing on interruption, failed preconditions or a retained plan. A miss or resource limit supplies no infeasibility proof. Inspect per-worker stderr for counters and outcomes. For eight workers add `--threads 8 --strategy independent`. Other parallel strategies reject packing. Use `--exact-routes K` to require K nonempty trips. In Python use `packing_fallback=True`. In Rust see `dispatch::DispatchExperiments`, `solve_dispatch_experimental` and `parallel::solve_dispatch_parallel_experimental`.

A second independent option controls publication during the initial local search. `--initial-publication off` retains the existing behavior. `sweep` offers an improvement after the intra-route sweep. `moves` also offers improvements after committed inter-route moves 1, 17, 33 and so on, once both touched routes have been processed. `routes` tests every fourth completed modified route in the initial sweep. All modes keep the search's own reference state and random draws. Use `VRP_PHASE_TRACE=1` for phase records on stderr. These diagnostics measure elapsed microseconds from the start of each worker's initial local search. Tracing adds overhead and should be measured separately.

## Verify the build

```sh
p=benchmarks/packing
cargo fmt --all --check
cargo test --locked
cargo test --locked --features repair-candidate
cargo test --locked --all-features
python3 -m unittest discover -s "$p" -v
cargo test --release --locked --features repair-candidate --lib forced_public_x \
  -- --ignored --nocapture > "$out/x.log"
python3 "$p/parity.py" --x-log "$out/x.log"
# With a matching original build at 460133c
python3 "$p/parity.py" --compare /path/to/original/ails-rust "$b"
```

## Compare under one wall deadline

```sh
python3 "$p/cases.py" --mode development --out "$out/dev" --seed 31001
python3 "$p/campaign.py" "$out/dev" "$out/dev-run"
python3 "$p/report.py" "$out/dev-run"
python3 "$p/audit.py" "$out/dev" "$out/dev-run" --solver "$b"
```

The default schedule has 144 trials. A uses eight extra starts. B raises the ceiling to one million under a time limit. C adds packing after eight. All arms use EN and the same seed, deadline, inputs, history and CPU allocation per pair. One and eight threads are separate strata. A single parent runs the arms in randomized order, reserves 10 ms for launch and checking, polls every millisecond and allows 100 ms for cleanup. Only complete plans verified by the observer strictly before the external deadline count. All complete events are checked again during audit. Late and incomplete events are recorded separately. Trial output includes original streams, commands, stderr, normal exit availability, physical input hashes and a resumption journal. The comparison uses local timestamps and does not claim deterministic timing.

Repeat the identical command to resume. The runner checks the frozen schedule, input manifest, binary, host metadata and runner digest, keeps interrupted trial directories, and restores only complete journal entries. `--limit N` stops at N total rows. For a partial audit add `--partial`. Keep the archived evidence immutable. A fresh campaign needs a new output directory.

For recurring development days add `--recurring` to the development generator. For the separate publication experiment use these commands with a fresh output directory per run.

```sh
python3 "$p/cases.py" --mode timing --out "$out/timing" --seed 31001
python3 "$p/campaign.py" "$out/timing" "$out/timing-run" --arms P0 P1 P2 P3 \
  --repeats 3 --deadlines 100 250 500 1000 5000
python3 "$p/campaign.py" "$out/timing" "$out/traces" --arms P0 P1 P2 P3 \
  --trace --seeds 31001 --deadlines 1000
# Optional December comparison archive, extracted to /path/to/compare
python3 "$p/cases.py" --mode archived-timing --archive /path/to/compare \
  --out "$out/archived" --seed 31002
python3 "$p/campaign.py" "$out/archived" "$out/archived-run" --arms P0 P1 P2 P3 \
  --threads 8 --seeds 31002 --deadlines 1000 --repeats 3
```

P0, P1, P2 and P3 correspond to off, sweep, moves and routes. Run report.py and audit.py on each output separately. The archived inputs in the evidence bundle can also be replayed directly.

## Fresh qualification

Freeze solver and generator hashes, comparison arms, analysis thresholds and treatment schedule before drawing the cohort seed. Use the recorded seed to reproduce a cohort. Generate a new one for a new confirmation. Do not tune against qualification results.

```sh
sha256sum "$b" "$p"/*.py > "$out/protocol.sha256"
seed=$(python3 -c 'import secrets; print(secrets.randbits(63))')
echo "$seed" > "$out/seed"
python3 "$p/cases.py" --mode qualification --seed "$seed" --out "$out/inputs"
python3 "$p/campaign.py" "$out/inputs" "$out/qualification" --seeds 61001 61002 61003
python3 "$p/audit.py" "$out/inputs" "$out/qualification" --solver "$b"
python3 "$p/report.py" "$out/qualification"
```

The 152 profiles produce 5,472 trials. Witness files validate feasibility and must stay outside solver arguments. Warm starts come from the archived previous day. Tight cold at-most fleets at one second and one thread form the primary comparison. Count every missed plan, then compare costs on jointly successful trials. Report losses separately. The interval resamples days together with all their seeds. Retain packing as an option for a setting only if it improves coverage over B, preserves A and B successes and clears the quality review. Review mean cost increases above 1% and any individual increase above 5%. Never infer a proof from a timeout or charge a missing plan as zero cost.
