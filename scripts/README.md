# Offline qualification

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
