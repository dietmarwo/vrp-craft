# Offline qualification

| Script | Purpose |
|---|---|
| `qualify-parallel8.sh PATH-TO-REFERENCE` | Rust and Java regression suite plus deterministic replay against the pinned executable. See [eight-worker qualification](../benchmarks/parallel8/README.md). |
| `qualify.sh` | Stages 0–5: tests, release build, round trips, Java differentials and the public route audit |
| `qualify-final.sh` | Runs `qualify.sh`, then the stage 6–7 checks described at the end of this page |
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

The freeze check compares `Cargo.toml`, `build.rs`, every file under `src/` and the deployment binary with the hashes in `evidence/operational/freeze.json`. It fails after any change to those files until a new freeze is sealed with `benchmarks/operational/freeze.py`.

## Checksums

The root `SHA256SUMS` lists every tracked file except itself. After changing any file, run `bash scripts/update-checksums.sh` and commit the result. Verify a checkout with `sha256sum --quiet -c SHA256SUMS`.
