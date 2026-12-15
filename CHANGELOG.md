# Changelog

Notable changes to vrp-craft. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Version numbers are those of the Cargo package `ails-rust`, and a release tag is `v` followed by that version.

## Unreleased

- Add `ails_rust::rich` and `vrp_craft.rich` for hard service windows, a finite mixed fleet, required arcs, and budgeted or scenario delivery capacity.
- Include a checked warm start, bounded insertion and local search, graph expansion, a small exact solver, and independent synthetic qualification.

## [0.3.0] - 2026-12-14

Routing with divisible deliveries and pickups (VRPDDP), and the first release on PyPI. The CVRP solver is unchanged.

### Added

- **VRPDDP solver.** A separate Rust API (`ails_rust::vrpddp`) and executable (`vrpddp`) for routing in which a customer's delivery and pickup may be served by different vehicles. Paired and separate-service savings starts, neighbourhoods over single services, blocks, tails and pairs, exact repair of small route groups, reactive perturbation and tabu memory, two cooperating workers, warm starts and a bounded route pool. Every returned solution is checked by an independent load walk.
- **Python bridge.** `vrp_craft.vrpddp` with `solve`, `validate_solution` and a `vrpddp` console command. The search runs in-process and releases the interpreter lock. The optional HiGHS route master recombines the pool's routes.
- **Exact pricing.** `solve(..., master=True, pricing=True)` and `--master --pricing`. For instances whose routes hold at most 16 services, column generation with an exact Rust pricer solves the linear program over all routes, reports its value as a certified lower bound (`stats["lower_bound"]`), and solves integer masters over the routes of lowest reduced cost. When a master holds every route that could improve the answer, the answer is optimal and the solve returns early. Elsewhere the plain master runs. Rust: `ails_rust::vrpddp::Pricer`.
- **Benchmarks.** `benchmarks/vrpddp/`: an independent tiny oracle, a matrix generator, a capacity-band generator, a configuration runner and the pricing comparison. Recorded runs in `evidence/vrpddp-pricing/`.
- **PyPI.** Wheels for Linux on x86-64 and aarch64 (manylinux2014, CPython 3.10 and later through the stable ABI) and a source distribution, built and tested by `.github/workflows/python-package.yml` on every pull request and published from a GitHub release.

### Results

On eight generated cases with a 51.75-second budget, pricing returned a proven optimum on five, improved two of the others by 0.47% and 1.26%, and fell back to the plain master on the one case with long routes. At 6.75 seconds it lost 0.6% to 2.7% on three 199-customer cases. One run per case, details in the [VRPDDP guide](docs/vrpddp.md#exact-pricing).

### Notes

- The lower bound and the optimal status rely on the linear solver's tolerances.
- The Python package and the `vrpddp` command need `highspy` for the master and for pricing: `pip install "vrp-craft[master]"`.
- **Frozen records.** `evidence/repair8/build.json` describes release 0.1.0. The version and the new `vrpddp` module changed `Cargo.toml`, `Cargo.lock` and `src/` since. The CVRP code is unchanged.

## [0.2.0] - 2026-12-14

Two opt-in options for fixed fleets. With neither option set, a solve takes the same path as in 0.1.0.

### Added

- **Packing fallback.** When the ordinary starts are used up and time remains, a worker can try up to two bounded demand-packing passes. Each route starts with the heaviest remaining demand, and a distance-ordered subset sum fills the rest. A complete candidate goes through the existing checker before the normal search. Fixed fleets only, serial or with eight `independent` workers; the other parallel strategies reject it. Each worker is limited to 65,536 states, 2 million transitions, 4 million other counted operations and 8 MiB of extra buffers, and polls the stop condition at least every 256 counted units. A miss proves nothing.
  - Command line: `--packing-fallback`.
  - Python: `solve(..., packing_fallback=True)`.
  - Rust: `dispatch::DispatchExperiments`, `solve_dispatch_experimental` and `parallel::solve_dispatch_parallel_experimental`.
- **Early publication.** `--initial-publication off|sweep|moves|routes` offers checked improvements during the initial local search. `moves` publishes after the first intra-route sweep and then after committed inter-route moves 1, 17, 33 and so on. `VRP_PHASE_TRACE=1` writes phase records to stderr. Command line and Rust only.
- **Qualification of the fallback.** 5,472 timed trials on a newly drawn synthetic cohort with tight, loose, warm and impossible days. In the primary test (tight fleet, cold start, at most K routes, one thread, one second), the fallback returned a checked plan in time in 144 of 144 trials. Up to one million ordinary restarts returned 103 and standard dispatch 89. The fallback lost no timely success to either control. The [log](evidence/packing/README.md), the scored journal, the frozen schedule and the reports are in `evidence/packing/`.
- **Benchmark tools.** `benchmarks/packing/` holds the case generator, the campaign runner with a restartable journal, independent scoring, the audit, the report, the parity check against 0.1.0 and the [experiment guide](benchmarks/packing/README.md).

### Notes

- **Use the streamed plans.** In the primary test, 9 of the 144 timely plans with the fallback arrived only through the incumbent stream (`--incumbents`, `on_incumbent`), without a checked normal exit before the cutoff. A caller that waits for the process to end can miss them.
- **First-plan quality.** With eight workers, the very first published plan was more than 5% costlier than the control's first plan in nine comparisons. In all nine, a better plan followed within 1.18 ms. Do not commit to the first plan.
- **Cost.** The fallback is mainly a way to get a feasible plan. On the 103 primary successes shared with extra restarts, the mean final saving was 2.85% and the median 0.034%.
- **Scope.** One host (AMD EPYC 9V45, Rust 1.90.0) and one synthetic cohort. No operator workload was measured.
- **Frozen records.** `evidence/repair8/build.json` no longer matches the tree: the fallback changed seven of its pinned sources, and the version change touched `Cargo.toml` and `Cargo.lock`. Its timings describe 0.1.0. `evidence/packing/qualification/freeze.json` pins the binary, the runner and the input manifest of the new study.

## [0.1.0] - 2026-12-13

First release.

### Added

- **Solver.** A Rust port of the AILS-II metaheuristic for the capacitated vehicle routing problem, verified move by move against the Java reference. Removal rules: the AILS-II baseline, the four selectors published for AILS-AHD (`seed`, `pfd`, `ddd`, `en`), and two frozen finalists of this project's experiments (`designed`, `tuned`).
- **Fixed fleet.** At most K or exactly K nonempty routes, enforced in construction, repair, local search and incumbent acceptance.
- **Warm starts.** A previous plan is projected onto today's customers by stable ID, then accepted, repaired or rejected.
- **Deadlines.** A wall-clock budget that includes loading and setup, with every incumbent checked before it is reported.
- **Checker and oracle.** An independent route checker for cost, load, coverage and fleet use, and an exhaustive optimum for instances of up to eight customers.
- **Command line and library.** The `ails-rust` tool with `solve`, `check` and the candidate commands, and the `ails_rust` library with `solve_dispatch`.
- **Eight-thread dispatch.** `--threads 8` and `solve_dispatch_parallel` run eight searches in one process on a shared instance, with one deadline and one checked result. `independent` is the qualified strategy; `diverse`, `portfolio`, `portfolio-alternate` and `cooperative` are experimental. Serial solves are the default.
- **Faster repair, opt-in.** The `repair-candidate` Cargo feature selects a faster capacity-repair scan that returns byte-identical plans at equal work. `repair-experiments` and `repair-profile` are research builds.
- **Python package.** `vrp_craft`, built with PyO3 from a separate bindings crate. It solves from CVRPLIB files, cost matrices or coordinates and returns the same plans as the command line. It covers fixed and flexible fleets, warm starts, deadlines, eight threads, incumbent callbacks, the checker, the oracle and route files, and ships type stubs. The [Python API](docs/python-api.md) is the reference.
- **Benchmarks and evidence.**
  - Java/Rust differential harnesses and public CVRPLIB runs.
  - A held-out synthetic dispatch benchmark against OR-Tools Routing and Gurobi.
  - The eight-thread qualification against eight serial processes.
  - The repair study at equal work and at equal deadlines.
  - A comparison with OR-Tools Routing and HiGHS at one and eight threads, with a recheck of two of its cases.
- **Documentation.** README, Python API reference, library guide, selector reference, reference map, evidence guide, qualification notes, plans and logs.

### Notes

- The package and the command-line tool are named `ails-rust`. The package is not published on crates.io; use it as a Git dependency.
- The Python package is not published on PyPI. Install it from the repository; the build needs Rust.
- Three records pin the solver sources of the timed studies. `evidence/repair8/build.json` matches this release. The two earlier records describe earlier revisions; see "Reproducing the evidence" in the README.
- Timed results apply to the hosts, budgets and instances named in each log.

[0.3.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.3.0
[0.2.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.2.0
[0.1.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.1.0
