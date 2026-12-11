# Public CVRP qualification

The manifest contains the 100 X instances and ten AGS instances evaluated in
the [AILS-AHD paper](https://arxiv.org/abs/2602.23092v2). The BKS column is
the frozen comparison value from the June 17, 2026 revision, Appendix D.2 for X
and Table 4a for AGS. It is an upper bound and may differ from later CVRPLIB
records or the older solution files in the Java repository. Each row pins a
rounded EUC_2D input, capacity, customer count, depot-inclusive dimension and
paper split. The ten Appendix B.2 design instances carry `paper_design` labels
and are reported separately from the other X instances.

The instance files were retrieved from the [pinned Java AILS-II repository](https://github.com/vinymax10/AILS-CVRP/tree/e631331c76f001e652af9895e27f0fd8da8698c0/data).
The manifest carries the source SHA-256 and the benchmark SHA-256 for each.
AGS filenames and bytes are preserved except for transcoding Latin-1 text to
UTF-8 where needed. Leuven1 uses the upstream bare first-line name. The data
originates in [CVRPLIB](https://galgos.inf.puc-rio.br/cvrplib/). The upstream
Java source notice is in `../../vendor/ails-java/LICENSE`.

The eight-instance routine slice spans 100 to 1,000 customers, both sparse
and dense route counts and varied geography. X-n101-k25 has mixed random and
clustered customers, and X-n125-k30 has clustered customers and quadrant
demands. X-n420-k130 and X-n916-k207 exercise tight fleet packing, while
X-n573-k30 and X-n1001-k43 use fewer routes relative to their sizes. The slice
includes the two named paper design checks X-n251-k28 and X-n783-k48. Small
exhaustive tests and broad native corpus runs are kept separately from this
multi-solver pilot.

## Reproduce the paired runs

At the Rust project root with Rust, JDK 17+, Python 3, a C++11 compiler,
GNU patch and Linux taskset:

```bash
cargo build --release --bin ails-rust
bash validation/java-ahd/build.sh
bash benchmarks/public/hgs/build.sh
python3 benchmarks/public/bench.py --cpu 4 --time-ms 1000 \
  --out /tmp/ails-public-routine
python3 benchmarks/public/report.py /tmp/ails-public-routine
```

Choose an available CPU for the host. One process at a time runs on that
core, with arm order rotated across seeds. The default routine configuration
uses seeds 0–2, 25 iterations and a 200 ms time budget. The command above
sets a 1,000 ms timed budget. Both modes use the same seven arms, native
AILS-II, the native AHD seed/PFD/DDD/EN selectors, Java AILS-II, and HGS.
Use `--solvers` to select arms, including the reconstructed Java selectors.
Use `--instance NAME` and `--seed SEED` repeatedly for explicit subsets.

The runner independently verifies customer IDs and coverage, capacity, and
every rounded depot-to-depot arc. The benchmark uses flexible fleet CVRP.
It records the verified number of routes and does not impose the number
in each X identifier. Each trial includes stdout, stderr, checked routes,
a command and a record with timing, peak RSS from Linux `wait4`, and the
binary, instance and output hashes. Raw timed values include the measured
setup and search components as well as process elapsed time, which includes
startup and Java warmup. Reports pair identical instance, seed, clock and
budget settings, and retain every failed or skipped row. The bootstrap first
averages seed deltas within each instance, then resamples those instance
blocks 10,000 times and reports a 95% percentile interval for the mean
percentage-point gap difference. A single-instance group has no interval.

### Clock and work budgets

Timed mode gives all arms the same setup-plus-search wall budget. Java
runs a 15-iteration warmup before starting its measured solve. Rust and HGS
use native processes without a separate warmup. External elapsed time is
retained so startup and warmup overhead remain observable, and is separate
from the budgeted clock. Algorithms check deadlines at their own safe
boundaries, so a phase or local search call already underway can overrun;
the runner records the amount. HGS discards candidates reaching the
population after the deadline and retains earlier verified incumbents.
Java may decline a phase result that completes after its deadline. Exact
iteration mode uses HGS genetic offspring cycles and AILS outer search
iterations. Those units match in count and differ in algorithmic work,
including HGS's initial population. A budget comparable in latency is the
timed run. HGS has no AILS move or selector counters, and the CSV leaves
those fields blank.

### Paper profiles

| Profile | Set | Default seeds | Time per run | Default native/baseline arms |
|---|---|---|---|---|
| `paper-x` | 100 X | 0–29 | 3 × dimension seconds | All seven routine arms |
| `paper-ags` | 10 AGS | 0–9 | 3 × dimension seconds | Native AILS-II and EN |
| `paper-bks` | 10 AGS | 0 | 10 × dimension seconds | Native EN |

Dimension counts the depot. The paper describes 30 moderate-instance
replications and ten large-instance trials. It gives the long BKS search
duration without a separate replication count, so its driver defaults to
one run per instance and accepts extra `--seed` values.

```bash
python3 benchmarks/public/bench.py --profile paper-x --cpu 4 \
  --out /tmp/ails-paper-x
python3 benchmarks/public/bench.py --profile paper-ags --cpu 4 \
  --out /tmp/ails-paper-ags
python3 benchmarks/public/bench.py --profile paper-bks --cpu 4 \
  --out /tmp/ails-paper-bks
```

Trials finish independently. Restart the same command to continue from
atomic per-trial records. Pin the same CPU and unchanged binaries for a
coherent campaign. For sharding, use separate output roots and merge their
completed raw records after recording each shard's host and CPU. The serial
dense memory envelope defaults to 2,048 MiB. The runner explicitly marks
Java/HGS rows whose matrix and working allowance would exceed it. Native
distances use the exact on-demand backend on large instances. A watchdog
covers excessive setup or deadline overrun and marks killed runs as timeouts.
The profile definitions make paper-duration experiments reproducible; the
included results document the runs actually completed.

## HGS provenance

The supplied source is from [HGS-CVRP v1.0.0](https://github.com/vidalt/HGS-CVRP/tree/35b32d8e9552074f52444d51ea1fe8aec9055467),
commit `35b32d8e9552074f52444d51ea1fe8aec9055467`. The source archive
SHA-256 was `9960d2af419179fca26834b310bc95daef847c427ba5de31c6a3ac2c9eeabb9a`.
The original Program and license files are in `hgs/upstream/`.
`hgs/benchmark.patch` and `hgs/driver.cpp` add exact total-cycle limits, wall
deadlines, and benchmark metrics to a scratch copy. HGS's upstream
`-it` is a no-improvement patience limit, so its default CLI would not
enforce the equal-iteration protocol.

Use `python3 benchmarks/public/test_bench.py` to check the adapters, source
manifest and reporting code. In current runs the HGS build also builds a small
C process meter. It keeps the Python harness's high-water RSS out of each
solver's Linux `wait4` counter. Records from the earlier launch method have an
approximately 13 MiB RSS floor. Reports only compare memory ratios when both
solvers used the small launcher's counter.
