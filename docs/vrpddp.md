# Divisible deliveries and pickups

Use the VRPDDP solver when one vehicle can deliver to a customer and another can collect goods from the same customer. The delivery and pickup are each indivisible. The number of vehicles is unrestricted. For fixed-fleet, one-visit CVRP, use the existing [dispatch API](python-api.md).

## Try it from Python

From the repository root, install the patched checkout with `python -m pip install .` or install a compatible wheel. The optional `master` extra adds HiGHS for recombining complete routes. The wheel contains the Rust extension. It needs neither a local Cargo installation nor an external executable.

```python
from vrp_craft import vrpddp

data = {
    "num_customers": 2,
    "vehicle_capacity": 10,
    "customers": [
        {"id": 1, "delivery_demand": 8, "pickup_demand": 2},
        {"id": 2, "delivery_demand": 2, "pickup_demand": 8},
    ],
    "distance_matrix": [[0, 6, 7], [6, 0, 1], [7, 1, 0]],
}

stats = {}
answer = vrpddp.solve(data, time_limit=0.25, workers=2, seed=41, stats=stats)
assert vrpddp.validate_solution(data, answer) == answer["objective_value"]
print(answer["routes"], stats["cost"])
again = vrpddp.solve(data, time_limit=0.25, warm_start=answer, master=True)
assert again["objective_value"] <= answer["objective_value"]
```

The matrix is symmetric and includes the depot at index zero. All entries are nonnegative integers. Distances come directly from that matrix. Each service quantity is an integer in the closed interval from zero to capacity. IDs run from 1 to n. The route representation uses i for delivery to i and n+i for pickup at i. Both map to the same location. For the example, route `[0, 1, 3, 2, 4, 0]` costs 14. Its loads are 10, 2, 4, 2 and 10. Reversing a consecutive pickup and delivery for the same customer into pickup-first order is forbidden.

The JSON output contains `objective_value`, depot-wrapped `routes` and `routes_detailed`. The validator recomputes cost from the matrix, walks the load, checks each expanded service exactly once and verifies every detailed record. A warm start must use the same expanded IDs and be feasible for this precise instance. A routes-only warm start is sufficient. Invalid supplied data raises an exception.

## Commands

```sh
python benchmarks/vrpddp/generate.py mixed --seed 9187 --output /tmp/matrix.json
vrpddp --instance /tmp/matrix.json --workers 2 --time-limit 5 --seed 41 \
  --master --output /tmp/answer.json --stats /tmp/stats.json

cargo build --locked --release --bin vrpddp
target/release/vrpddp --instance /tmp/matrix.json --workers 1 --seed 41 \
  --no-time-limit --iterations 500 --output /tmp/rust.json
```

The first command after generation is the installed Python entry point. The second solver is the Rust-only executable. It can export route columns via `--pool PATH --pool-limit 16000`. Python can use the executable with `--binary PATH` when comparing builds. The installed Python default is the in-process binding, which releases the GIL during native search.

## Rust API

```rust
use ails_rust::vrpddp::{solve, Instance, Options};
use std::time::Duration;

fn main() -> Result<(), String> {
    let problem = Instance::new(
        10, vec![8, 2], vec![2, 8],
        vec![vec![0,6,7], vec![6,0,1], vec![7,1,0]],
    )?;
    let options = Options {
        seed: 41, workers: 2, time_limit: Some(Duration::from_millis(250)),
        ..Options::default()
    };
    let run = solve(&problem, &options, None)?;
    assert_eq!(problem.evaluate(&run.best.routes)?, run.best);
    let next = solve(&problem, &options, Some(&run.best))?;
    assert!(next.best.cost <= run.best.cost);
    Ok(())
}
```

Rust routes omit both depot endpoints. Use `Instance::evaluate` to validate a complete solution. The fast `route_cost` method checks a single sequence's load, arcs and cost. Full coverage and duplicate detection belong to `evaluate`. Configure `iterations` per worker. For repeatable fixed work set Rust `time_limit: None` or Python `time_limit=None`, a finite iteration count, one worker and no master. A wall-clock budget or cooperative scheduling can change the answer across runs. Zero search time keeps a validated start.

## Search and interpretation

1. Start with one delivery-then-pickup route per customer. Compare a checked warm start, paired savings and separate-service savings. Only an improvement can displace the best solution.
2. Search around a service and its geographic neighbors. Move single services and blocks, exchange and reverse segments, swap route tails, rejoin separated pairs and periodically repartition small groups exactly. Prefix and suffix summaries account for load peaks. Validate new best plans with an independent direct walk.
3. Adjust perturbations when progress stalls. Tabu memory discourages immediate returns. Workers use different seed streams and can exchange better verified plans under a shared clock. Set `cooperate=False` for independent searches.
4. When requested, retain a bounded pool of alternative feasible routes plus the incumbent. Columns with the same services compete on cost. The optional Python master enforces exactly one selected route for each of the 2n services. It runs in a time-bounded child and accepts only checked improvements. A missing solver, timeout or rejected master result leaves the native incumbent available.

Inspect `rust_cost`, `master_cost`, `master_status`, `pool_size`, `iterations` and `elapsed_seconds` in the statistics. An optimal master solves only the retained columns. Local exact repair covers only its selected customers. Neither certifies a global optimum. Use an external deadline margin for interpreter startup, input, pool merging, verification, serialization and termination. This library does not supervise a competition submission.

See [tests and comparisons](../benchmarks/vrpddp/README.md) for the independent small-instance oracle and paired experiments. The [development plan](vrpddp-plan.md) describes the literature, model assumptions and remaining qualification steps.

## Building the Python distribution

Use a clean Linux checkout, a supported Rust toolchain, Python 3.10+, `sha256sum` and maturin. The existing binding crate depends on the local solver by path. No Rust registry upload is involved.

```sh
python -m pip install 'maturin>=1.9.4,<2' auditwheel
maturin build --release --locked --sdist --interpreter python3 \
  --compatibility manylinux_2_34 --out dist
auditwheel show dist/*.whl
python -m venv /tmp/vrp-wheel-test
/tmp/vrp-wheel-test/bin/python -m pip install --no-index dist/*.whl
/tmp/vrp-wheel-test/bin/python -m unittest discover -s python/tests
```

For x86-64 Linux the candidate targets CPython 3.10+ using the stable ABI and glibc 2.34 or newer. Build and audit a matching wheel on each additional target before distribution. The source distribution uses Cargo's include list to avoid shipping the benchmark corpus. Review the contents and rebuild from the source archive before publishing. A PyPI upload is separate from these local checks.
