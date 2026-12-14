# VRPDDP exact pricing · comparison runs

14 December 2026 · vrp-craft 0.3.0 · `benchmarks/vrpddp/pricing.py`

`runs.jsonl` holds 32 runs: eight generated cases, budgets of 6.75 and 51.75 seconds, and the route master with and without exact pricing. Each row records the cost checked again from the matrix, the wall time, the search's own cost, the master and pricing status, the lower bound and the linear-program value where column generation finished, and the environment.

Environment: two-CPU Intel Xeon at 2.30 GHz, Linux x86-64, Python 3.12.13, highspy 1.15.1, two workers, seed 41. The wheel was built from this tree with `maturin build --release --locked`. One run per configuration, one after another, with no other load.

Regenerate with

```sh
python -m pip install "vrp-craft[master]"
python benchmarks/vrpddp/pricing.py --output runs.jsonl
```

The cases are rebuilt from their seeds. Timings and the results of runs that stop at the deadline will differ on another host and between repeats. Runs that report `master_status` `"optimal"` with pricing should repeat their cost.

The summary table is in the [VRPDDP guide](../../docs/vrpddp.md#exact-pricing).
