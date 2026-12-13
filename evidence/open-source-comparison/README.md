# vrp-craft vs OR-Tools and HiGHS C++ at one and eight threads

13 December 2026 · [GitHub b5b5db4](https://github.com/dietmarwo/vrp-craft/commit/b5b5db405044f9739d36575dedb87888c612a9cb) · 1,368 timed trials · three seeds per case, start and budget

**Keep one thread as the default for these short dispatches.** On all 120 feasible small-day trials, vrp-craft found the same route cost at one and eight threads. The median first verified plan arrived in 4.7 ms with one thread and 16.6 ms with eight. Eight workers helped on one tightly packed public instance, X-n101-k25, where serial construction exhausted its restarts. On larger problems a full first round of local search sometimes took longer than the deadline.

### Verified plans before the deadline

| Workload | Trials per setting | vrp-craft 1 | vrp-craft 8 | OR-Tools 1 | OR-Tools 8 | HiGHS 1 | HiGHS 8 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Small feasible days, 1 s | 120 | 120 | 120 | 114 | 114 | 72 | 70 |
| Larger recurring days, 1 s | 36 | 36 | 36 | 12 | 12 | 6 | 6 |
| Public E and X, 1 s | 24 | 21 | 23 | 15 | 12 | 3 | 3 |
| Public E and X, 5 s | 24 | 21 | 23 | 15 | 15 | 5 | 4 |

**Small dispatches.** The six OR-Tools misses at each setting all came from the same near-capacity day, grid-C-03 on January 24. Where both found plans, vrp-craft and OR-Tools tied 109 of 114 times at one thread and 108 of 114 at eight. The average difference was below 0.1% at either setting. HiGHS found fewer plans and vrp-craft cost 10.00% and 10.93% less on their joint successes. HiGHS alone proved all 24 impossible trials per setting within the deadline. These represent four distinct infeasible days.

**Larger recurring dispatches.** Each thread setting yielded 36 of 36 plans with vrp-craft, 12 with OR-Tools and six with HiGHS. On shared successes vrp-craft won every cost comparison against both. All six HiGHS successes were unchanged valid warm starts. Eight-thread vrp-craft cost 8.29% more on average than serial, with a median penalty of 0.43%. Two 250-stop runs explain most of the mean. Trial 1177 returned 12,126 against 4,475 serial, and trial 1279 returned 8,014 against 3,928. Each eight-thread run published only one timely plan.

**Public X instances.** At five seconds, serial vrp-craft found 15 of 18 plans and OR-Tools found nine. vrp-craft was cheaper on all nine shared successes by a mean 4.72%. At eight threads vrp-craft found 17 and OR-Tools nine. vrp-craft won eight of those nine pairs, with a mean saving of only 0.33% because of a large loss on X-n573. No HiGHS run on the six X cases returned a timely feasible route, so there is no paired X cost comparison to HiGHS. On the much smaller E-n13, HiGHS proved the optimum of 247 in all six five-second runs.

**What eight threads bought.** On the public X cases they recovered two extra vrp-craft plans at each deadline. On the 15 shared successes the eight-thread costs were 0.72% higher on average at one second and 3.52% higher at five. The five-second median penalty was only 0.04%. One 52.28% loss drove most of that mean. The VM ran eight busy searches, but these measurements give no basis for promising an eightfold speedup. The HiGHS pool reported eight threads where final diagnostics were available, yet the median CPU use was only 1.25 cores on the small feasible days.

### Two cases worth investigating

- **X-n101-k25** exposed the restart limit. Every serial vrp-craft trial returned without a plan in under 45 ms, even with a five-second budget. Eight workers found plans on seeds 31002 and 31003 at both budgets, costing 44,472 and 44,633 against the frozen reference of 27,591. A useful follow-up is to test additional packing attempts while time remains and measure both coverage and distance.
- **X-n573-k30** exposed the delay before the first improvement. In all six one-second vrp-craft runs, the log reported zero completed iterations and the only scored cost was 77,915. Single-thread OR-Tools averaged 55,789. At five seconds serial vrp-craft averaged 51,184. Eight workers got 51,178 and 51,131 on two seeds, while seed 31002 stayed at 77,915. A follow-up could publish checked improvements during initial local search and diversify the initial constructions.

### Scope

The 864 held-out trials use all 24 archived synthetic days with both cold and warm starts, including four impossible packing controls. The 216 larger synthetic trials use the repository’s [recurring-case generator](https://github.com/dietmarwo/vrp-craft/blob/b5b5db405044f9739d36575dedb87888c612a9cb/benchmarks/parallel8/workload.py) with series 53001 and 53003, covering 100 and 250 customers and exact fleets of 10 and 25. The 288 public runs use two E and six X cases, cold, at both one and five seconds. Each public case has a hard maximum fleet taken from its name. I selected a diagnostic slice of CVRPLIB to span sizes and fleet densities. These results describe this VM, configuration and workload. The cases and seeds are too few for a general ranking.

## What ran

I fetched [dietmarwo/vrp-craft at b5b5db4](https://github.com/dietmarwo/vrp-craft/tree/b5b5db405044f9739d36575dedb87888c612a9cb) and verified the commit against remote HEAD. The checkout includes PR #2. I used the same release executable for both thread counts, with the opt-in `repair-candidate` enabled. All 67 Rust tests passed. The benchmark harness and C++ adapters live outside the checkout. No solver source was changed.

| Solver | One thread | Eight threads |
|---|---|---|
| vrp-craft 0.1.0 | EN selector, up to eight restarts | Native `--threads 8 --strategy independent`, same limit per worker, shared deadline |
| [OR-Tools C++ 9.15.6755](https://github.com/google/or-tools/releases/tag/v9.15) | Routing with parallel cheapest insertion and guided local search | Eight independent Routing models in one process. Worker 0 retains the serial ordering. The other seven permute customer indices with seeded shuffles. All publish to one best-plan stream. |
| [HiGHS C++ 1.16.1](https://github.com/ERGO-Code/HiGHS/releases/tag/v1.16.1) | One MIP, one thread, parallel off | One MIP, eight threads, parallel on. Both MIP gap tolerances zero. |

OR-Tools uses the [repository’s selected routing configuration](https://github.com/dietmarwo/vrp-craft/blob/b5b5db405044f9739d36575dedb87888c612a9cb/benchmarks/operational/comparators.md). “Parallel” in the insertion rule describes how routes are built. Each Routing search uses one worker. The eight-way configuration is an application-level multi-start. Its benefits can include different tie breaks. OR-Tools’ SAT worker setting is one per model. The HiGHS adapter links the standalone static C++ library and uses incumbent callbacks. No Python solver binding or Gurobi license was involved.

**Same routing problem.** All customers are mandatory. Every nonempty route returns to the depot, observes one vehicle’s capacity, and counts against the same fleet limit. Cost includes both depot legs, using integer nearest-distance rounding or the supplied lower-triangle matrix for E-n13. For exact fleets, OR-Tools requires at least one customer stop per slot, including zero-demand stops. HiGHS uses the repository’s directed binary arc model with continuous load transitions, depot balance, fleet bounds, and additional order constraints for zero-demand cycles. Customer pairs that cannot share a vehicle have no connecting arc. This comparison tests that compact formulation under short deadlines. A different formulation, precomputed route pool or longer proof budget could change HiGHS results.

**Previous routes.** All warm trials receive the same historical route file. After projecting stable IDs, the C++ adapters stage a feasible prior and initialize the solver from it. HiGHS receives all arc decisions, cumulative loads and any zero-demand orders. An invalid or incomplete prior causes those adapters to start cold. vrp-craft can also repair a projection. Warm results include this implementation difference. The cold rows isolate performance without history. A warm incumbent can count even if the search never improves it.

## Measurement and interpretation

- Linux x86-64 VM, AMD EPYC 9V74, about 9.7 GiB RAM. Rust 1.90.0, GCC 14.2.0, Python 3.12.16. Solver subprocesses inherited CPU 0 or CPUs 0–7. The external observer used CPU 8 after launch. OpenMP, OpenBLAS and MKL thread limits were one.
- Each case, start, seed and budget forms one block. All six configurations ran in randomized order, one process at a time. Seeds were 31001, 31002 and 31003. Seed effects differ across solvers. Some searches can repeat exactly. The three repeats measure variability on these instances and do not provide three independent problems.
- The parent started a monotonic clock before process creation. Setup, input parsing, initial routes, search, streaming and independent plan validation all consume the budget. Each solver received the nominal budget minus 10 ms internally. The parent polled at approximately 1 ms intervals. Only complete plans checked by the external deadline qualified. Polling and scheduling add noise to short latencies.
- After cutoff, a nominal 100 ms cleanup allowance let processes return final diagnostics. The observer requested termination at the next poll if a process was still running. No later plan or proof counts. A solver’s final objective in its own log can differ from the scored cost. A missing plan means no timely verified incumbent. Only an explicit proof counts as infeasibility.
- **Coverage comes first.** In pair tables, “Both” counts trials with two timely plans. “First only” and “Second only” identify unmatched successes. W / T / L compares costs for the first solver on the common subset. Mean saving is the arithmetic mean of `100 × (second cost − first cost) / second cost` over those pairs. Positive favors the first solver. A missing plan never earns a cost of zero. Changing coverage can change which cases enter a mean.
- Case tables show mean checked cost over three seeds. A parenthesized count marks fewer than three successes. A dash means none. “First ms” and “Best ms” are median times to a first plan and to the first appearance of the winning cost, conditional on success. CPU / wall is the median of child CPU seconds divided by elapsed seconds per trial. CPU s is the mean total child CPU time per attempt, including cleanup and early exits. These numbers describe CPU use. The thread comparisons measure solution quality at equal deadlines.

## Validation and execution log

1. I checked the checkout against GitHub before and after the runs, built the three executables, and ran the Rust tests. During adapter testing I fixed a crash while reading the final OR-Tools objective by using the assignment’s objective accessor. The corrected executable was used throughout the timed campaign. The 24 short smoke trials are excluded.
2. The runner verified input checksums against the archived dispatch and X manifests. All 24 held-out HiGHS model row and column counts matched the repository’s archived MIP dimensions. The input audit also checked the packing argument for every infeasible day.
3. The runs took 28.9 minutes of aggregate subprocess wall time. All 1,368 scheduled trials are present in order. A total of 878 trials supplied at least one timely verified plan. The other trials include all 144 deliberate infeasibility controls.
4. The observer recomputed coverage, unique service, fleet use, capacity and route cost for every scored event. Offline replay matched all 12,659 scored events to their source streams. All 5,181 distinct case and route texts passed the Rust checker. No infeasible control produced a plan. The two on-time HiGHS optimality results on the small feasible days were both for grid-C-01 on January 23, cost 389, one thread, seed 31002, cold and warm.
5. **The timing results assume streamed dispatch.** The watchdog requested termination 261 times, with 238 confirmed SIGKILL exits. Late shutdown was especially frequent for the C++ solvers. The comparison uses already checked routes in these cases. If an application waits for normal process exit, it cannot rely on the coverage figures here. The evidence archive includes the exit codes and timing fields for every run.

The companion ZIP contains the C++ adapters, setup scripts, input manifest, trial CSV, native logs, incumbent streams, replay checks and table generator. The separate README explains how to validate the saved results or repeat the campaign from a clean directory.

## Held-out dispatch at one second

The 20 feasible dispatch days contain 14–28 customers. Subsets overlap across classifications. All 36 warm trials with an invalid projected start at each thread setting were marked repaired in the vrp-craft logs. All 24 valid projections per setting yielded a plan with every solver.

| Subset | Runs each | vrp-craft 1 | vrp-craft 8 | OR-Tools 1 | OR-Tools 8 | HiGHS 1 | HiGHS 8 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| All feasible | 120 | 120 | 120 | 114 | 114 | 72 | 70 |
| Cold | 60 | 60 | 60 | 57 | 57 | 32 | 28 |
| Warm, prior valid | 24 | 24 | 24 | 24 | 24 | 24 | 24 |
| Warm, repair needed | 36 | 36 | 36 | 33 | 33 | 16 | 18 |
| Recurring | 72 | 72 | 72 | 72 | 72 | 50 | 50 |
| Unchanged | 24 | 24 | 24 | 24 | 24 | 19 | 18 |
| Stress | 24 | 24 | 24 | 18 | 18 | 3 | 2 |

| First vs second | Both | First only | Second only | Neither | W / T / L | Saving |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 vs OR-Tools 1 | 114 | 6 | 0 | 0 | 2 / 109 / 3 | -0.070% |
| vrp-craft 1 vs HiGHS 1 | 72 | 48 | 0 | 0 | 53 / 19 / 0 | +9.999% |
| vrp-craft 8 vs OR-Tools 8 | 114 | 6 | 0 | 0 | 3 / 108 / 3 | +0.094% |
| vrp-craft 8 vs HiGHS 8 | 70 | 50 | 0 | 0 | 51 / 19 / 0 | +10.927% |
| vrp-craft 8 vs vrp-craft 1 | 120 | 0 | 0 | 0 | 0 / 120 / 0 | +0.000% |
| OR-Tools 8 vs OR-Tools 1 | 114 | 0 | 0 | 6 | 0 / 108 / 6 | -0.166% |
| HiGHS 8 vs HiGHS 1 | 67 | 3 | 5 | 45 | 7 / 51 / 9 | -4.792% |

| Solver | Plans | First ms | Best ms | CPU / wall | CPU s | SIGKILL |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 | 120/120 | 4.7 | 6.3 | 1.00 | 0.98 | 0 |
| vrp-craft 8 | 120/120 | 16.6 | 19.6 | 7.44 | 7.53 | 1 |
| OR-Tools 1 | 114/120 | 59.4 | 81.1 | 0.99 | 1.00 | 16 |
| OR-Tools 8 | 114/120 | 90.5 | 123.1 | 6.89 | 7.31 | 58 |
| HiGHS 1 | 72/120 | 53.1 | 400.3 | 0.99 | 0.99 | 7 |
| HiGHS 8 | 70/120 | 66.6 | 419.1 | 1.25 | 1.29 | 3 |

### Cold and warm cost comparisons

| Subset | First vs second | Both | First only | Second only | Neither | W / T / L | Saving |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cold | vrp-craft vs OR-Tools at 1 | 57 | 3 | 0 | 0 | 0 / 54 / 3 | -0.298% |
| cold | vrp-craft vs HiGHS at 1 | 32 | 28 | 0 | 0 | 29 / 3 / 0 | +13.539% |
| cold | vrp-craft vs OR-Tools at 8 | 57 | 3 | 0 | 0 | 0 / 54 / 3 | -0.095% |
| cold | vrp-craft vs HiGHS at 8 | 28 | 32 | 0 | 0 | 25 / 3 / 0 | +17.567% |
| warm | vrp-craft vs OR-Tools at 1 | 57 | 3 | 0 | 0 | 2 / 55 / 0 | +0.158% |
| warm | vrp-craft vs HiGHS at 1 | 40 | 20 | 0 | 0 | 24 / 16 / 0 | +7.166% |
| warm | vrp-craft vs OR-Tools at 8 | 57 | 3 | 0 | 0 | 3 / 54 / 0 | +0.284% |
| warm | vrp-craft vs HiGHS at 8 | 42 | 18 | 0 | 0 | 26 / 16 / 0 | +6.500% |

### Infeasibility controls

Each of the four controls has more demands above half capacity than vehicles, so each such customer needs its own vehicle. The route heuristics reported no plan. HiGHS certified infeasibility in every run.

| Solver | Runs | Plans | Proved within cutoff | Median wall ms |
| --- | ---: | ---: | ---: | ---: |
| vrp-craft 1 | 24 | 0 | 0 | 4.3 |
| vrp-craft 8 | 24 | 0 | 0 | 7.1 |
| OR-Tools 1 | 24 | 0 | 0 | 64.1 |
| OR-Tools 8 | 24 | 0 | 0 | 104.0 |
| HiGHS 1 | 24 | 0 | 24 | 10.1 |
| HiGHS 8 | 24 | 0 | 24 | 14.4 |

## Larger recurring days at one second

Day 1 changes demand and coordinates. Day 2 replaces 10% of customers. Day 3 overloads paired routes. Only day 1 leaves a complete, feasible prior. The same prior is offered for every warm run on that day. Case tables give mean cost and flag partial coverage in parentheses.

| Case | Start | vrp-craft 1 | vrp-craft 8 | OR-Tools 1 | OR-Tools 8 | HiGHS 1 | HiGHS 8 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| recurring-100-53001-day-1 | cold | 1,965.0 | 1,965.7 | — | — | — | — |
| recurring-100-53001-day-1 | warm | 1,963.0 | 1,963.3 | 2,017.0 | 2,023.3 | 2,936.0 | 2,936.0 |
| recurring-100-53001-day-2 | cold | 1,968.7 | 1,962.0 | — | — | — | — |
| recurring-100-53001-day-2 | warm | 1,963.0 | 1,966.3 | — | — | — | — |
| recurring-100-53001-day-3 | cold | 2,186.0 | 2,185.7 | 2,308.0 | 2,315.3 | — | — |
| recurring-100-53001-day-3 | warm | 2,184.3 | 2,185.7 | 2,308.0 | 2,315.3 | — | — |
| recurring-250-53003-day-1 | cold | 3,895.7 | 3,946.0 | — | — | — | — |
| recurring-250-53003-day-1 | warm | 3,906.3 | 3,982.0 | 5,162.3 | 6,704.0 | 7,167.0 | 7,167.0 |
| recurring-250-53003-day-2 | cold | 3,915.7 | 3,954.3 | — | — | — | — |
| recurring-250-53003-day-2 | warm | 3,891.7 | 5,275.3 | — | — | — | — |
| recurring-250-53003-day-3 | cold | 4,477.3 | 7,087.7 | — | — | — | — |
| recurring-250-53003-day-3 | warm | 4,456.7 | 4,536.0 | — | — | — | — |

| First vs second | Both | First only | Second only | Neither | W / T / L | Saving |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 vs OR-Tools 1 | 12 | 24 | 0 | 0 | 12 / 0 / 0 | +9.345% |
| vrp-craft 1 vs HiGHS 1 | 6 | 30 | 0 | 0 | 6 / 0 / 0 | +39.318% |
| vrp-craft 8 vs OR-Tools 8 | 12 | 24 | 0 | 0 | 12 / 0 / 0 | +13.676% |
| vrp-craft 8 vs HiGHS 8 | 6 | 30 | 0 | 0 | 6 / 0 / 0 | +38.784% |
| vrp-craft 8 vs vrp-craft 1 | 36 | 0 | 0 | 0 | 6 / 5 / 25 | -8.290% |
| OR-Tools 8 vs OR-Tools 1 | 12 | 0 | 0 | 24 | 0 / 2 / 10 | -7.788% |
| HiGHS 8 vs HiGHS 1 | 6 | 0 | 0 | 30 | 0 / 6 / 0 | +0.000% |

| Solver | Plans | First ms | Best ms | CPU / wall | CPU s | SIGKILL |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 | 36/36 | 10.3 | 828.8 | 0.97 | 0.97 | 1 |
| vrp-craft 8 | 36/36 | 22.8 | 747.2 | 7.23 | 7.47 | 2 |
| OR-Tools 1 | 12/36 | 79.9 | 347.0 | 1.00 | 0.63 | 3 |
| OR-Tools 8 | 12/36 | 153.1 | 909.7 | 6.21 | 6.27 | 14 |
| HiGHS 1 | 6/36 | 44.5 | 44.5 | 1.00 | 1.07 | 21 |
| HiGHS 8 | 6/36 | 32.1 | 32.1 | 1.10 | 1.31 | 24 |

## Public cases at 1 s

The E reference values come from the supplied instance comments. X values are the frozen [repository manifest](https://github.com/dietmarwo/vrp-craft/blob/b5b5db405044f9739d36575dedb87888c612a9cb/benchmarks/public/manifest.csv) values. Reference gaps use successful trials only. The X references are best-known upper bounds and can reflect different fleet assumptions. A lower average gap on a smaller subset does not imply better overall performance.

| Case | Ref | vrp-craft 1 | vrp-craft 8 | OR-Tools 1 | OR-Tools 8 | HiGHS 1 | HiGHS 8 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-n13-k4 | 247 | 247.0 | 247.0 | 247.0 | 247.3 | 247.3 | 247.3 |
| E-n22-k4 | 375 | 375.0 | 375.0 | 383.7 | 387.0 | — | — |
| X-n101-k25 | 27591 | — | 44,552.5 (2) | — | — | — | — |
| X-n120-k6 | 13332 | 13,413.3 | 13,520.0 | 14,186.7 | 14,573.3 | — | — |
| X-n125-k30 | 55539 | 55,651.0 | 55,828.7 | — | — | — | — |
| X-n251-k28 | 38684 | 39,063.0 | 39,615.7 | 40,704.0 | 41,133.7 | — | — |
| X-n420-k130 | 107798 | 108,512.3 | 109,675.3 | — | — | — | — |
| X-n573-k30 | 50673 | 77,915.0 | 77,915.0 | 55,789.0 | — | — | — |

| Solver | Plans | First ms | Best ms | CPU / wall | CPU s | SIGKILL |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 | 21/24 | 11.5 | 653.4 | 0.97 | 0.87 | 1 |
| vrp-craft 8 | 23/24 | 41.9 | 620.6 | 7.24 | 6.62 | 2 |
| OR-Tools 1 | 15/24 | 103.3 | 675.1 | 0.99 | 0.81 | 4 |
| OR-Tools 8 | 12/24 | 151.0 | 633.2 | 6.67 | 6.72 | 13 |
| HiGHS 1 | 3/24 | 60.3 | 479.4 | 1.00 | 1.07 | 13 |
| HiGHS 8 | 3/24 | 105.2 | 493.8 | 1.11 | 1.29 | 18 |

### Six X cases only

| First vs second | Both | First only | Second only | Neither | W / T / L | Saving |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 vs OR-Tools 1 | 9 | 6 | 0 | 3 | 6 / 0 / 3 | -10.059% |
| vrp-craft 1 vs HiGHS 1 | 0 | 15 | 0 | 3 | 0 / 0 / 0 | — |
| vrp-craft 8 vs OR-Tools 8 | 6 | 11 | 0 | 1 | 6 / 0 / 0 | +5.446% |
| vrp-craft 8 vs HiGHS 8 | 0 | 17 | 0 | 1 | 0 / 0 / 0 | — |
| vrp-craft 8 vs vrp-craft 1 | 15 | 2 | 0 | 1 | 1 / 3 / 11 | -0.721% |
| OR-Tools 8 vs OR-Tools 1 | 6 | 0 | 3 | 9 | 1 / 0 / 5 | -1.890% |
| HiGHS 8 vs HiGHS 1 | 0 | 0 | 0 | 18 | 0 / 0 / 0 | — |

| Solver | Verified | Mean gap to frozen reference | Best gap | Worst gap |
| --- | ---: | ---: | ---: | ---: |
| vrp-craft 1 | 15/18 | +11.243% | +0.013% | +53.760% |
| vrp-craft 8 | 17/18 | +17.793% | +0.286% | +61.767% |
| OR-Tools 1 | 9/18 | +7.243% | +5.222% | +10.574% |
| OR-Tools 8 | 6/18 | +7.822% | +5.064% | +9.976% |
| HiGHS 1 | 0/18 | — | — | — |
| HiGHS 8 | 0/18 | — | — | — |

## Public cases at 5 s

These are fresh processes with the same three seeds. Each case uses the same fleet limit as the one-second trial.

| Case | Ref | vrp-craft 1 | vrp-craft 8 | OR-Tools 1 | OR-Tools 8 | HiGHS 1 | HiGHS 8 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-n13-k4 | 247 | 247.0 | 247.0 | 247.0 | 247.0 | 247.0 | 247.0 |
| E-n22-k4 | 375 | 375.0 | 375.0 | 375.0 | 382.0 | 460.0 (2) | 477.0 (1) |
| X-n101-k25 | 27591 | — | 44,552.5 (2) | — | — | — | — |
| X-n120-k6 | 13332 | 13,333.0 | 13,333.0 | 13,939.7 | 14,166.3 | — | — |
| X-n125-k30 | 55539 | 55,564.3 | 55,553.3 | — | — | — | — |
| X-n251-k28 | 38684 | 38,849.7 | 38,897.3 | 40,523.0 | 40,625.7 | — | — |
| X-n420-k130 | 107798 | 108,073.3 | 108,204.0 | — | — | — | — |
| X-n573-k30 | 50673 | 51,184.0 | 60,074.7 | 54,263.7 | 54,980.7 | — | — |

| Solver | Plans | First ms | Best ms | CPU / wall | CPU s | SIGKILL |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 | 21/24 | 14.0 | 4,465.9 | 0.97 | 4.27 | 1 |
| vrp-craft 8 | 23/24 | 27.5 | 3,439.8 | 7.52 | 33.92 | 1 |
| OR-Tools 1 | 15/24 | 62.0 | 3,241.0 | 0.97 | 3.52 | 2 |
| OR-Tools 8 | 15/24 | 213.2 | 4,086.3 | 7.22 | 29.13 | 7 |
| HiGHS 1 | 5/24 | 110.5 | 1,116.9 | 0.99 | 4.64 | 14 |
| HiGHS 8 | 4/24 | 104.6 | 1,553.2 | 1.13 | 6.36 | 12 |

### Six X cases only

| First vs second | Both | First only | Second only | Neither | W / T / L | Saving |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 vs OR-Tools 1 | 9 | 6 | 0 | 3 | 9 / 0 / 0 | +4.715% |
| vrp-craft 1 vs HiGHS 1 | 0 | 15 | 0 | 3 | 0 / 0 / 0 | — |
| vrp-craft 8 vs OR-Tools 8 | 9 | 8 | 0 | 1 | 8 / 0 / 1 | +0.330% |
| vrp-craft 8 vs HiGHS 8 | 0 | 17 | 0 | 1 | 0 / 0 / 0 | — |
| vrp-craft 8 vs vrp-craft 1 | 15 | 2 | 0 | 1 | 4 / 1 / 10 | -3.520% |
| OR-Tools 8 vs OR-Tools 1 | 9 | 0 | 0 | 9 | 0 / 1 / 8 | -1.071% |
| HiGHS 8 vs HiGHS 1 | 0 | 0 | 0 | 18 | 0 / 0 / 0 | — |

| Solver | Verified | Mean gap to frozen reference | Best gap | Worst gap |
| --- | ---: | ---: | ---: | ---: |
| vrp-craft 1 | 15/18 | +0.349% | +0.000% | +1.214% |
| vrp-craft 8 | 17/18 | +10.676% | +0.000% | +61.767% |
| OR-Tools 1 | 9/18 | +5.466% | +3.420% | +7.173% |
| OR-Tools 8 | 9/18 | +6.593% | +4.831% | +9.342% |
| HiGHS 1 | 0/18 | — | — | — |
| HiGHS 8 | 0/18 | — | — | — |

## Timing and solver exits

Exit observed late includes time spent shutting down and any observer delay. A watchdog call can race with normal exit. SIGKILL counts confirmed terminations. The timing policy retained independently checked plans published before cutoff. A deployment that waits for process exit would see different availability. Peak thread counts come from sampling Linux task directories at roughly 25 ms intervals.

| Solver | Trials | Peak threads | Exit observed late | Watchdog calls | SIGKILL | CPU seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| vrp-craft 1 | 228 | 1 | 66 | 4 | 3 | 276.6 |
| vrp-craft 8 | 228 | 8 | 178 | 8 | 6 | 2,146.1 |
| OR-Tools 1 | 228 | 1 | 161 | 30 | 25 | 248.3 |
| OR-Tools 8 | 228 | 8 | 178 | 101 | 92 | 1,973.7 |
| HiGHS 1 | 228 | 1 | 183 | 56 | 55 | 295.2 |
| HiGHS 8 | 228 | 8 | 196 | 62 | 57 | 386.3 |

## Held-out case detail

The columns give mean cost over successful seeds. Parentheses give the number of successes when fewer than three. Dates belong to the synthetic data.

| Case | Start | vrp-craft 1 | vrp-craft 8 | OR-Tools 1 | OR-Tools 8 | HiGHS 1 | HiGHS 8 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| grid-C-01-2025-01-21 | cold | 357.0 | 357.0 | 357.0 | 357.0 | 383.3 | 371.3 |
| grid-C-01-2025-01-21 | warm | 357.0 | 357.0 | 357.0 | 357.0 | 357.0 | 357.0 |
| grid-C-02-2025-01-21 | cold | 416.0 | 416.0 | 416.0 | 416.0 | 449.5 (2) | 456.0 (2) |
| grid-C-02-2025-01-21 | warm | 416.0 | 416.0 | 416.0 | 416.0 | 416.0 | 416.0 |
| grid-C-03-2025-01-21 | cold | 493.0 | 493.0 | 493.0 | 493.0 | 1,267.0 (1) | 891.0 (2) |
| grid-C-03-2025-01-21 | warm | 493.0 | 493.0 | 493.0 | 493.0 | 510.3 | 527.7 |
| grid-C-04-2025-01-21 | cold | 481.0 | 481.0 | 481.0 | 481.0 | — | — |
| grid-C-04-2025-01-21 | warm | 481.0 | 481.0 | 481.0 | 481.0 | 505.0 | 505.0 |
| grid-C-01-2025-01-22 | cold | 357.0 | 357.0 | 357.0 | 357.0 | 413.0 | 358.7 |
| grid-C-01-2025-01-22 | warm | 357.0 | 357.0 | 357.0 | 357.0 | 357.0 | 357.0 |
| grid-C-02-2025-01-22 | cold | 416.0 | 416.0 | 416.0 | 416.0 | 509.7 | 538.0 (2) |
| grid-C-02-2025-01-22 | warm | 416.0 | 416.0 | 416.0 | 416.0 | 416.0 | 416.0 |
| grid-C-03-2025-01-22 | cold | 493.0 | 493.0 | 493.0 | 493.0 | 623.0 (1) | 1,267.0 (1) |
| grid-C-03-2025-01-22 | warm | 493.0 | 493.0 | 493.0 | 493.0 | 510.3 | 510.3 |
| grid-C-04-2025-01-22 | cold | 481.0 | 481.0 | 481.0 | 481.0 | — | — |
| grid-C-04-2025-01-22 | warm | 481.0 | 481.0 | 481.0 | 481.0 | 505.0 | 505.0 |
| grid-C-01-2025-01-23 | cold | 389.0 | 389.0 | 389.0 | 389.0 | 397.0 | 397.0 |
| grid-C-01-2025-01-23 | warm | 389.0 | 389.0 | 389.0 | 389.0 | 396.3 | 397.0 |
| grid-C-02-2025-01-23 | cold | 388.0 | 388.0 | 388.0 | 388.0 | 444.5 (2) | 728.0 (2) |
| grid-C-02-2025-01-23 | warm | 388.0 | 388.0 | 388.0 | 388.0 | 728.0 (2) | 698.0 (2) |
| grid-C-03-2025-01-23 | cold | 481.0 | 481.0 | 481.0 | 481.0 | 1,161.0 (1) | 1,161.0 (1) |
| grid-C-03-2025-01-23 | warm | 481.0 | 481.0 | 481.0 | 481.0 | 532.0 (1) | 870.0 (2) |
| grid-C-04-2025-01-23 | cold | 546.0 | 546.0 | 517.0 | 536.3 | — | — |
| grid-C-04-2025-01-23 | warm | 509.0 | 509.0 | 525.0 | 538.0 | — | — |
| grid-C-01-2025-01-24 | cold | 336.0 | 336.0 | 336.0 | 336.0 | 345.0 (2) | — |
| grid-C-01-2025-01-24 | warm | 336.0 | 336.0 | 336.0 | 336.0 | 347.0 (1) | 361.5 (2) |
| grid-C-02-2025-01-24 | cold | 464.0 | 464.0 | 464.0 | 464.0 | — | — |
| grid-C-02-2025-01-24 | warm | 464.0 | 464.0 | 464.0 | 464.0 | — | — |
| grid-C-03-2025-01-24 | cold | 552.0 | 552.0 | — | — | — | — |
| grid-C-03-2025-01-24 | warm | 552.0 | 552.0 | — | — | — | — |
| grid-C-04-2025-01-24 | cold | 568.0 | 568.0 | 568.0 | 568.0 | — | — |
| grid-C-04-2025-01-24 | warm | 568.0 | 568.0 | 568.0 | 568.0 | — | — |
| grid-C-01-2025-01-25 | cold | 353.0 | 353.0 | 353.0 | 353.0 | 354.3 | 354.3 |
| grid-C-01-2025-01-25 | warm | 353.0 | 353.0 | 353.0 | 353.0 | 359.7 | 354.3 |
| grid-C-02-2025-01-25 | cold | 410.0 | 410.0 | 410.0 | 410.0 | 498.7 | 498.7 |
| grid-C-02-2025-01-25 | warm | 410.0 | 410.0 | 410.0 | 410.0 | 498.7 | 490.7 |
| grid-C-03-2025-01-25 | cold | 492.0 | 492.0 | 492.0 | 492.0 | 626.0 | 815.0 |
| grid-C-03-2025-01-25 | warm | 492.0 | 492.0 | 492.0 | 492.0 | 785.0 | 506.0 |
| grid-C-04-2025-01-25 | cold | 445.0 | 445.0 | 445.0 | 445.0 | 530.0 (2) | — |
| grid-C-04-2025-01-25 | warm | 445.0 | 445.0 | 445.0 | 445.0 | — | — |
