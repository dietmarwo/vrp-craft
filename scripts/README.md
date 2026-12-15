# Offline qualification

| Script | Purpose |
|---|---|
| `qualify.sh` | Stages 0–5: tests, release build, round trips, Java differentials and the public route audit |
| `qualify-final.sh` | Runs `qualify.sh`, then the stage 6–7 checks described below. Complete only in a checkout of the stage 0–7 revision |
| `qualify-parallel8.sh PATH-TO-REFERENCE` | Runs `qualify.sh`, the all-features tests, the eight-thread runner tests and a deterministic replay of every worker against the pinned serial executable. See [eight-thread checks](#eight-thread-and-repair-checks) |
| `qualify-python.sh` | Lints the bindings crate, builds the `vrp_craft` package into a fresh virtual environment and runs its tests normally and under `python -O`. See [Python package](#python-package) |
| `cli-roundtrip.sh`, `dispatch-roundtrip.sh`, `public-roundtrip.sh` | Individual solve/check round trips used by the two scripts above |
| `update-checksums.sh` | Regenerates the root `SHA256SUMS` after a change |
| `audit-evolution.py`, `archive-operational-run.py` | Recheck stored design-campaign routes and package an operational run |

Run `bash scripts/qualify.sh` from the project root. Use Linux with
Rust 1.85 or later and Cargo, JDK 21, Python 3.10 or later, Bash, GNU
`patch` and `sha256sum`, C and C++11 compilers, and `taskset`.
The supplied inputs and vendored sources allow the suite to run offline.

The suite checks the pinned Java source and reference JAR hashes, runs
Cargo's all-target test suite and builds the release binaries. It then
runs native CLI and fixed-fleet warm-start round trips, builds the Java
references, checks the Java distance/KNN fixtures against Rust, runs the
appendix selector differential and compares the full baseline and AHD
replays. The replays include applied moves, route openings, repair and
local-search states, and RNG and adaptive updates. A separate randomized
phase differential and rounded/unrounded replay supplement the fixed cases.

The public benchmark driver tests verify the manifest and the three adapter
formats. A live one-instance runner test uses three iterations per arm on
X-n101-k25, verifies five native/Java/HGS route sets and checks the generated
report. The runner picks a CPU available to the process. This tests program
integration without using stochastic timing as an acceptance threshold.
The benchmark campaigns and paper-duration profiles have separate runners
under `benchmarks/public`. The qualification script stops on the first failure.

Finally, the archive audit recomputes 1,772 public-corpus route sets from the pinned input files and checks completeness of the recorded campaigns. This reads the bundled evidence without rerunning the benchmark experiments.

## Final qualification

`bash scripts/qualify-final.sh` runs everything above and then the all-features Cargo tests, `candidate-check` and `candidate-info` for both compiled finalists, the design-campaign tests and replay comparison, the audit of 1,340 campaign route sets and the verification of the parameter-only and static selection records. It then runs the operational report, importer and adapter tests, verifies the held-out freeze and recomputes the stored primary, long-deadline and public diagnostic route snapshots.

The live OR-Tools and Gurobi adapter tests are skipped when those packages are not installed. To run them, install `benchmarks/operational/comparator-requirements.txt` in a Python environment with a usable Gurobi license and pass its interpreter as `PYTHON=path/to/python bash scripts/qualify-final.sh`.

The freeze check compares `Cargo.toml`, `build.rs`, every file under `src/` and the deployment binary with the hashes in `evidence/operational/freeze.json`. That record describes the serial solver of stages 0–7, commit `be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92`. The eight-thread and repair work changed `Cargo.toml` and `src/`, so on the current tree the script stops at this check with `frozen artifact hash mismatch`. The mismatch is the intended signal that the held-out timings belong to the earlier revision. To run the complete final qualification, use a separate checkout of that commit:

```sh
git worktree add --detach ../vrp-original be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92
(cd ../vrp-original && bash scripts/qualify-final.sh)
```

A shallow clone may first need `git fetch --depth 1 origin be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92`.

## Eight-thread and repair checks

These checks need the same tools as `qualify.sh`. They run no timed campaign.

```sh
git worktree add --detach ../vrp-original be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92   # once
(cd ../vrp-original && cargo build --release --locked --bin ails-rust)
bash scripts/qualify-parallel8.sh ../vrp-original/target/release/ails-rust
python3 -m unittest discover -s benchmarks/repair8 -p 'test_*.py'
REPAIR_TEST_MASK=262143 cargo test --locked --release --features repair-profile \
  --test repair_equivalence -- --test-threads=1
```

`qualify-parallel8.sh` takes the serial solver built from the stage 0–7 revision as its reference. Its replay step runs each of the eight workers' seeds through that reference and requires the same checked route bytes from the eight-thread build. The last two commands cover the repair analysis tools and compare the repair switches with the control path on generated states.

Four records pin the solver of a timed study, each for a different revision:

| Record | Revision it describes | Matches the current tree |
|---|---|---|
| `evidence/operational/freeze.json` | Stages 0–7, commit `be55b6b` | No |
| `evidence/parallel8/freeze.json` | The first eight-thread revision, before the repair work | No: 13 of its 61 files changed |
| `evidence/repair8/build.json` | The repair study's baseline and candidate, which is release 0.1.0 | The packing fallback, the registration of the VRPDDP and rich routing modules and Cargo metadata changed since this study. |
| `evidence/packing/qualification/freeze.json` | The packing study's executable, built from release 0.1.0 plus the packing changes | This executable predates the VRPDDP module and the release candidate metadata. |

To list the changed files of the third row:

```sh
python3 - <<'PY'
import hashlib, json
sources = json.load(open("evidence/repair8/build.json"))["builds"]["candidate"]["sources"]
changed = [p for p, h in sources.items() if hashlib.sha256(open(p, "rb").read()).hexdigest() != h]
print(len(sources), "files pinned,", len(changed), "changed", changed)
PY
```

The baseline of the repair study is the first eight-thread revision. It was delivered as a patch and is not a commit of this repository. A default build of the current tree takes the same repair control path, but it is a different executable from the archived baseline. The timed campaigns and their raw records are described in the [eight-thread guide](../benchmarks/parallel8/README.md) and the [repair guide](../benchmarks/repair8/README.md).

## Packing checks

These checks run no timed campaign either.

```sh
python3 -m unittest discover -s benchmarks/packing -p 'test_*.py'
cargo test --release --locked --features repair-candidate --lib forced_public_x \
  -- --ignored --nocapture > /tmp/x.log
python3 benchmarks/packing/parity.py --x-log /tmp/x.log
```

The forced sweep builds a packing start for all 100 public X instances under both fleet rules, and `parity.py` checks every route set independently. With a `repair-candidate` build of release 0.1.0, `python3 benchmarks/packing/parity.py --compare OLD NEW` requires the same exit codes, route bytes and worker counters for 36 fixed-work runs without the new options. To regenerate a report from the stored journal, copy `evidence/packing/qualification/trials.jsonl` to an empty directory and run `python3 benchmarks/packing/report.py` on it. See the [packing guide](../benchmarks/packing/README.md).

## Python package

```sh
bash scripts/qualify-python.sh
```

The script needs Python 3.10 or later and network access: pip downloads maturin, and Cargo downloads PyO3 for the bindings crate. The other qualification scripts stay offline.

- **Bindings crate.** `bindings/python/` is a crate of its own with its own `Cargo.lock`. The script runs `cargo fmt --check` and Clippy with `-D warnings` on it.
- **Tests.** `python/tests/` holds 65 tests. They cover instances from files and arrays, every solve option, statuses and proofs, warm starts, callbacks, eight threads, the checker, the oracle, route files, the VRPDDP bridge and rich routing.
- **Parity.** The tests run `target/release/ails-rust`, or the tool named by `VRP_CRAFT_CLI`, and require byte-identical plans for equal seeds and iteration budgets.
- **Documentation.** Two tests compare the type stubs and the [Python API](../docs/python-api.md) with the installed package: every public name, argument, attribute and result key must be declared and described.

The bindings do not touch `Cargo.toml`, `Cargo.lock`, `build.rs` or `src/`, so the frozen records above are unaffected.

## Checksums

The root `SHA256SUMS` lists every tracked file except itself. After changing any file, run `bash scripts/update-checksums.sh` and commit the result. Verify a checkout with `sha256sum --quiet -c SHA256SUMS`.
