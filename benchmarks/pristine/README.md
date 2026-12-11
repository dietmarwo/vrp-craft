# Pristine Java and native Rust at equal iterations

The four inputs are independent members of the frozen public routine slice. Each solver completed 30 AILS-II iterations for each of three measured runs per input. The Java classes come directly from upstream AILS-II at `e631331c76f001e652af9895e27f0fd8da8698c0`. The external validation launcher constructs the upstream solver, suppresses progress output, and serializes the final route list. The Rust executable runs its release-profile baseline with no selector configured.

Both solvers used a single pinned logical CPU and fresh processes. An unmeasured process per solver and input warmed filesystem and platform state. The measured JVMs start cold and their compilation, initialization and search are included in wall time. Java uses its normal stochastic seed initialization, while Rust uses seeds 0, 1 and 2. Run order varies within each instance/replicate block with a fixed launcher seed. Each route list is verified in Python by recomputing rounded Euclidean distance, demand, capacity and customer coverage. This is a fixed-iteration comparison and costs reflect independent stochastic trajectories.

Run from the project directory with Java 21, the Rust toolchain, Python 3, a C compiler and `taskset` available.

```sh
validation/java/build.sh
cargo build --release --bin ails-rust
benchmarks/pristine/compare.py --cpu 8 --out evidence/pristine
```

[Measured runs](../../evidence/pristine/runs.json) include commands, binary and instance hashes, external route IDs, independent objective and BKS gap, process wall time and Linux `wait4` peak RSS. A small C launcher forks the measured solver and records its resource usage directly. [Measured scatter and medians](../../evidence/pristine/summary.md) and [program logs](../../evidence/pristine/logs/) are available with the raw evidence. Native metrics are also preserved when emitted by the CLI.

All 24 measured routesets passed the independent checker. The ratio of median Java wall time to median Rust wall time ranged from 3.4 to 5.7 across the four inputs. Median peak RSS ranged from 1,808 to 17,808 KiB for Rust and 53,848 to 78,564 KiB for Java. Each solver had the lower median route cost on two inputs. The measured timings include fresh-process startup, and three independently seeded replicates per solver leave substantial uncertainty in cost differences.
