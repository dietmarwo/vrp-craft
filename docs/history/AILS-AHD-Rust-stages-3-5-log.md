# AILS-AHD native Rust port · stages 3–5

**11 December 2026.** This release adds the published seed selector and all three evolved heuristics, a fleet-constrained solver with previous-day starts, and public CVRP qualification. All five native policies produced independently checked solutions on every one of the 110 public instances. The seeded Java and Rust AILS-II baselines tied on all 110 matched equal-iteration objectives. On the synthetic recurring fleet, warm starts were feasible immediately on all 60 trials. The results do not establish an operational advantage for any evolved selector.

| Plan stage | Implemented and exercised | Scope of evidence |
|---|---|---|
| 3 · Four published selectors | Native seed, PFD, DDD and EN, Java-compatible draws, deterministic fallback, reinsertion and tracing | 6,437 selector comparisons and 124 complete Java/Rust trajectory comparisons |
| 4 · Fleet and previous routes | At most K or exactly K nonempty routes, projection by stable ID, bounded repair/restarts, independent incumbent checks and streaming | Tiny enumerated optima, saturation and deadline regressions, 120 checked synthetic dispatch trials |
| 5 · Public qualification | Tiny/routine/full-corpus drivers, independent verifier, Java and HGS adapters, paired statistics and large-instance memory path | All 100 X and ten AGS in bounded equal-iteration runs. Eight X in matched one-second runs, two AGS in ten-second runs, and one X at the full paper duration. Full long-budget replication remains open. |

## Stage 3 · What matched Java

The selector implementations follow the paper's seed, PFD, DDD and EN listings (paper revision v2, Figs. 8 and 10–14). PFD reinitializes frequencies on each call. DDD preserves array-order random draws and Java heap handling of equal priorities. EN preserves array order within each shell. Both radius-based selectors skip empty shells without changing the order, number of random draws, or reference work-cap outcome.

* The standalone harness compared ordered selections, eligibility changes, RNG consumption and failure classifications on 33 frozen examples, four actual Java Solution snapshots and 1,600 generated states per selector. Of the 6,400 generated states, 5,836 returned valid sequences. The remaining 564 reproduced reference anomalies or work-cap outcomes.
* Integrated replay compared 83,003 events over 768 AILS iterations on 124 cases. That includes 32,347 moves, 63 route openings and 180 fallback decisions. Final route checks passed throughout.
* Production rejects invalid selections before mutating routes. An unusable raw selection falls back to the required number of distinct eligible customers in ascending ID order. Both implementations count each fallback. On the 100 X instances seed fell back 198 times and PFD 337 times over 6,000 calls each. DDD and EN had no fallbacks in that corpus.

Evidence is in `evidence/selector-differential.txt`, `evidence/java-ahd-rust-parity.txt` and `docs/selector-reference.md`. The reference for the evolved selectors is an executable reconstruction integrated into the pinned Java backbone.

## Stage 4 · Steffen’s recurring fleet

The fleet policy applies in construction, insertion, repair, local search and checked incumbent acceptance. An at-most limit permits idle vehicles. An exact limit requires that many nonempty routes. Yesterday's route list uses external customer IDs. The projection drops removed stops, marks new ones unassigned and uses today's costs and loads. Search can accept, repair or reject that start. A previously checked feasible incumbent remains available if a subsequent repair runs out of time. The CLI reports setup, first checked feasibility, search and elapsed time. The final route output and incumbent stream can be rechecked separately.

The CLI distinguishes a checked feasible solution (exit 0), a malformed request (2), a search that found no feasible plan within its limit (3), and a recorded elementary infeasibility proof (4). Tests cover a tight instance that recovers on restart, exact-fleet route deletion, changed customers/loads, overflow-safe capacity checks, and expiration after a feasible incumbent. Three tiny enumerated instances, both fleet policies and all five search policies gave 30 exact cost matches.

We generated 60 recurring customers with fixed demands totaling 432 and six vehicles of capacity 75. Three days changed locations slightly; one repeated the preceding day. Each day used three solver seeds and 80 iterations for each of five policies, cold and warm. Every warm arm received the same checked previous-day plan for its day.

| Measured day | Direct reuse cost | Reoptimized cost, all ten policy/start combinations |
|---|---:|---:|
| First changed day | 596 | 541 |
| Unchanged day | 541 | 541 |
| Second changed day | 625 | 551 |
| Third changed day | 629 | 531 |

All 120 final plans used exactly six nonempty routes, and the 60 warm starts were accepted. Median time to first checked feasibility across the five policy summaries ranged from 0.177–0.192 ms cold and 0.160–0.169 ms warm in the recorded run. Timing varied on repetition; all route and instance files and paired outcomes reproduced byte-for-byte. The tiny clustered instance often triggered seed and PFD fallbacks (918 and 1,861 respectively in 1,920 calls per selector). Cost ties on this fixture cannot rank the heuristics. The operating instances, deadlines, day splits and competitor runs for Steffen's decision are still needed.

## Stage 5 · Public costs, time and memory

The manifest pins all inputs, rounded EUC_2D and the 17 June 2026 paper BKS table. Public trials use the flexible reference fleet. Their goals, fleet counts and cost comparisons are independent of the exact-six dispatch fixture. The ten paper design instances and 90 remaining X instances have separate summaries.

The broad comparison used seeds 17 and 31, 30 iterations per X run and ten per AGS run. All 1,100 final route sets passed independent checks. Here a gap is the mean percentage above the pinned BKS. The full report includes paired instance-bootstrap intervals as well as per-input, per-seed work counters and routes.

| Native selector | 100 X mean gap | Ten AGS mean gap |
|---|---:|---:|
| AILS-II baseline | 2.5369% | 9.4895% |
| Seed | 2.4697% | 9.5446% |
| PFD | 2.5911% | 9.6130% |
| DDD | 2.5788% | 9.6063% |
| EN | 2.6418% | 9.6048% |

On X the seed's paired mean improvement over baseline was 0.0632% (95% interval −0.0130% to +0.1386%). EN cost 0.1043% more on average (95% interval for additional cost +0.0247% to +0.1873%). The paper reports AGS mean gaps of 0.1061% for AILS-II and 0.0862% for EN under its long protocol. Our short-run gaps and ranking are sensitive to budget.

| Comparison | Result |
|---|---|
| Seeded Java AILS-II, broad equal iterations | 110/110 checked. Cost tied native baseline on every instance at seed 17. |
| HGS, broad equal iterations | 96/100 X plans checked. HGS was cheaper on 41 and dearer on 55. Four runs reported no feasible plan. On AGS, one plan passed, five reached the 60-second watchdog and four exceeded the 1,536 MiB launch estimate. Those nine cases have no comparable cost. An HGS cycle and an AILS iteration perform different work. |
| Routine paired runs | 336/336 checked across eight X instances, three seeds, seven arms, and two budgets. At 25 iterations all 24 native/Java baseline costs matched. Java setup-plus-search averaged 4.03× Rust’s time. At one second all four native selectors' 95% cost-gap intervals versus baseline included zero on the six independent X instances. |
| Pristine upstream Java against native AILS-II | 24/24 checked, four independent X inputs, 30 iterations, three fresh processes per solver and input. Java/Rust median elapsed ratios ranged from 3.4× to 5.7×. Both include process startup. Pristine Java seeds itself; each language had the lower median cost on two inputs. |
| Each Java selector against its Rust counterpart | 64/64 checked across two X inputs, two seeds, four selectors, both languages and both budgets. All 16 equal-iteration costs tied; median Java/Rust setup-plus-search ratio was 5.12×. At one second Rust won eight, tied two and lost six. |
| AGS timed pilot | Eight checked plans on Antwerp1 and Leuven1 at ten seconds. EN was dearer than native baseline on Antwerp1 (497,941 versus 495,600) and cheaper on Leuven1 (195,712 versus 195,756). |
| Paper-duration spot | X-n101-k25, native EN, seed 41, 303 seconds, 197,628 iterations and 26 used routes. The independently checked cost of 27,591 equaled the pinned BKS for the reference objective. This row provides no exactly-25-vehicle result. |

**Memory.** The exact on-demand coordinate backend starts above 2,048 nodes and stores ordered KNN prefixes. Building them takes quadratic distance evaluations and O(nk + n) space. On Leuven1, the fingerprints over all 9,006,001 arc positions and 300,100 ordered neighbor entries matched dense storage. Peak preparation RSS fell from 154,812 to 8,576 KiB. On Flanders2, the native flexible-fleet one-iteration profile returned checked cost 5,067,519 in 58.944 s using 36,248 KiB. The broad seeded Java ten-iteration trial on that input used 5,143,396 KiB peak RSS. These are different work budgets. Separate direct-process measurements on the routine eight X inputs found median baseline peaks of 7,472 KiB Rust, 9,344 KiB HGS and 60,728 KiB Java.

**Timing conventions.** The routine timed comparison includes instance-specific setup. The Java adapter warms the JVM for 15 iterations before the measured solve. Logs retain external process elapsed time, overrun and work counters separately. Pristine fresh-process measurements include JVM startup. Some early raw RSS fields have an inherited Python launcher floor; use the dedicated RSS reruns for individual solver memory. CPU affinity was fixed per trial on an AMD EPYC 9V45 Linux host, with other campaigns on separate logical CPUs. These measurements do not establish a hardware-independent speed ratio.

## Reproduce and continue

Extract the archive into an empty directory. Linux, Rust/Cargo 1.85+, Python 3.10+, JDK 21, C and C++ compilers, GNU patch and taskset suffice for offline qualification. The native crate has no third-party Rust dependencies.

```sh
tar -xzf AILS-AHD-Rust-stages-0-5.tar.gz
cd ails-rust
bash scripts/qualify.sh
python3 benchmarks/public/audit.py
```

The archive contains the cumulative source from stages 0–5, reference sources and JARs, original plan, all public inputs, checked routes, raw trial records and rerun commands. Start with `evidence/README.md`. The original stages 0–2 source checkpoint is `07b320c` and upstream Java is `e631331c76f001e652af9895e27f0fd8da8698c0`. HGS is v1.0.0, commit `35b32d8e9552074f52444d51ea1fe8aec9055467`, with the included budget/measurement adapter. Tests used rustc/Cargo 1.85.1, OpenJDK 21.0.13.1 and GCC 14.2.0.

**Two development stages remain.** Stage 6 is offline automatic heuristic design. Stage 7 evaluates held-out operating days against direct reuse, previous-day repair and competing solvers at Steffen's deadline. The synthetic training window and public benchmarks give no Gurobi comparison. The full paper-duration protocol also remains unexecuted apart from the one spot run. Its scheduled budgets alone total 43.04 single-core days for X plus 42.36 for AGS **per solver**, before the separate 10n BKS campaign. The public runner supports restartable profiles for all three protocols.

[Java upstream](https://github.com/vinymax10/AILS-CVRP/tree/e631331c76f001e652af9895e27f0fd8da8698c0) · [AILS-AHD paper v2](https://arxiv.org/abs/2602.23092v2) · [HGS reference](https://github.com/vidalt/HGS-CVRP/tree/35b32d8e9552074f52444d51ea1fe8aec9055467)

## Release verification

The delivered archive is 7,149,662 bytes. SHA-256 is `f0b5dd1e085367b46d126d9119912ff3ca71df8a6d4b90e9e2fcb5a9b298e818`. The cumulative source checkpoint is `ca06d15d3dacd552ef7920715a6cfdd58f90d1e1`. All 1,321 archived file contents matched their working-source hashes. A clean extraction passed the complete offline qualification and an additional all-features/all-targets Cargo test. The archive audit rechecked 1,772 final public route sets, including the 207 feasible external results out of 220 scheduled broad external trials. The 120 synthetic fixed-fleet results and the pristine Java comparison are additional checks. Formatting passed. Clippy completed with three style advisories about argument counts and a replay closure.
