# Changelog

Notable changes to vrp-craft. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Version numbers are those of the Cargo package `ails-rust`, and a release tag is `v` followed by that version.

## [Unreleased]

## [0.7.0] - 2026-12-19

One opt-in Python function for passenger assignment on fixed trips. The Rust solver is unchanged apart from the version, and every existing function gives the answers of 0.6.2.

### Added

- **Fixed-route passenger assignment.** `vrp_craft.fixed_route.assign` finds a minimum-cost boarding plan for supplied, fleet-feasible shuttle trips. It accounts for passenger release times, shared seat capacity and weighted waiting and riding costs. See the [fixed-route assignment guide](docs/fixed-route.md).

### Results

Review measurements on generated cases. They describe these cases and this host only.

- `assign` agreed with a mixed-integer reference on 1,400 cases and was never worse than a supplied assignment (396 improved, 304 tied).
- Size: 2,924 passenger groups on 800 trips took 4.3 s and 16,685 groups on 500 trips 18.8 s, in pure Python. Memory stayed at or below 21 MB.

### Known limits

- The optimum holds for the supplied trips only; departures, vehicles and routes are not changed.
- `None` means that no assignment was found within the limit or that the trips cannot serve everyone. The two are not told apart, so keep your own answer.

## [0.6.2] - 2026-12-17

A faster VRPDDP iterated local search. No public function, argument or result key changes, every default is unchanged, and answers at a fixed iteration budget are those of 0.6.1. A run with a time limit completes more iterations, so its answer can differ.

### Changed

- **VRPDDP native iterated local search** (every strategy except `classic`) screens each candidate position before it builds a move. One pass computes the exact distance change of all six operators from closed forms. The operator loop runs only when one of them could beat the current load penalties. Answers, iteration counts and move counters at a fixed work budget are unchanged. Instances with more than 2,047 customers or with a distance of 2^58 or more keep the previous path.

### Results

Development measurements on generated instances and one two-core host. They describe these instances and this host only.

- **Fixed work**, `separate` and `joint`, 100 to 199 customers, five cases, best of three runs: 2.1 to 2.8 times the iterations per second of 0.6.1.
- **51 seconds**, `separate`, one worker, four cases: 1.8 to 2.2 times the iterations. Checked cost was lower on all four, by 0.02% to 0.74%. The trajectory is the same, so a longer run cannot end worse.
- **Replay against 0.6.1** at fixed work: 240 runs over the 19 strategies built on this search and the single-worker `classic` search, six instances, with and without a route pool. Routes, cost, pool size and every per-worker counter are identical. The two-worker `classic` search does not repeat between two runs of the same build and is not touched.

## [0.6.1] - 2026-12-16

Faster VRPDDP pricing and priced masters, rich routing, dial-a-ride and the route pool, from three rounds of paired performance experiments. No public function, argument or result key changes, and every default is unchanged.

### Changed

- **VRPDDP exact pricing** (`price_vrpddp`) is faster. Round one measured 11.76% less time over 24 complete pricing-worker comparisons.
- **Priced VRPDDP master** (`vrpddp.solve(..., pricing=True)`):
  - An integral linear-programming cover, checked independently, proves optimality without an integer master.
  - After complete, untruncated pricing, the exact integer master holds only the priced service sets and the incumbent.
  - A restricted incumbent ends the search only when it closes the global gap.
- **Rich routing.** Exact search abandons route prefixes that provably cannot be completed. Round two measured 92% less time on exact robust routing with 8 to 10 tasks and 19% less on warm budgeted robust loads. Fixed-work heuristic answers are unchanged.
- **Dial-a-ride and the route pool.** Route scheduling and fragment construction are faster, and fixed-iteration dial-a-ride answers are unchanged. The route pool bounds how many services the available routes can cover.
- A `stats` mapping reused across `vrpddp.solve` calls no longer keeps pricing keys from an earlier call.

### Fixed

- Native pricing could report `truncated=False` when the threshold tightening hit a tie, and `complete=True` when its node limit ran out exactly.
- The certified VRPDDP lower bound now allows for floating-point rounding. It takes the smaller of the dual sum and the linear value, and it needs a complete, untruncated pass that found no route.
- Every integer-master cover is rechecked with independently computed route costs before it is used. A checked cover below the bound drops the bound and sets `pricing_status` to `"inconsistent"`.
- A pricing worker that outlives its budget returns its last checked improvement, marked by `pricing_checkpoint`, instead of nothing.
- After a truncated pricing pass, the worker skips another pass that could not finish in the remaining generation time and keeps that time for the integer masters. Without this, the delivered patch did worse than 0.6.0 on clustered 199-customer instances: the round-three log has 1 win and 6 losses in 7 equal-time pairs.

### Results

Development measurements on generated instances. They describe these instances and hosts only.

- **Round three, public VRPDDP calls:** 18.5% less time with one worker and 16.7% with two.
- **Equal-time recheck after the last fix.** 6.75 seconds, two workers, priced master, on a shared two-core host, compared with 0.6.0 in alternating order. Over 31 paired runs on the eight standard pricing cases and five extra seeds for three of them, checked cost was better in 12, equal in 12 and worse in 7.
  - band10-c199: mean 7,149 compared with 7,157 over 7 seeds.
  - band20-c199: mean 8,752 compared with 8,739, within the run-to-run spread.
  - high-60: optimal in every run; optimality proved in 6 of 7 compared with 5 of 7; mean time 2.9 s compared with 4.0 s.

### Notes

- Version 0.6.1 in both crates and lockfiles. Install the Python package and its extension together.
- `evidence/repair8/build.json` describes an earlier solver revision; the CVRP search is unchanged.

## [0.6.0] - 2026-12-15

Opt-in VRPDDP experiments, a cooperative VRPDDP search with a shared route pool, and a dial-a-ride solver. Every default and every existing call are unchanged: fixed-work answers of the seven 0.5.0 strategies are identical to release 0.5.0.

### Added

- **Constructed starts for VRPDDP.** Eight two-worker strategies, `warm_nn`, `warm_tour`, `warm_diverse`, `warm_split`, `warm_regret`, `warm_restart`, `warm_trim` and `warm_fast`: nearest-neighbour and improved tours with optimal route cuts by dynamic programming, selective service splitting, regret insertion of independent services and restarts on stagnation. See [warm starts](docs/vrpddp-warm.md).
- **Population search for VRPDDP.** `population`, `population_joint`, `population_inherit` and `population_relink`: split-aware route inheritance, Bellman decoding, bidirectional path relinking, exact local repair and per-worker diagnostics. See [population search](docs/vrpddp-population.md).
- **`dual_elite`.** Joint and separate workers that exchange compatible checked covers.
- **`vrpddp.solve_cooperative`.** Time-shared dual and classic search with route recombination; profiles `standard`, `extended`, `adaptive` and `search`; LP-guided complementary columns, short-route enumeration and restricted repairs of 8 to 24 routes.
- **`vrp_craft.route_pool.RoutePool`.** A shared restricted route optimizer with optional HiGHS.
- **Dial-a-ride, `vrp_craft.darp` and `ails_rust::darp`.** Continuous-time search with paired insertions, route scheduling against ride and duration limits, fragment and portfolio cold starts and checked answers. An unsuccessful cold search returns `None`, which does not prove infeasibility.
- Generators, validators and paired development benchmarks under `benchmarks/` (`darp/`, `vrpddp/warm_starts.py`, `vrpddp/population.py`, `vrpddp/extended.py`, `cooperative.py`, `routing_followup.py`). See [cooperative routing](docs/cooperative-routing.md).

### Results

Development measurements, two workers per solve, generated instances. They describe these instances and hosts only.

- **Constructed starts.** On 12 freshly generated instances with 100 to 199 customers at about 52 seconds, `warm_trim` was cheaper than `dual` on 3 and dearer on 9 (mean 0.17% dearer, 95% interval −0.45% to +0.12%). `warm_nn` was cheaper on 6, equal on 1 and dearer on 5 (mean 0.04% cheaper, interval spanning zero).
- **Population search.** Against `dual` at the same budget, `population` won all six moderate-demand instances (mean 0.10% cheaper) and lost on light demands (mean 0.37% dearer). `population_joint` lost two of six fresh light-demand instances and won none.
- **Recommendation.** Keep `strategy="dual"` for VRPDDP. The new strategies are for experiments.

### Notes

- Version 0.6.0 in both crates and lockfiles. `evidence/repair8/build.json` describes an earlier solver revision; the CVRP search is unchanged.
- The package workflow additionally runs the dial-a-ride, elite, population and warm-start Rust tests and the dial-a-ride tool tests.

## [0.5.0] - 2026-12-15

A second VRPDDP search: a Rust port of PyVRP 0.14.1's iterated local search. It is opt-in; the original search and every existing call are unchanged.

### Added

- **Search strategies.** `vrpddp.solve(..., strategy=...)` (Python, and `vrpddp --strategy` on the command line) and `ails_rust::vrpddp::solve_with_strategy` (Rust). `joint` keeps each customer's delivery and pickup together; `separate` treats them as independent activities; `dual` runs both on a shared clock; `joint_classic` and `separate_classic` pair one of them with a classic worker; `adaptive` is an experiment with narrower neighborhoods and earlier penalty updates. `classic`, the default, is the original search. Paired strategies need `workers=2`, the others `workers=1`.
- **Search diagnostics.** With a non-classic strategy, `stats["ils_workers"]` lists each search worker's mode, cost, iterations, attempted and accepted moves per operator, first feasible and best events, penalty updates and restarts. Rust: `solve_traced`, `WorkerTrace`, `IlsTrace`, `IlsMode`.
- **`vrpddp.encode_routes(data, routes, joint=False)`** turns customer sequences (`joint=True`) or service sequences into a checked, depot-wrapped answer.
- **PyVRP replay.** `benchmarks/vrpddp_parity/equal_work.py` compares the fixed-work trajectories of both encodings with PyVRP 0.14.1 and fails on any difference; `ablations.py` runs controlled search ablations. The package workflow runs the replay on every pull request, and publishing waits for it.

### Results

Recorded when the search was added (Linux x86-64, CPython 3.12, Rust 1.100); see the [VRPDDP guide](docs/vrpddp.md#native-iterated-local-search).

- At 1,000 iterations both encodings repeat PyVRP's witnesses, objectives and move counts exactly on a 9- and a 200-customer case (327 and 274; 37,004 and 37,573).
- On 96 generated 100- to 200-customer instances at about 51 seconds, `dual` was cheaper than PyVRP on 19, equal on 77 and dearer on none (mean 0.051% cheaper). This shows a faithful port, not a better search.

### Licensing

- The search adapts PyVRP under the MIT License. Its notices are in `src/vrpddp/ils/PYVRP-LICENSE.md` and ship in the wheel as a license file. PyVRP is not a dependency of the package.

## [0.4.0] - 2026-12-14

Rich routing: one model for hard time windows, a finite heterogeneous fleet, required arcs and robust delivery capacity. The CVRP and VRPDDP solvers are unchanged.

### Added

- **Rich routing model.** `ails_rust::rich` and `vrp_craft.rich`. A task has one or more service modes (a point, or an oriented traversal of a required arc), a demand, an inclusive window on its service start and optional eligible vehicles. Each vehicle has its own depot, capacity, shift, fixed charge and variable rate. Travel cost and travel time are separate matrices, may be asymmetric and nonmetric, and mark a missing leg with -1 in both. Capacity is nominal, budgeted (the Gamma largest deviations on a route) or by scenario. `check` recomputes every route's clock, loads and cost with checked arithmetic; every returned plan passes it.
- **Heuristic.** Cheapest and sampled regret insertion over vehicles, positions and modes, a bounded ejection repair, relocation, exchange, direction changes and short reversals, seeded restarts and partial removal. A deterministic work limit and an optional cooperative time limit. A checked warm start is kept even at zero budget.
- **Search until the limit.** By default a heuristic run ends with its fixed restart schedule, often far below its limits. `until_limit=True` (Rust `Options::until_limit`) continues the schedule until the work or time limit; on small models the leftover work goes to route enumeration. At equal work and seed it is never worse than the default.
- **Exact solver.** `exact=True` for up to 12 tasks and 64 vehicles enumerates every feasible route per vehicle and combines the cheapest route for each vehicle and task set in a layered dynamic program. Only a completed run reports `optimal` or `infeasible`.
- **Required arcs.** `Network` computes shortest deadhead paths with edge witnesses for up to 2,048 vertices, builds the service modes of a required edge and expands a plan into traversals of the original edges, keeping the IDs of parallel edges.
- **Qualification.** `benchmarks/rich/qualify.py` compares the solver with an independent brute-force oracle on 128 generated tiny cases and runs larger generated cases cold and warm. The package workflow runs it and `examples/rich.py` on every pull request.

### Results

Generated cases only, one host:

- **Tiny cases** (4 to 7 tasks, 96 feasible, 32 infeasible): every exact answer matched the oracle. At 2,000 work units the heuristic found a plan for all 96 feasible cases and the optimum for 93, with a mean gap of 0.26%.
- **Stress cases** (40 instances with 18 to 72 tasks and all four features, three seeds each): cold runs found a plan in 97 of 120 runs at 100,000 work units and in 116 of 120 at 1,000,000. Warm runs kept and improved the planted plan in all 120.
- **`until_limit`** on the same stress cases at 1,000,000 work units: cold plans 4.5% cheaper on average (cheaper in 90 of 116 runs, never dearer), warm plans 3.7% cheaper. On five of these cases, one two-second run beat the best of 57 to 200 default runs in the same time in 14 of 15 trials. Default results are unchanged.

Details in the [qualification guide](benchmarks/rich/README.md).

### Notes

- Without `until_limit`, a larger work or time limit does not lengthen a heuristic run. With it, set a finite `max_work` or a `time_limit`.
- Each vehicle makes at most one trip. Split service, pickup precedence, soft windows, uncertain travel times and fractional Gamma are not modeled.
- **Frozen records.** The version and the new `rich` module changed `Cargo.toml`, `Cargo.lock` and `src/` since `evidence/repair8/build.json`. The CVRP code is unchanged.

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

[0.7.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.7.0
[0.6.2]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.6.2
[0.6.1]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.6.1
[0.6.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.6.0
[0.5.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.5.0
[0.4.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.4.0
[0.3.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.3.0
[0.2.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.2.0
[0.1.0]: https://github.com/dietmarwo/vrp-craft/releases/tag/v0.1.0
