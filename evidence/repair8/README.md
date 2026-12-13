# vrp-craft repair optimization on eight threads

13 December 2026 • native independent EN • release comparison

**Recommendation — merge.** The candidate cut end-to-end elapsed time by **41.49%** at identical work. The 95% interval for the reduction is 33.29% to 48.90%. Combined repair worker time fell **51.68%**, with a 95% interval of 45.40% to 57.56%. All 800 fixed-work dispatches produced checked plans. Within each of the 400 matched pairs, the route bytes and all eight work signatures agreed.

At 1 s and at most K routes, 100 of 100 pairs produced plans on both builds. The baseline alone succeeded on 0 and the candidate alone on 0. Mean paired cost saving was 0.526% with a 95% interval of 0.276% to 0.806%. Positive savings mean shorter routes.

## What changed

The winning combination maintains ordered lists of overloaded and under-capacity routes. It skips depot destinations that cannot relieve overload and computes eligible neighbor positions once per dirty source. For up to 64 positions, a bit mask retains the original KNN traversal order. Wider neighborhoods use ordered vectors. A feasible source still exposes reverse shifts from overloaded neighbors.

The ranking loop now sorts stable slot IDs. A bounded triangular index maps route pairs to those slots. Large fleets fall back to a sparse map. A candidate replaces its predecessor only on a strict improvement. Invalidation preserves survivor order. This matters for equal-cost moves in later iterations. The algorithm, fleet policy, seed schedule, eight-worker dispatch and route checker are unchanged.

Across the eight public development profiles at seed 51011, depot probes fell from 123,240,953 to 23,815,362 and nearest-neighbor visits from 99,844,040 to 30,924,600. Both builds made 43,572,480 cost evaluations, 16,823,801 sort comparisons and 43,541 accepted inter-route moves transferring 168,086 customers. These diagnostic totals describe this sample. Their clocks are excluded from the release wall-time comparison.

## Controlled experiments

Positive values are reductions. Brackets give 95% paired instance-bootstrap intervals. Each screen used eight public development problems, seeds 51011–51013, three paired repetitions and four iterations per worker. The first 19 changes and the experimental combination were screened individually. Rows 9–11 use 8 as their control. Row 20 tests the shared scan against 2 and 5 together. Exit failures remain in the denominator. Changes that improved repair by 3% or elapsed time by 1% had to rise above measured noise and then justify their place in the combination. The 20 hypotheses are complete.

| Step | Change | Repair reduction | Elapsed reduction | Decision and next action | Left |
|---:|---|---:|---:|---|---:|
| 1 | Feasible Shift depot skip | +5.7% [+3.3%, +8.5%] | +5.3% [+1.8%, +9.4%] | Subsumed by 2. The reverse Shift via a feasible source remains eligible. | 19 |
| 2 | Ordered depot lists | +18.7% [+9.8%, +28.1%] | +16.3% [+3.8%, +29.2%] | Keep. Exclude full receivers and preserve depot order. | 18 |
| 3 | Specialized transfer gain | -1.6% [-2.9%, -0.2%] | -2.3% [-6.9%, +1.8%] | Reject. It added overhead despite exact arithmetic. | 17 |
| 4 | Overloaded-route count | +0.8% [-1.1%, +3.1%] | +1.7% [-0.6%, +3.6%] | Reject. The small difference is within uncertainty. | 16 |
| 5 | KNN reuse | +8.1% [+5.2%, +10.9%] | +1.6% [-0.8%, +4.4%] | Keep with 20. The source scan is shared across neighborhoods. | 15 |
| 6 | Joint Cross costs | +1.5% [-0.5%, +3.6%] | +2.4% [-0.3%, +4.9%] | Reject. No reliable gain across instances. | 14 |
| 7 | Reusable scratch | -0.2% [-1.4%, +1.0%] | +2.3% [-1.2%, +5.9%] | Reject. Allocation savings did not lower repair time. | 13 |
| 8 | Sparse slots | +8.5% [+3.8%, +13.6%] | +1.5% [-1.0%, +3.7%] | Keep as the ordered storage layout and fallback for large fleets. | 12 |
| 9 | Dense triangular index | +5.8% [+2.7%, +8.5%] | +2.2% [-0.7%, +5.1%] | Keep with the 2 MiB per-worker bound and sparse fallback. | 11 |
| 10 | Stable merge | +1.1% [-0.6%, +2.7%] | +0.7% [-1.7%, +2.8%] | Reject. Full stable sorting is simpler and measured similarly. | 10 |
| 11 | Lazy invalidation | -0.9% [-2.3%, +0.3%] | -2.5% [-8.9%, +1.3%] | Reject. No measured advantage over eager invalidation. | 9 |
| 12 | Short-list insertion sort | +0.4% [-0.6%, +1.3%] | +0.8% [-0.9%, +2.4%] | Reject. Eight entries did not yield a reliable benefit. No crossover is claimed. | 8 |
| 13 | SwapStar predecessors | +4.3% [-0.3%, +8.8%] | -0.2% [-1.6%, +1.3%] | Reject. Seven repetitions gave 4.0% lower repair time but 0.3% higher elapsed time. | 7 |
| 14 | Outgoing arc costs | -2.5% [-4.3%, -0.8%] | -1.6% [-5.1%, +1.4%] | Reject. Maintenance outweighed saved distance calculations. | 6 |
| 15 | Direct customer positions | -7.2% [-10.7%, -4.2%] | -3.4% [-6.2%, -1.0%] | Reject. Updating and cloning the index cost more than scanning. | 5 |
| 16 | Batched Cross tails | -3.7% [-8.2%, +0.6%] | -0.0% [-3.5%, +3.5%] | Reject. It slowed the measured repair mix. | 4 |
| 17 | Partial suffix relinking | -3.7% [-6.3%, -1.6%] | +2.1% [-0.2%, +4.5%] | Reject. Repair time increased and overall timing was inconclusive. | 3 |
| 18 | Filtered intra-route scan | -5.3% [-7.7%, -3.5%] | -1.2% [-3.6%, +1.0%] | Reject. The original traversal was faster. | 2 |
| 19 | Shared cold attempt zero | -1.3% [-4.6%, +2.5%] | +0.6% [-2.2%, +3.4%] | Reject. Summed initial repair fell 81%, with little wall-time benefit. | 1 |
| 20 | Combined capacity and KNN masks | +11.2% [+6.6%, +15.5%] | +8.8% [+4.3%, +13.3%] | Keep. Use original neighbor order and fall back above 64 positions. | 0 |

The SwapStar cache received four more repetitions per seed after an inconclusive first screen. The cold-start experiment also ran 144 recurring pairs. The full 18 repair-only switches replayed the same 828 captured states across eight public corpora. Replays use eight shards. The original workload distribution is reported separately from the balanced capture reservoir.

## Interaction checks

On the selection split, each comparison used eight public cases and 48 recurring case/start combinations with five independent master seeds, giving 280 pairs per comparison. Rows removing an experiment show the gain from adding it back. Removing a prerequisite also removes the code that depends on it. A positive reduction favors the full candidate.

| Comparison | Repair reduction | Total reduction | Public total | Recurring total |
|---|---:|---:|---:|---:|
| Original I8 vs full combination | +22.8% [+17.7%, +28.6%] | +9.7% [+4.3%, +16.2%] | +36.1% | +4.3% |
| Add 2 back | +15.5% [+10.9%, +20.3%] | +6.6% [+1.5%, +12.3%] | +30.7% | +1.8% |
| Add 5 back | +11.3% [+8.7%, +13.6%] | +0.7% [-3.4%, +4.7%] | +12.9% | -1.5% |
| Add 8 back | +12.1% [+8.1%, +16.8%] | +4.7% [+1.2%, +8.6%] | +18.1% | +2.3% |
| Add 9 back | +9.2% [+7.5%, +10.9%] | +2.4% [+0.3%, +4.4%] | +0.8% | +2.6% |
| Add 20 back | +9.7% [+7.7%, +11.7%] | -1.1% [-4.5%, +2.2%] | +8.8% | -2.8% |

The combined filter reduced selection repair time by another 9.7% and improved public elapsed time by 8.8%. It increased elapsed time on the short recurring selection runs by 2.8%. This tradeoff is why the deadline study tests ordinary warm and cold dispatch latency independently. The locked decimal mask is `524690`.

## Holdout results by size

The 20 reserved X cases were selected by ascending input hash within the four customer bands, taking available ranks 9–14. The primary estimator takes the median of three paired elapsed ratios per seed, averages their logarithms across five seeds and gives each case equal weight. It uses 10,000 cluster-bootstrap draws with seed 63011. The additional profiling pair per seed measures time summed across workers. Early search failure never counts as a quality improvement.

| Customers | Instances | End-to-end reduction | Repair reduction |
|---|---:|---:|---:|
| 100-249 | 6 | 37.24% | 45.67% |
| 250-499 | 6 | 38.74% | 48.91% |
| 500-749 | 6 | 43.58% | 54.83% |
| 750-1000 | 2 | 53.94% | 64.77% |

All 20 elapsed-time ratios favored the candidate. Gains ranged from 10.5% on X-n439-k37 to 67.1% on X-n336-k84. Only two instances occupy the largest band. Search repair fell by 51.46%. Initial repair alone was inconclusive. Its time ratio of 0.841 has a 95% interval of 0.552 to 1.225.

On the separate five-second baseline diagnostics, one of 24 workers reached search on X-n916-k207, compared with 24 of 24 on X-n1001-k43. The optimized candidate preserves restart limits and the outcomes at identical work. A new construction or packing heuristic would need its own feasibility experiment.

## Checked plans at equal deadlines

1,020 of 1,020 deadline blocks are complete.

| Workload | Fleet | Start | Cutoff (ms) | Build | Feasible / trials | Proof / exhausted / interrupted / fatal | Capped p95 (ms) | Peak PSS (MiB) |
|---|---|---|---:|---|---:|---:|---:|---:|
| larger-recurring | exact | cold | 1000 | baseline | 120/120 | 0/0/0/0 | 128.99 | 23.44 |
| larger-recurring | exact | cold | 1000 | candidate | 120/120 | 0/0/0/0 | 134.64 | 23.50 |
| larger-recurring | exact | warm | 1000 | baseline | 120/120 | 0/0/0/0 | 135.50 | 23.24 |
| larger-recurring | exact | warm | 1000 | candidate | 120/120 | 0/0/0/0 | 123.36 | 22.58 |
| public-x | at-most | cold | 1000 | baseline | 100/100 | 0/0/0/0 | 126.42 | 20.09 |
| public-x | at-most | cold | 1000 | candidate | 100/100 | 0/0/0/0 | 93.48 | 20.74 |
| public-x | at-most | cold | 5000 | baseline | 100/100 | 0/0/0/0 | 121.05 | 21.12 |
| public-x | at-most | cold | 5000 | candidate | 100/100 | 0/0/0/0 | 95.45 | 20.71 |
| public-x-k-plus-one | at-most | cold | 1000 | baseline | 100/100 | 0/0/0/0 | 123.24 | 21.29 |
| public-x-k-plus-one | at-most | cold | 1000 | candidate | 100/100 | 0/0/0/0 | 95.87 | 21.13 |
| synthetic | at-most | cold | 250 | baseline | 50/60 | 0/10/0/0 | 250.00 | 1.67 |
| synthetic | at-most | cold | 250 | candidate | 50/60 | 0/10/0/0 | 250.00 | 1.66 |
| synthetic | at-most | cold | 1000 | baseline | 50/60 | 0/10/0/0 | 1000.00 | 1.67 |
| synthetic | at-most | cold | 1000 | candidate | 50/60 | 0/10/0/0 | 1000.00 | 1.73 |
| synthetic | at-most | warm | 250 | baseline | 50/60 | 0/10/0/0 | 250.00 | 1.58 |
| synthetic | at-most | warm | 250 | candidate | 50/60 | 0/10/0/0 | 250.00 | 1.64 |
| synthetic | at-most | warm | 1000 | baseline | 50/60 | 0/10/0/0 | 1000.00 | 1.63 |
| synthetic | at-most | warm | 1000 | candidate | 50/60 | 0/10/0/0 | 1000.00 | 1.69 |
| synthetic | exact | cold | 250 | baseline | 50/60 | 0/10/0/0 | 250.00 | 1.53 |
| synthetic | exact | cold | 250 | candidate | 50/60 | 0/10/0/0 | 250.00 | 1.58 |
| synthetic | exact | cold | 1000 | baseline | 50/60 | 0/10/0/0 | 1000.00 | 1.59 |
| synthetic | exact | cold | 1000 | candidate | 50/60 | 0/10/0/0 | 1000.00 | 1.67 |
| synthetic | exact | warm | 250 | baseline | 50/60 | 0/10/0/0 | 250.00 | 1.57 |
| synthetic | exact | warm | 250 | candidate | 50/60 | 0/10/0/0 | 250.00 | 1.61 |
| synthetic | exact | warm | 1000 | baseline | 50/60 | 0/10/0/0 | 1000.00 | 1.59 |
| synthetic | exact | warm | 1000 | candidate | 50/60 | 0/10/0/0 | 1000.00 | 1.66 |

The 1 s at-most-K comparison has 100 jointly feasible pairs, 0 baseline-only and 0 candidate-only pairs, with 0 failures in both builds. Mean cost saving is 0.53% with a 95% interval of [0.28%, 0.81%].

## Matched fixed work

400 of 400 fixed-work pairs are complete. At least three matched seeds reach AILS on 20 of the 20 reserved instances. The audit records 0 work or route mismatches.

| Measurement | Cases | Elapsed reduction | Speedup | Ratio with 95% interval |
|---|---:|---:|---:|---:|
| End to end, all cases | 20 | 41.49% | 1.71× | 0.5851 [0.5110, 0.6671] |
| End to end, search-active cases | 20 | 41.49% | 1.71× | 0.5851 [0.5110, 0.6671] |
| Initial repair | 20 | 15.88% | 1.19× | 0.8412 [0.5518, 1.2248] |
| Search repair | 20 | 51.46% | 2.06× | 0.4854 [0.4273, 0.5474] |
| Combined repair | 20 | 51.68% | 2.07× | 0.4832 [0.4244, 0.5460] |

## Merge gates

| Gate | Result |
|---|---|
| deadline population | pass |
| fixed population | pass |
| matched identity | pass |
| correctness | pass |
| search support | pass |
| end to end speed | pass |
| all case elapsed | pass |
| repair speed | pass |
| primary feasibility | pass |
| primary cost | pass |
| ordinary warm coverage | pass |
| ordinary latency | pass |
| matched peak pss | pass |
| eight observed workers | pass |

Intervals use 10,000 paired bootstrap draws with seed 63011. Public draws resample whole instances. Recurring draws retain every day and seed from each sampled series. Cost savings give every day or instance with a paired positive reference cost one vote. Fixed-work ratios use the median repetition per seed and an equal-weight geometric mean across instances. The workload tables preserve K and K+1, start, fleet and deadline.

Responsiveness uses small ordinary recurring days and assigns the cutoff to runs without a checked plan. The memory gate compares matched PSS peaks by workload cell. The CSVs preserve missing measurements, parent kills, warm paired losses and construction-only cases.

## Operational review

| Ordinary recurring workload | Cutoff | Baseline p95 | Candidate p95 | Limit | Result |
|---|---:|---:|---:|---:|---|
| at-most cold | 250 ms | 17.42 ms | 11.66 ms | 19.42 ms | pass |
| at-most cold | 1000 ms | 12.45 ms | 12.83 ms | 14.45 ms | pass |
| at-most warm | 250 ms | 11.97 ms | 9.78 ms | 13.97 ms | pass |
| at-most warm | 1000 ms | 14.46 ms | 12.94 ms | 16.46 ms | pass |
| exact cold | 250 ms | 13.50 ms | 10.99 ms | 15.50 ms | pass |
| exact cold | 1000 ms | 12.31 ms | 13.53 ms | 14.31 ms | pass |
| exact warm | 250 ms | 10.92 ms | 12.78 ms | 12.92 ms | pass |
| exact warm | 1000 ms | 13.62 ms | 10.19 ms | 15.62 ms | pass |

| Workload | Fleet and start | Deadline | Parent kills B / C | p95 shutdown overrun B / C |
|---|---|---:|---:|---:|
| larger-recurring | exact cold | 1000 ms | 13 / 8 | 1.81 / 1.62 ms |
| larger-recurring | exact warm | 1000 ms | 7 / 7 | 1.02 / 1.45 ms |
| public-x | at-most cold | 1000 ms | 3 / 3 | 0.57 / 0.96 ms |
| public-x | at-most cold | 5000 ms | 2 / 4 | 0.51 / 0.96 ms |
| public-x-k-plus-one | at-most cold | 1000 ms | 8 / 7 | 1.27 / 0.85 ms |
| synthetic | at-most cold | 250 ms | 1 / 0 | 0.00 / 0.00 ms |
| synthetic | at-most cold | 1000 ms | 2 / 1 | 0.01 / 0.00 ms |
| synthetic | at-most warm | 250 ms | 0 / 0 | 0.00 / 0.00 ms |
| synthetic | at-most warm | 1000 ms | 2 / 2 | 0.00 / 0.00 ms |
| synthetic | exact cold | 250 ms | 0 / 0 | 0.00 / 0.00 ms |
| synthetic | exact cold | 1000 ms | 2 / 0 | 0.00 / 0.00 ms |
| synthetic | exact warm | 250 ms | 1 / 1 | 0.00 / 0.00 ms |
| synthetic | exact warm | 1000 ms | 0 / 1 | 0.00 / 0.00 ms |

B is the reference release and C is the candidate. A process can be stopped after an earlier plan was independently checked. The parent only scores timely verified plans. See the evidence for trial-level records and paired losses.

### What the deadline audit found

The independent audit rechecked all 31,776 scored deadline incumbents. Each build produced 940 checked final plans in 1,020 dispatches. Both exhausted the same 80 starts in the deliberately infeasible stratum. These were no-plan outcomes without an infeasibility certificate. No feasible dispatch was lost. All 14 gates passed. The selected code remains behind the compile-time feature to keep deployment explicit.

For the primary one-second public comparison, the candidate won 83 times, tied 6 times and lost 11 times. Its largest primary cost penalty was 0.263% on X-n317-k53, seed 53011. Across all deadlines and workloads, 76 jointly feasible pairs had higher candidate cost. The largest was 0.667% on recurring-250-53004-day-3-cold at seed 53014. The file `cost-losses.csv` lists every loss. The same work yields identical plans, but extra iterations under a deadline can change the winning worker.

For the larger recurring cases, average cost fell 0.39% cold and 0.34% warm. Cold p95 time to the first checked plan increased from 128.99 to 134.64 ms. Warm p95 decreased from 135.50 to 123.36 ms. These are outside the ordinary small-day latency gate. In that gate all eight cells passed, with the narrowest margin on the 250 ms exact warm group. Peak proportional memory increased by at most 4.66% across the 13 matched workload cells. Every pair had PSS measurements.

Parent stops fell from 41 to 34 across the full study. All 75 stops followed a verified plan. The five-second public group increased from two to four, and one-second exact warm synthetic runs increased from zero to one. The four public candidate runs already had their scored plans by 4.755 s. The synthetic candidate had its plan at 9.69 ms. The highest candidate p95 shutdown overrun across cells was 1.62 ms. No stopped dispatch changed feasibility. Monitor these tails on other hardware.

## Correctness and reproduction

- All 86 Rust tests passed with all features, including 10,000 generated repair states. The candidate-only build passed 67 tests. The Java differential matched 2,400 phase states and 1,207 independently checked moves. Ten Python reporting and audit tests passed.
- Regression checks cover full capacity, exact fleet occupancy, reverse Shift, ties, cancellations, nested calls, worker scratch reuse, the 64-neighbor boundary and 50 repeated eight-worker comparisons per shared-start setting. An early failure exposed repair state inherited by stop callbacks. The final guard suspends that state while invoking user code.
- The original eight-thread executable was rebuilt byte for byte. The first short A/A comparison differed by 2.7%. A balanced six-repeat check differed by 0.75%. The older phase-timer switch had a median ratio of 0.997. Detailed profiling added overhead, so both all-call and one-in-32 diagnostics are supplied separately.
- This machine exposed eight selected logical CPUs, IDs 0–7. The effective cgroup CPU quota and throttling statistics were unavailable. All solver benchmarks used exactly eight workers without overlapping dispatches. Results apply to this machine, these budgets and these instances.
- Apply the cumulative ZIP to `be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92`, or apply the incremental ZIP to the previous eight-thread patch. Use one ZIP. Build with Rust 1.90.0 and `cargo build --release --locked --offline --bin ails-rust --features repair-candidate`. Keep the same `--threads 8 --strategy independent --selector en --restarts 8` invocation.
- The repository guide in `benchmarks/repair8/README.md` gives the complete reproduction and offline audit commands. The evidence archive includes workload bytes, selection, build hashes, calibration, trial journals, checked routes, raw profiles, replay records, bootstrap summaries and archived Linux binaries.

| Native build | SHA-256 |
|---|---|
| baseline | `edf7b8c8fbfbe2788d836e902da68ab2923f10b3e1a81341aebb87e8c0b27ac0` |
| candidate | `e019df19e8f830f7efee91491790edc4713a0658d9b84fa8bd8f9c4ef53f103d` |
