# vrp-craft · Tight-fleet qualification

**14 December 2026 · All 5,472 scheduled trials complete**

**Retain the optional packing fallback for tight fleets starting without a prior plan.** In the primary one-second serial test, the fallback returned 144 timely plans, extra restarts returned 103 and ordinary dispatch returned 89. The fallback recovered 41 trials on 14 of 48 days compared with extra restarts. It lost no timely success against either control. Mean final cost fell 2.85% on the 103 successes shared with extra restarts, though the median saving was only 0.034%.

The supported use is a dispatcher that listens to verified updates and keeps the cheapest plan through the deadline. For the primary test, only 135 of the 144 packing runs provided a checked normal exit before cutoff. A caller waiting solely for the process to finish would miss nine timely results. Keep early publication and packing independently selectable. Leave both defaults unchanged.

## Holdout decision

A is standard dispatch with eight restarts. B allows up to one million ordinary restarts within the same deadline. C adds the bounded packing fallback after eight restarts. All three use the frozen candidate build with the same selector. The separate test of early publication was off for this comparison.

| Feasible workload | Trials per arm | A | B | C | Additional C successes over B |
|---|---:|---:|---:|---:|---:|
| Tight, cold | 1,152 | 740 | 867 | 1,152 | 285 |
| Tight, warm | 288 | 288 | 288 | 288 | 0 |
| Loose, cold | 288 | 288 | 288 | 288 | 0 |
| **Total** | **1,728** | **1,316** | **1,443** | **1,728** | **285** |

All 285 extra successes against B occurred on 15 of the 24 cold days with **0–0.1% fleet slack**. They span all three instance sizes, with 100, 132 and 53 gains at 100, 250 and 500 customers respectively. No gain appeared in the 0.5–2% band, on the warm profiles or with loose fleets. Existing dispatch was sufficient there. These 285 paired observations reuse days and seeds. The 412 gains against A overlap the B comparison and must be counted separately.

### Cold tight fleets by operating condition

Each row covers the same 48 days with three seeds per day. Each arm has 144 trials per row. The gain is C minus B in percentage points. The first row was the prespecified primary test. The other seven intervals are descriptive, with no adjustment for multiple comparisons. The mean paired saving uses the final cost on common successes only.

| Fleet | Workers | Limit | A | B | C | Extra plans vs B | Days helped | Gain in pp [95% interval] | Mean final cost saving vs B |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| At most K | 1 | 1 s | 89 | 103 | 144 | 41 | 14 | 28.47 [16.67, 41.67] | 2.85% |
| At most K | 1 | 5 s | 89 | 108 | 144 | 36 | 12 | 25.00 [12.50, 37.50] | 1.55% |
| At most K | 8 | 1 s | 96 | 111 | 144 | 33 | 11 | 22.92 [12.50, 35.42] | 4.14% |
| At most K | 8 | 5 s | 96 | 112 | 144 | 32 | 11 | 22.22 [11.81, 34.72] | 1.76% |
| Exact K | 1 | 1 s | 89 | 102 | 144 | 42 | 15 | 29.17 [17.36, 42.36] | 2.91% |
| Exact K | 1 | 5 s | 89 | 108 | 144 | 36 | 12 | 25.00 [12.50, 37.50] | 2.14% |
| Exact K | 8 | 1 s | 96 | 111 | 144 | 33 | 11 | 22.92 [12.50, 35.42] | 4.10% |
| Exact K | 8 | 5 s | 96 | 112 | 144 | 32 | 11 | 22.22 [11.81, 34.72] | 2.19% |

The primary gain over ordinary dispatch was 38.19 points, with a 95% interval of 25.00 to 52.08 points. Against extra restarts the independent eight-worker test also improved coverage at one second, with 33 gains on 11 days and no losses. The one- and eight-worker results each support opt-in use with either fleet rule at the tested deadlines. They do not establish a benefit from switching thread counts.

### Time to a verified plan

The primary latency figures are in milliseconds. The mean assigns the full deadline to a miss. The success percentiles describe only trials that returned a timely plan.

| Arm | Timely | Timely normal exit | Capped mean | Median on success | p95 on success |
|---|---:|---:|---:|---:|---:|
| A | 89 | 86 | 388.80 | 8.29 | 21.74 |
| B | 103 | 97 | 314.22 | 9.38 | 182.91 |
| C | 144 | 135 | 15.48 | 12.74 | 39.89 |

B was quicker at its successful median. C reduced the capped mean by 298.74 ms because it avoided the misses and long waits. Over all feasible profiles, 63 of C’s 1,728 successes depended on the streamed result for timely availability.

### Cost and the limits of the result

On primary successes shared with B, C won 58, tied 18 and lost 27 on final cost. The largest increase was 0.68%. Restricting to the 89 primary trials solved by all three arms reduced the mean saving against B to 0.24%. The strongest reason to use packing is the chance of obtaining a feasible plan.

Across all common feasible successes, the mean final saving was 1.64% versus B and 0.35% versus A. The median was zero against both. C lost on final cost 464 times against B and 454 times against A. No stratum exceeded a 1% mean increase and no final result exceeded the 5% individual review threshold. Trial `004831` was the worst at 92,616 against 88,631 for both controls, a 4.50% increase. All three began at 164,489. No worker attempted packing in that block. The traces show different improvement times within the one-second budget.

C actually ran packing in all 285 recoveries against B. Those final costs were 37.21–75.90% below the constructed feasible witness, with a median reduction of 60.86%. Witnesses certify feasibility only. They were generated from planted loads and provide no measure of distance to optimality.

### Why first-plan quality needs a separate decision

Nine first-cost comparisons across seven eight-worker blocks exceeded the 5% review threshold. The flags included six comparisons against B and three against A. All concerned 100-customer problems. In all nine, C reached or beat the control’s first cost within 1.18 ms of C’s own first verified update. The largest final disadvantage among the flagged comparisons was 0.163%.

| C trial IDs | What the event stream showed |
|---|---|
| `003064`, `002868` | No worker ran packing. Different ordinary workers published first. The largest initial penalty was 29.85% against A. C improved from 32,803 to 25,263 in 0.12 ms. |
| `003258`, `004098`, `004277` | The first worker used ordinary construction while five other workers tried packing. On the exact-fleet runs, worker 4 published 25,836 before worker 3’s 20,629. |
| `003275`, `005134` | The packing start cost 42,650 versus B’s 40,530, a 5.23% disadvantage. C beat that cost within 12.24 ms of launch in both runs. B took over three seconds to return its first plan. C finished 8.83% and 10.26% cheaper. |

**Reproduction.** After sealing the main results, I reran each flagged block three times in randomized order with the original solver seeds and settings, using order seed 348217. C and B succeeded in all 21 repeats each, and A in 15. Eight first-cost flags recurred in seven repeat blocks. Six arose from the same two packing starts. The other two came from one repeat with different ordinary workers publishing first. The worst final increase in these repeats was 0.13%. Both checkers passed 1,110 updates and 57 final responses, with 423 distinct plans and no late events. Two script import conflicts affected the diagnostic setup and replay. I fixed the helper imports and retained all 63 original diagnostic rows. The solver and frozen scoring scripts did not change.

These observations support using the best timely plan. They leave a material quality risk if an operator must use the very first plan, particularly with eight independent workers. The separate diagnostic CSV provides timings, worker IDs, and links by trial ID for both original and repeated comparisons.

## Protocol and validation

The run used a newly drawn master seed 5679716850184934713, solver seeds 61001–61003, 48 tight and 12 loose feasible days, 12 additional warm histories, four impossible controls and both fleet rules. All 144 feasible profiles and 24 prior-route checks passed independently before running. The generator, candidate and analysis were pinned before drawing the seed. Input witnesses were kept out of solver arguments.

The parent timer starts before launch. Internal budgets are 990 and 4,990 ms. Only plans checked by the independent observer strictly before the external deadline count. Three treatments run in randomized order in each block. There is no time credit for late output, an early failed solve or a missing route.

The synthetic cohort used 100, 250 and 500 customers with 25, 50 and 75 vehicles, dispersed and clustered coordinates, and two fleet rules. Coverage differences average seeds within days, then resample whole days 10,000 times with analysis seed 63001. The 12 prior-day profiles reuse tight days. We analyzed them separately. The virtual host reported nine distinct cores. CPU quota and throttling data were unavailable. These timings describe this host and solver build.

The runner resumed after 1,531 and 4,546 journaled trials. The same executable, host description, inputs and schedule passed the restart checks. Two uncommitted A attempts, IDs `001531` and `004546`, were restarted in their original slots. Both checkers separately validated their 115 and 29 complete events. Those events are excluded from all qualification scores. The final journal matches all 1,824 A/B/C blocks exactly once.

### Independent checks and resource limits

| Check | Result |
|---|---|
| External score and offline replay | 238,362 complete stream events and 4,487 successful final responses passed independent Python checks. The Rust checker accepted all 164,424 distinct plans under their recorded models and fleet rules. |
| Deadline handling | No fragments. B trial `001361` emitted a cost of 53,468 at 4,989.928 ms internally. Verification completed at 5,011.626 ms. Scoring retained 53,469, checked at 4,995.195 ms. |
| Impossible controls | Zero plans in 288 trials. All 144 elementary cases returned a valid proof. The 144 packing contradictions returned undecided. No false proofs, unexpected exits or forced kills. |
| Packing work | 448 feasible trials and 48 impossible trials attempted the fallback. Workers reported 1,952 successes and 216 misses. No worker exceeded two passes, 51,221 transitions, 466,202 other operations or 85,512 counted buffer bytes. |
| Time and memory | Maximum reported packing time was 6.816 ms. Recorded peak process RSS reached 66,252 KiB for each arm. The scratch buffer limit applies separately per worker. |

The frozen protocol identifies the precise build and generators. SHA-256 values allow a separate audit of the source, scored data and recorded executable identity.

| Item | SHA-256 |
|---|---|
| Complete patch | `093c277a5f40bd1495c486ff8944e1a5f029b8a45104837db98ff85371a1e8ad` |
| Candidate and native checker | `a73adcc6253c04d92a140d44f659118e555d4fffba35fed3760e905daa033971` |
| Holdout input manifest | `d770e93c80dbe0d98e2272e0a1e207e0a0fd6f2d9b56e5bf7720e1c5ed27d5af` |
| Complete trial journal | `d5252b1dae57840185167dd91b985815aed2d40a76fb20c35046ee8fcbad0947` |

## Reproduction

Use the complete diff in the patch archive. Its `qualification` directory contains the complete scored journal, frozen schedule, per-stratum report, diagnostic records and replay summary. The separate evidence archive provides the raw event streams, solver outputs, manifests, verified witnesses and scripts. Follow `replay-guide.md` there to check the recorded decisions without retiming the experiment. The additional reruns have their own journal. They never replace holdout observations.

The scope is one frozen synthetic cohort and the documented development cases. No operator workload or commercial comparison was included. For deployment, evaluate actual demand changes and the required handoff deadline on the target host. Treat first-plan quality as a separate requirement if a caller commits immediately. Test any combined packing and early-publication policy on fresh data.

## What to apply

The patch targets [dietmarwo/vrp-craft at 460133c](https://github.com/dietmarwo/vrp-craft/tree/460133c3372be0bff201eb8b879ff6ca51d6523b). Apply the single file vrp-craft.patch or the four numbered patches in order. Both forms passed a clean apply and a byte comparison of all 26 changed files. No change was pushed upstream.

| Component | Implementation |
|---|---|
| Constructor | Demand-first route anchors, distance-ordered 0/1 subset sum with predecessor reconstruction, one separate SplitMix64 retry. Dense internal IDs, GCD scaling, deterministic ties, deferred zero demands, exact-fleet splits and cancellable, fallible rebuilding. |
| Safety | At most 65,536 states, 2 million DP transitions, 4 million other counted operations and 8 MiB extra buffers per worker. Poll cancellation within 256 counted work units and around allocation. Count limits across both passes. No new infeasibility proof. |
| Dispatch | Keep warm repair and all ordinary cold attempts first. A worker that exhausts construction while time remains may try packing. The normal checker admits complete candidates before iteration-zero publication and regular search. No new clock or changed default seed stream. |
| Interfaces | CLI flag `--packing-fallback`, Python keyword `packing_fallback=True`, and additive Rust dispatch APIs. Supports serial and eight independent workers. Other parallel strategies reject packing. Per-worker diagnostics include work, scratch, remaining budget, retry seed and candidate estimate. |
| Publication | Separate `--initial-publication off|sweep|moves|routes` and optional `VRP_PHASE_TRACE=1`. The moves setting offers checked improvements after the first intra-route sweep, then at committed inter-route moves 1, 17, 33 and so on. Default off. |
| Evidence | Reproducible workloads, checked warm histories, hidden witnesses, randomized paired schedule, restartable journal, independent scoring, replay, regression CSVs and day-level analysis in benchmarks/packing. |

## Build and checks

Used Rust 1.90.0 and Python 3.12.16 on a Linux AMD EPYC 9V45 virtual host. Solver affinity was CPU 0 or CPUs 0–7. The observer ran on CPU 8. Timed runs used EN and the existing repair-candidate build option. No commercial solver was required.

| Check | Result |
|---|---:|
| Pinned base, default and repair-candidate | 67 passed in each |
| Patched default and repair-candidate | 92 passed in each |
| Patched all features | 111 passed |
| Python bindings including CLI parity | 49 passed |
| Campaign tests | 17 passed |
| Fixed-work parity with base | 36/36 matched |
| Forced public X sweep, both fleet rules | 200/200 checked |

The X sweep was run separately in release mode. Both rules matched the expected 97 first-pass successes and three recoveries. Starting costs for X-n101-k25, X-n469-k138, X-n586-k159 and X-n819-k171 were 37,747, 253,996, 210,051 and 189,252. Median initial gap was 47.6619%. The maximums across these constructions were 586,142 transitions, 3,124,844 other work units and 149,056 buffer bytes.

The tests use exact enumerations on tiny problems. They covered 15,861 feasible fleet limits and found a feasible ten-customer instance missed under both rules. The regression case has capacity 17 and demands 3, 8, 11, 4, 2, 12, 9, 3, 5, 11. Exhaustion remains an undecided status.

During implementation I corrected the publication test's matrix type, added interrupts within the solution rebuild, fixed a test import collision between benchmark directories and made the X log reader tolerate Cargo's single-thread test prefix. Formatting and whitespace checks passed. The first development run used a preliminary build. I repeated it with the frozen candidate and use that repeat below.

## Development comparison

The unmodified serial solver missed X-n101-k25 on seeds 31001–31003 with eight restarts. Raising the ceiling produced starts at restart 32, 24 and 36. This is why B is the main control. A uses the ordinary eight restarts. B raises the ceiling to one million under the same time limit. C adds the two-pass fallback after eight restarts. All start with the same ordinary algorithm.

| Deadline and workers | A | B | C | Mean final cost saving of C against B on shared successes |
|---|---:|---:|---:|---:|
| 1 s, 1 | 4/12 | 9/12 | 12/12 | 3.66% |
| 1 s, 8 | 7/12 | 12/12 | 12/12 | 2.34% |
| 5 s, 1 | 4/12 | 9/12 | 12/12 | 1.50% |
| 5 s, 8 | 7/12 | 12/12 | 12/12 | 0.52% |

All six additional successes over B came from X-n469-k138 serial. This is a four-instance development sample. All 10,529 complete events in the frozen rerun passed replay and none was late. All 48 recurring development trials returned plans, with equal costs within the paired blocks.

## Publication experiment

All 360 X-n573-k30 trials produced timely plans. Offline replay checked 18,028 events, including three late events excluded from scoring. Each cell combines three seeds and three repeats. At one second, median time to first verified improvement fell from 256.60 to 20.13 ms serial and from 264.87 to 20.66 ms with eight workers when using moves.

| Deadline | Serial default median | Serial moves median | Eight-worker default median | Eight-worker moves median |
|---|---:|---:|---:|---:|
| 100 ms | 77,915 | 60,111 | 77,915 | 61,064 |
| 250 ms | 77,915 | 53,082 | 77,915 | 53,211 |
| 500 ms | 51,777 | 51,851 | 51,620 | 51,563 |
| 1 s | 51,177 | 51,169 | 51,141 | 51,130 |
| 5 s | 50,972 | 50,969 | 50,864 | 50,865 |

The effect on final cost is concentrated at short deadlines. The previously disputed trials 1177 and 1279 used the original models and prior routes verified by hash. We recovered the starting costs 12,126 and 8,014, but all six ordinary repetitions improved within 48 ms here. The historical delay remains unexplained. No solver ranking follows from this single host.
