# Changelog

Notable changes to vrp-craft. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Version numbers are those of the Cargo package `ails-rust`, and a release tag is `v` followed by that version.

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

[0.1.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.1.0
