# VRPDDP native ILS: PyVRP replay and ablations

## Ablations

Run these generated development cases from the repository root with Python 3.10 or later, Cargo and Rust. The harness builds one offline release binary for each arm from the same snapshot of the current sources. It applies edits in temporary directories and checks every witness with the independent VRPDDP verifier.

```sh
python benchmarks/vrpddp_parity/ablations.py \
  --output /tmp/vrpddp-fixed-work.jsonl \
  --iterations 500 --customers 24 --cpu 8
```

Omit `--cpu` to use the available affinity or choose a CPU in your process's affinity mask. The default runs both encodings on one generated case per demand family. Supply repeated `--case-seed` arguments to add cases, or `--arm`, `--mode`, or `--regime` to narrow the run. Each JSONL row contains the case seed and digest, compiler version, source and binary digests, raw search trace, and independently checked solution.

| Arm | Change |
| --- | --- |
| `reference` | Pinned controller and production local search |
| `hard_capacity` | Reject overloaded moves and insertions. Restore the feasible pre-perturbation state when no eligible insertion fits. Replace a load-infeasible random initialization with the paired feasible cover. |
| `no_history` | Accept only strict improvements over the current solution. The history bookkeeping still runs. |
| `no_exhaustive_best` | Skip the extra pass on a new best. The initialization still uses exhaustive local search. |
| `no_perturbation` | Omit removal and reinsertion. The restricted pass starts without active activities. |

For a fixed-work wheel comparison, install the wheel built from the same sources into an isolated environment and invoke the harness with that interpreter and `--arm reference --check-installed`. This compares the installed wheel's witnesses, objective, work counters, and deterministic trace fields against the isolated native driver. For time-budget diagnostics, use `--seconds` in place of `--iterations`. Elapsed time includes the driver setup and output. Use fixed-work results for trajectory comparisons.

## Equal-work comparison against PyVRP

Build a release wheel from this repository and install it into a native
benchmark environment. Install **PyVRP 0.14.1** in a reference environment.
The runner launches those interpreters in separate one-thread processes and
checks both expanded witnesses through the independent VRPDDP verifier.

```sh
python benchmarks/vrpddp_parity/equal_work.py \
  --rust-python /path/to/native-env/bin/python \
  --pyvrp-python /path/to/reference-env/bin/python \
  --iterations 1000 --repeats 3 --cpu 3 --output /tmp/equal-work.jsonl
```

The runner uses generated nine- and 200-customer matrices and both encodings.
Set `--case` or `--mode` for a smaller diagnostic. Use `--rust-path` for an
unpacked wheel instead of an installed package. Each paired row records the
expanded witnesses, feasibility and objective checks, operator counts, feasible
best events, penalty batches, extension hashes, solve wall and CPU times,
and subprocess wall times. If deterministic counters or costs differ, the runner
preserves the rows and returns an error. The reference timings include Python
callbacks for per-operator tracing.
