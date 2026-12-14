# VRPDDP verification and benchmarks

Run these commands from the Rust crate root. The generator and benchmark runner use the Python standard library. Install `highspy` in the Python environment to run the optional master comparison.

```sh
cargo test --test vrpddp
cargo build --release --bin vrpddp
python -m unittest discover -s benchmarks/vrpddp -v
```

The Rust integration test enumerates every possible route on two original three-customer instances. A set-partition dynamic program over those routes computes the unrestricted optimum. The tests compare the Rust route evaluator against an independent original-matrix load walk for every enumerated route. The Python tests check the JSON emitted directly by Rust and by the bridge, exercise malformed input and warm-start handling, and check the optional master.

After installing the `vrp_craft` package, run `python -m unittest discover -s python/tests -p test_vrpddp.py -v` to test in-process solving and warm starts through the installed API.

The runner invokes `python/vrp_craft/vrpddp.py` with `--binary` so all comparisons use the specified Rust CLI. Pass `--binary PATH` to the runner to select a build outside `target/release/vrpddp`.

```sh
python benchmarks/vrpddp/run.py --output /tmp/vrpddp-fixed \
  --iterations 100 --time-limit 5 \
  --instance-seed 9187 --instance-seed 24601 --seed 41 --seed 59 \
  --config serial --config independent --config cooperative --config pool --config master

python benchmarks/vrpddp/run.py --output /tmp/vrpddp-timed \
  --time-limit 10 --time-limit 60 --seed 41 --seed 59 --seed 83 \
  --config serial --config independent --config cooperative --config pool --config master

python benchmarks/vrpddp/run.py --output /tmp/vrpddp-high-diagnostic \
  --case high --time-limit 300 --seed 41 --config cooperative --config master
```

### Exact pricing

`bands.py` draws instances whose quantities lie in a band of the capacity, on a 100 x 100 square with the depot at the centre. `pricing.py` runs the installed package with the route master, with and without exact pricing, on eight generated cases at budgets of 6.75 and 51.75 seconds and writes one JSON line per run. Install `highspy` first.

```sh
python benchmarks/vrpddp/bands.py --size 199 --capacity 200 --clustered --seed 502 --output /tmp/band.json
python benchmarks/vrpddp/pricing.py --output /tmp/pricing.jsonl
python benchmarks/vrpddp/pricing.py --case band20-c199 --budget 51.75 --output /tmp/one.jsonl
```

The recorded runs and their summary are in [`evidence/vrpddp-pricing/`](../../evidence/vrpddp-pricing/README.md) and the [guide](../../docs/vrpddp.md#exact-pricing). The Rust unit tests compare the pricer with exhaustive route enumeration, and the Python tests compare a certified answer with an exhaustive set partition on two six-customer instances.

### Generator

The generator uses seed-controlled integer coordinates and rounds distances to the nearest integer. Low demand favors grouping delivery and pickup pairs. Mixed demand draws deliveries and pickups independently from three load bands. High demand uses clustered triples with differing delivery and pickup loads that favor splitting. Each generated matrix is shared across the selected solver seeds, budgets, and configurations. Use `--case` and `--size` to select a smaller subset for a smoke test. The fixed-work cap is per worker, so the equal-time runs provide the comparison at a common overall budget.

| Configuration | Workers | Exchange | Extra route pool | HiGHS master |
| --- | ---: | --- | ---: | --- |
| `serial` | 1 | No | 0 | No |
| `independent` | 2 | No | 0 | No |
| `cooperative` | 2 | Yes | 0 | No |
| `pool` | 2 | Yes | 16,000 | No |
| `master` | 2 | Yes | 16,000 | Yes |

On Linux the runner pins all solver processes to the first two CPUs in its assigned affinity mask. It records the original affinity, selected CPUs, cgroup CPU quota, binary and source fingerprints, Python and Rust versions, and Git revision where available in `manifest.json`. `runs.jsonl` has one row for every attempted run, including the matrix fingerprint, seeds, wall time, checked cost, route count, split fraction, solver stats, and errors. `within_requested_budget` compares the measured command wall time with its requested budget. An additional one-second grace permits output and process cleanup before the runner kills a timed-out process group.

Compare matching matrix fingerprints, solver seeds, and budgets. Compare `independent` with `cooperative` for incumbent exchange and `cooperative` with `pool` for route-pool overhead. Compare `pool` with `master` under the same total budget and `rust_cost` with `cost` within each `master` run to isolate the improvement from recombining its observed pool. A missing `highspy` installation appears in the solver's master status. The generated instances are independent of competition data.
