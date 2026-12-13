# vrp-craft eight-thread implementation and qualification

13 December 2026 • [Base be55b6b](https://github.com/dietmarwo/vrp-craft/tree/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92) • Linux x86-64 • AMD EPYC 9V45 virtual CPUs 0–7 • Rust 1.90.0 • locked release builds

## Decision

**Use independent EN when running native eight-thread dispatch.** It returned verified plans on all 120 one-second public trials and cut the largest sampled solver-group PSS from 126.5 to 21.7 MiB, a reduction of **82.84%** versus eight original processes. Mean route cost was 0.088% lower. The 95% interval spans zero, so the data do not establish a route-quality gain.

The choice passes the prespecified memory and comparable-quality rule. **Keep the existing serial default.** Two of eight ordinary-day latency checks exceeded the allowable increase. For small warm starts with an at-most fleet and a strict tail-latency commitment, retain the existing deployment until those timings have been repeated on the target host. No single-thread timing comparison was made.

## What changed

The native fixed-fleet solver now runs eight searches in a single process. The calling thread also searches and publishes improvements. Seven other scoped workers borrow the same instance, costs, neighbor lists and projection. Random streams, routes, repairs and adaptation remain private. The CLI and Rust API preserve their serial behavior unless the new mode is selected.

```sh
cargo build --release --locked --offline --bin ails-rust
solver=target/release/ails-rust
model=vendor/ails-java/data/E-n22-k4.vrp
out=$(mktemp -d)
"$solver" solve "$model" --threads 8 --strategy independent --selector en \
  --exact-routes 4 --seed 41 --time-ms 1000 --parallel-stats "$out/stats.json" \
  --incumbents "$out/events" > "$out/today.routes"
"$solver" check "$model" "$out/today.routes" --exact-routes 4
```

For the next day, keep the fleet policy and stable customer IDs. Supply yesterday's file with `--previous` and give every output a fresh path. For repeatable fixed work, replace the time option with `--iterations N`. N is per worker. A time budget covers the whole dispatch. The result for equal checked costs prefers the smallest worker ID, iteration and emission index. Time-limited incumbents depend on scheduling.

## Execution record

| Stage | Work and outcome | Remaining |
|---|---|---:|
| A • Matched reference | Built the original solver from a clean pinned worktree. The full historical qualification passed, including 15,051 rechecked primary operational routes. New process tests covered a slow checker, stale IDs, a bad cost, incomplete records, fatal exit after publication, cutoff and block resume. | 6 |
| B • Independent search | Added I8, a fallible caller-owned sink and bounded per-worker mailboxes. Checked all eight workers against the pinned solver over 34 dispatches. All 272 replays matched, including the final route bytes of each winner. | 5 |
| C • Diverse starts | Added D8 with randomized orders, alternative slot counts and bounded warm perturbations. On public development trials with worker records, mean distinct initial edge sets rose from 1.00 for I8 to 7.125 for D8. D8 still cost 0.171% more on average than I8. | 4 |
| D • Selector portfolio | Added H8 with EN, baseline, PFD, DDD and seed. Rotated nonzero slots during development only. One qualifying case triggered F8 with the compiled tuned and designed selectors. F8 was 0.063% more expensive than fixed H8 on the public development rerun with equal coverage. Advanced D8 and H8 to selection alongside I8. | 3 |
| E • Cooperation | Implemented the experimental time-only path and deterministic import replay. Four workers remain independent. Four may import a better and sufficiently different reference after 100 stagnant iterations, at most twice. The 25% trigger failed, so C8 received a functional smoke check only. | 2 |
| F • Profiling | Timed five-second runs on the two largest routine X instances. The phase measurements below ruled out an inner parallel scan. Kept the eight independent search threads. | 1 |
| G • Confirmation | Ran 960 selection trials and independently rechecked 9,559 routes. Chose I8. Sealed the source, executables, workload and comparison policy before opening the 2,160-trial confirmation run. | 0 |

The four-arm development run completed 672 trials with 2,718 scored routes. The second development run completed 504 trials with 2,054 scored routes. All scored routes passed independent replay. On the first public slice, each arm found 20 plans across 24 trials. The H8 result on X-n1001-k43 averaged 0.553% cheaper than D8, satisfying the extra-portfolio screening criterion. Across the full public slice one poor H8 result on X-n101-k25 outweighed several small wins. The selector mix alone offered no consistent advantage.

Of 140 feasible development trials per arm, 15 I8, 21 D8 and 20 H8 trials reported a qualifying stall. Even counting every missing summary as a possible stall, the upper rates were 13.6%, 20.0% and 19.3%. F8's upper rate was 12.9% in the additional experiment. A development gate based on the entire workload can conceal more frequent stalls in individual size bands. No claim about the benefit of C8 follows from this screen.

### Profiling and the next performance target

The final profiling run used X-n916-k207 and X-n1001-k43, three seeds, two strategies, and a five-second deadline. All 554 scored routes passed replay. Eight of 12 trials returned a checked plan. Each percentage below divides the sum of worker phase times by the sum of elapsed worker search times, including initialization. The timers measure elapsed time and include descheduling. They do not measure hardware cycles.

| Phase | I8 | D8 |
|---|---:|---:|
| Construction | 1.72% | 1.83% |
| Initial repair | 5.14% | 5.30% |
| Initial local search | 7.08% | 7.82% |
| Repair during search | 61.68% | 61.15% |
| Subsequent local search | 22.94% | 22.45% |
| Selector | 0.90% | 0.89% |

Initial and subsequent local search together reached about 30% of worker elapsed time. Even using aggregate process CPU time as a smaller denominator, their combined elapsed time was only 31.7% for I8 and 32.1% for D8. The 60% threshold was not reached. Initial construction and first local search were also a minority of the budget. No shared-start shortcut or parallel move scan was introduced. **Repair during search is the clearest candidate for a separate optimization study.**

The paired fixed-work timer check compared instrumentation off and on for seven seeds on each of three routine X cases. All 21 pairs preserved outcomes and work counters. The median elapsed-time ratio on the 18 feasible pairs was 0.992. A ratio this close to one does not establish a speed benefit. Detailed profiling was disabled during selection and qualification.

### Selection on independent cases

| Strategy | Verified at 1 s | Mean cost saving versus I8 at 1 s | Mean saving at 5 s |
|---|---:|---:|---:|
| I8 • Independent EN | 33/40 | Reference | Reference |
| D8 • Diversified EN | 33/40 | −0.090% | +0.020% |
| H8 • Mixed selectors | 33/40 | −0.168% | −0.038% |

All three had the same feasibility on the small selection days. The prespecified one-second rule chose independent EN. The five-second sensitivity result did not change the choice. The frozen comparison therefore used P8, eight copies of the original serial EN solver, and I8, one process with eight native EN workers. The two configurations received the same eight seeds, CPU mask, start data and deadline. This comparison does not estimate single-core speedup.

## Reserved workload

All 1,080 paired blocks completed. Each method returned 1,000 verified plans in 1,080 trials. All 80 failures per method occurred on deliberate packing-infeasibility controls. The solver correctly reported no plan found. The workload audit separately verifies that those controls require more vehicles than available. There were no invalid scored routes, fatal trials or paired losses of feasibility. The independent audit checked **33,867** scored route records.

| Workload and budget | Both feasible / pairs | I8 wins / ties / losses | Mean I8 saving | 95% interval |
|---|---:|---:|---:|---:|
| Public X, at most K, 1 s • primary | 120 / 120 | 49 / 25 / 46 | +0.088% | −0.011% to +0.240% |
| Public X, at most K, 5 s | 120 / 120 | 57 / 22 / 41 | +0.041% | −0.006% to +0.104% |
| Public X, at most K+1, 1 s | 120 / 120 | 65 / 19 / 36 | +0.050% | +0.012% to +0.089% |
| Larger synthetic, exact K, cold, 1 s | 120 / 120 | 57 / 28 / 35 | +0.093% | −0.029% to +0.265% |
| Larger synthetic, exact K, warm, 1 s | 120 / 120 | 56 / 24 / 40 | +0.072% | −0.033% to +0.205% |
| Small synthetic, 250 ms and 1 s, both starts and fleets | 400 / 480 | 0 / 400 / 0 | 0.000% | 0.000% to 0.000% |

A positive saving means a cheaper I8 result. The descriptive win counts are paired seeds. Cost estimates average within instances first and resample whole instances or recurring series 10,000 times. All 24 primary instances supplied five jointly feasible seeds. The K+1 sensitivity result is small and secondary. The small synthetic row combines counts for eight cells, each with 50 ties in 60 trials. The CSV files keep the cells separate.

### Resource use and latency

| One-second workload | P8 median first verified | I8 median first verified | P8 peak PSS | I8 peak PSS |
|---|---:|---:|---:|---:|
| Public X, K | 27.95 ms | 25.16 ms | 126.5 MiB | 21.7 MiB |
| Larger recurring, cold | 24.65 ms | 24.35 ms | 132.6 MiB | 23.5 MiB |
| Larger recurring, warm | 23.81 ms | 19.58 ms | 132.8 MiB | 22.9 MiB |

The result file marks I8 as qualifying through the resource rule. The primary memory saving exceeded 15%, mean paired cost stayed within 0.25% and feasibility matched. No additional quality or feasibility threshold passed. The ordinary-day latency target was checked separately for both fleets, both starts and both budgets. Six of eight checks passed. These two at-most-fleet warm cases missed the 2 ms allowance.

| Budget | P8 p95 | I8 p95 | Increase |
|---|---:|---:|---:|
| 250 ms | 10.28 ms | 12.42 ms | 2.14 ms |
| 1,000 ms | 10.59 ms | 13.14 ms | 2.54 ms |

Each p95 above covers 30 observations, clustered within two small synthetic series. The application should treat these as warnings about tail latency. Production latency still needs measurement on real dispatch days.

The parent terminated at least one solver child at cutoff in 35 P8 and 47 I8 trials. Only plans already independently verified before the deadline counted. These cutoffs can leave the final diagnostic stream incomplete. The sampler observed no more than eight solver threads in any trial and recorded CPU activity from eight threads in all 1,000 successful trials per arm. For the one-second K comparison, 2,291 complete P8 and 2,273 complete I8 PSS samples were available. Four partial P8 samples were discarded.

## Correctness and evidence limits

- The final candidate passed 67 all-feature Rust tests and 36 Python tests. The regression suite exercised mid-launch failure, peer panic, poisoned publication state, writer failure, deadline races, warm-start rejection, exact and at-most fleets, exhaustive tiny cases, on-demand distances, selector contracts, fixed-work replay and both cost models. Java parity matched 16,811 applied moves in the baseline sweep. Both compiled selector fixtures passed 256 cases each.
- A reference-only subset smoke test identified missing filter metadata. The corrected six-strategy smoke test passed with 214 independently checked routes. A parent cutoff can interrupt a numeric diagnostic mid-write. The report now skips those incomplete process counters while retaining earlier externally verified plans.
- The first development binary logged only the initial repair phase under `repair_ms`. The final build exposes initial and subsequent repair separately and their sum. An edit also landed during an early compilation. A binary comparison detected it. Fourteen selection trial rows from that build and its first profiling run are isolated under `excluded/`. They contribute no scores. The replacement executable matched the regression-tested binary byte for byte. Replayed all workers and restarted selection from the beginning. The build now checks for source mutations during compilation.
- The runner sampled all solver processes together and prefers total proportional set size (PSS). Sampling may miss short peaks. The independent checker and parent share the eight-CPU mask. Some workers can retire early when no start survives repair. The VM did not expose cgroup quota or throttling counters. No dedicated physical-core or scaling claim is warranted.
- Inputs include fixed-fleet X cases and synthetic dispatch days. The smallest previously published series serve as regression cases. For 250 stops the generator rounds 12.5 coordinate changes to 13 and keeps the unmatched 25th route at load 90 during pairwise overload generation. Synthetic results cannot establish a production saving. No new comparison with OR-Tools or Gurobi was attempted.

## Reproduce and audit

Use the patch's `APPLY.md`. Run commands from the patched checkout. Keep the evidence archive's extracted `evidence/` folder outside the checkout to avoid mixing it with the project's older evidence.

```sh
p=benchmarks/parallel8
out=../evidence
python3 "$p/campaign.py" audit "$out"
python3 "$p/choose.py" "$out/selection"
python3 "$p/report.py" "$out/qualification" --out ../recomputed --finalist I8 --correctness-passed
```

Use the last flag only after the correctness and route checks have passed. For a fresh run, create the clean pinned reference worktree once and then run the reproduction command with a new output directory. The CPU list must name eight allowed logical CPUs.

```sh
git worktree add --detach ../vrp-original be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92
python3 benchmarks/parallel8/campaign.py reproduce ../fresh-eight \
  --base ../vrp-original --finalist I8 --cpus 0-7
```

The release freeze SHA-256 is `4cbc57e98a0cfb5014b343a6739519e798cd702fa17e3b879817b4c6ca257de4`. The release candidate SHA-256 is `edf7b8c8fbfbe2788d836e902da68ab2923f10b3e1a81341aebb87e8c0b27ac0`. Qualification uses seeds 43001–43005 and bootstrap seed 63001. See `benchmarks/parallel8/protocol.md` and `selection.md` for the exact rules.

The evidence archive includes the raw logs, manifests, binary identities, verified routes, trial and worker records, and the result tables. For relocated pilot runs, supply the corresponding archived binaries with `--reference`, `--candidate` and `--checker` to `audit.py`. Use the binaries under `development/bin/` for the two pilot screens. Their files and counts are separate from the final release. The `excluded/` directory documents the retired build only.
