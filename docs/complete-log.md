# vrp-craft · complete implementation and verification log

11 December 2026 · Stages 0–7 · Source revision `3fff7af0296ad6cf7993abce0e9d1988c1cf0812`

The native Rust solver implements AILS-II, the published seed selector and all three evolved selectors (PFD, DDD and EN). It can reoptimize yesterday’s routes under an exact or maximum vehicle count. The package also contains the independently checked route evidence, the code-design and parameter-only finalists, and the inputs used to compare them.

## What the experiments established

| Question | Recorded result |
|---|---|
| Did the port match the reference? | At equal iteration counts, the seeded Java AILS-II baseline and Rust returned the same objective on all 110 public instances at seed 17. Separate tests exercised the three evolved selectors and seed against an executable Java reconstruction of the paper listings. |
| Did the additional code design help on the synthetic fixed-fleet workload? | Designed and parameter-tuned Rust tied on all 400 mutually feasible one-second trials. Both found a feasible solution on all 120 ordinary recurring trials per start. |
| How did it compare with Gurobi? | On 12 ordinary synthetic series-days at one second, designed Rust reduced mean route cost by 4.07% cold and 3.60% warm. The published native policies also tied the designed policy on those recurring costs. All four solvers in the 10- and 60-second comparison reached cost 357 on the single prespecified case. |
| What remains unmeasured? | Steffen’s historical dispatch days, actual deadline and minimum worthwhile saving. The full paper-duration public benchmark and 1,000-proposal design campaign also remain unrun. |

## Package and reproduction

Extract the archive into an empty directory. Its root is `vrp-craft/`; the Cargo package and CLI retain the tested name `ails-rust`. The Rust build needs Rust 1.85+ and has no third-party Rust dependencies.

```sh
tar -xzf vrp-craft-complete.tar.gz
cd vrp-craft
sha256sum --quiet -c SHA256SUMS
cargo build --release --locked --offline --bin ails-rust
model=vendor/ails-java/data/E-n22-k4.vrp
target/release/ails-rust solve "$model" --selector en --exact-routes 4 --seed 41 --iterations 30 > /tmp/vrp-craft.routes
target/release/ails-rust check "$model" /tmp/vrp-craft.routes --exact-routes 4
```

For the full qualification, use Linux, JDK 21, Python 3.10+, C/C++ compilers and the standard shell tools described in the README. The optional live comparators use the versions in `benchmarks/operational/comparator-requirements.txt` and require a usable Gurobi license. Run `bash scripts/qualify-final.sh` from the extracted root. It rebuilds and tests the project and checks archived evidence. Timed benchmark results in this log come from the original frozen campaigns.

| Archive path | Contents |
|---|---|
| `src/`, `build.rs`, `tests/`, `fixtures/`, `candidates/` | Native solver, CLI, checker, tests and compiled selector specifications |
| `vendor/ails-java/`, `reference-binaries/`, `validation/` | Pinned Java source, reference JARs, reference reconstruction, parity harnesses and fixtures |
| `benchmarks/public/`, `evidence/native-corpus/`, `evidence/external-corpus/` | Public inputs, HGS reference, runners and checked native/external comparisons |
| `evolution/`, `evidence/operational/` | Heuristic proposals, replay and tuning records, frozen deployment binary, operational models, raw trials, routes and paired analyses |
| `docs/implementation-plan.md`, `docs/history/` | Original plan, three original delivery logs, qualification transcript and complete seven-commit local solver history |
| `docs/images/vrp-craft.png` | Repository banner used by the package README |
| `SHA256SUMS` | SHA-256 digest of every other regular file in this delivery |

## Packaging verification

All 1,810 files from the cumulative stages 0–7 archive matched the clean source checkout byte for byte before packaging. The packaged README adds the project name, banner and log link. Source code, Java references, frozen programs and historical data were retained. A fresh extraction of the packaged solver passed `scripts/qualify-final.sh`. The command output and toolchain versions are in `docs/history/qualification.txt`. On the bundled E-n22-k4 instance, independent checks of PFD, DDD and EN each verified cost 375 with exactly four vehicles (seed 41, 30 iterations). A separate clone of `docs/history/solver-history.bundle` recovered all seven commits up to the revision above.

## Full chronological record

The three sections below reproduce the original delivery logs in order, including their limitations, earlier archive names, commands, hashes and outstanding work at the time. For this consolidated download use the extraction instructions above. The original Markdown files are included under `docs/history/`.

## AILS-AHD native Rust implementation log · stages 0–2

**11 December 2026.** Implemented the first three numbered stages of the eight-stage plan. The native solver runs the AILS-II backbone. Seed, PFD, DDD and EN now have executable Java references and fixtures for the next Rust stage.

### Delivery and reproduction

| Item | Value |
|---|---|
| Source archive | `AILS-AHD-Rust-stages-0-2.tar.gz`, 270,632 bytes |
| SHA-256 | `4763ecb90f035f68d99c30e72450583f6b11c862d43ae6991df8964de7e5547b` |
| Upstream | `vinymax10/AILS-CVRP` commit `e631331c76f001e652af9895e27f0fd8da8698c0` |
| Reconstruction source | Xie et al., arXiv:2602.23092v2, Figs. 8 and 10–14 |
| Local build checkpoints | Stage 0 `49af396`, Stage 1 `d6d279a`, Stage 2 `88696af`, packaged revision `07b320c` |
| Verified toolchain | x86-64 Linux, rustc and Cargo 1.85.1, OpenJDK and javac 21.0.13.1. No third-party Rust crates. |
| Contents | Buildable native library and CLIs, vendored Java source and license, four upstream instances, source for the reconstructed selectors and adapter, prebuilt reference JARs, reference fixtures, tests and benchmark contract |

The complete qualification passed after extraction of the delivered archive into an empty directory. To reproduce it, run these commands from the directory containing the archive. The tests rebuild both Java references locally. Source hashes are checked before compilation.

```sh
tar -xzf AILS-AHD-Rust-stages-0-2.tar.gz
cd ails-rust
bash scripts/qualify.sh
```

[Upstream source at the tested commit](https://github.com/vinymax10/AILS-CVRP/tree/e631331c76f001e652af9895e27f0fd8da8698c0) · [Paper revision](https://arxiv.org/pdf/2602.23092v2)

### Stage 0 · Java references and benchmark contract

Built separate pristine and instrumented Java JARs. The instrumentation supplies four named random streams via a master seed and records draw sites, moved nodes, route states and adaptive decisions. Recorded the source checksums, pristine sample and a one-iteration seeded trace. Recreated the four appendix selectors in an isolated Java adapter and bridged all four to an actual upstream E-n22-k4 solution. The bridge translates the per-route depot sentinels, customer indices, KNN rows and eligibility mask.

**Gate passed.** Repeated clean builds reproduced 33 selector fixtures and four upstream bridge traces. The 33 intentionally include 20 valid sequences, six invalid outputs, four exceptions and three work-limit cases. Those classifications preserve actual behavior in boundary cases, including selecting a depot or repeatedly selecting an already marked customer. The seeded Java AILS-II trajectory reproduced its saved one-iteration trace. The pinned E-n22-k4 input has SHA-256 `64abec768ee250e25523efe16519de5caa321ccea98aa927fc7b626629b09899`. One saved pristine run produced four routes of total cost 375.

The dispatch contract provisionally uses at most K nonempty routes, one round trip per vehicle, homogeneous capacity and mandatory service. It also names exactly-K as a separate policy. The synthetic training, selection and held-out windows and families are recorded in `benchmarks/synthetic-split.csv`. Real dispatch days, their partitions, the deadline and fleet policy await Steffen’s data and confirmation. No contact with Steffen was made.

**Seven stages remained after Stage 0.** The adapter exposes enough reference behavior to proceed with a native instance representation.

### Stage 1 · Instance representation, independent checker and tiny exact oracle

Implemented depot and external-ID mapping, rounded/unrounded Euclidean distances, matrix input and stable KNN order. Rust preserves wide integer matrix values for exact objective checks. The independent checker traverses route lists, reconstructs all depot arcs, computes costs and loads, checks mandatory coverage, rejects repeated vehicle use and enforces the requested fleet policy. The exhaustive oracle enumerates customer orders and partitions into nonempty routes for up to eight customers, including infeasible cases.

**Gate passed.** Seven supported fixtures matched Java on every stored distance bit and every retained KNN entry. The eighth fixture demonstrates that Java narrows a distance of 40,000 to −25,536. The reference-mode Rust loader rejects that rounded input. Ten instance/checker tests also exercised ties, duplicate coordinates, idle vehicles, an over-capacity route, a wrong objective, exact arithmetic on directed explicit weights and tiny fixed-fleet optima. These ten tests also passed when run from the isolated Stage 1 checkpoint.

Rust accepts folded LOWER_ROW data such as the bundled E-n13-k4. The upstream explicit reader expects particular physical line boundaries and earlier point initialization. Java all-row comparisons use the separate compatible fixture. Directed matrix checking and enumeration are available; native AILS-II move evaluation requires symmetric costs.

**Six stages remained after Stage 1.** The checker and fixtures provide a reference independent of the search implementation.

### Stage 2 · Native AILS-II and Java differential qualification

Implemented greedy construction, incumbent/reference/working states, sequential and concentric removal, removal ordering, both insertion rules, feasibility repair and iterative intra-/inter-route local search. Route state uses indexed predecessor/successor links, a physical depot per route, membership, load, prefix load, cost and dirty flags. Ported candidate ordering, adaptive destruction size, edge distance and reference acceptance. The public Rust API returns the best feasible incumbent seen, including initialization.

| Qualification | Observed result |
|---|---|
| Rust suite | 19 tests passed: nine library tests and ten instance/checker tests. |
| Interleaved Java/Rust replay | 65 seeded rounded cases on three upstream instances, 398 iterations, 39,456 matched records. These include 16,811 applied moves and 28 extra-route openings. The harness independently checks coverage, capacity and cost on the relevant phase and final outputs. |
| Independent accepted-move audit | On five of the replay cases, 1,207 accepted moves matched. Recomputed cost changes and load changes from before/after snapshots; checked repair gains and rankings. Observed 455 shifts, 51 swaps, 176 crosses, 107 inverted crosses, 259 Swap* moves and 159 2-opt moves. |
| Extended trajectories | 24 paired runs × 30 iterations, half rounded and half unrounded, with 32,035 matched records. RNG draws and ordered routes agree exactly. Checked integer costs exactly and floating totals to an absolute tolerance of 1e-8. |
| Independent phase replay | 2,400 randomized starting states, split evenly between rounded and unrounded distances. Final route membership, order and orientation matched. The objective comparisons recorded zero numerical differences in both groups. |
| Native command-line round trip | E-n22-k4, seed 41, 30 iterations, cost **375**, four vehicles. Both at-most-four and exactly-four checks passed. The checker rejected a forged objective, duplicate vehicle ID and an at-most-three claim for the same plan. |

The five accepted-move audit cases are included in the 65-case replay total. Randomized phase states are individual repair/search comparisons, not full dispatch runs. These results validate implementation behavior; they do not measure solver speed or comparative performance against OR-Tools or Gurobi.

#### One intentional incumbent difference

On E-n22-k4, seed 0, initialization gives cost 375. Java retains its initial routes but leaves the comparison objective at its sentinel. Its first iteration can overwrite that incumbent with cost 382. The reference replay reproduces this behavior. The public Rust solver keeps cost 375 at both zero and one iteration. This is covered by a regression test. The differential campaign also caught an early discrepancy in the *reported* destruction size on small instances. The final replay records the same clipped size as Java.

#### Remaining work and limits

**Five stages remain.** Stage 3 will add the four published selectors to native search and compare their raw output and eligibility-mask changes with the Java fixtures. Stage 4 will enforce a hard fleet limit during search, add previous-day starts and qualify deadline interruption. Stages 5–7 cover public performance benchmarks, offline heuristic evolution and the held-out fixed-fleet evaluation.

The Stage 2 solver follows Java’s flexible-fleet repair. It can open a vehicle, and the checker can reject the resulting plan under a stricter fleet policy. Runtime limits are checked between iterations; initialization or a single long iteration may overrun a short budget. Whole-instance and large-scale performance, paper-level AHD replication and a result on Steffen’s workload remain unmeasured.

#### Inspecting the results

Use `evidence/java-rust-parity.txt` for the per-case Java comparison and tool versions, `validation/parity/accepted_moves.csv` for frozen per-move counts, `validation/instances/` for full Java tables and `validation/selectors/fixtures/` for the JSONL oracle. The source-to-Rust mapping and discrepancy ledger are in `docs/reference-mapping.md`. The archive contains source and evidence; all local checkpoint identifiers above refer to this implementation run.

## AILS-AHD native Rust port · stages 3–5

**11 December 2026.** This release adds the published seed selector and all three evolved heuristics, a fleet-constrained solver with previous-day starts, and public CVRP qualification. All five native policies produced independently checked solutions on every one of the 110 public instances. The seeded Java and Rust AILS-II baselines tied on all 110 matched equal-iteration objectives. On the synthetic recurring fleet, warm starts were feasible immediately on all 60 trials. The results do not establish an operational advantage for any evolved selector.

| Plan stage | Implemented and exercised | Scope of evidence |
|---|---|---|
| 3 · Four published selectors | Native seed, PFD, DDD and EN, Java-compatible draws, deterministic fallback, reinsertion and tracing | 6,437 selector comparisons and 124 complete Java/Rust trajectory comparisons |
| 4 · Fleet and previous routes | At most K or exactly K nonempty routes, projection by stable ID, bounded repair/restarts, independent incumbent checks and streaming | Tiny enumerated optima, saturation and deadline regressions, 120 checked synthetic dispatch trials |
| 5 · Public qualification | Tiny/routine/full-corpus drivers, independent verifier, Java and HGS adapters, paired statistics and large-instance memory path | All 100 X and ten AGS in bounded equal-iteration runs. Eight X in matched one-second runs, two AGS in ten-second runs, and one X at the full paper duration. Full long-budget replication remains open. |

### Stage 3 · What matched Java

The selector implementations follow the paper's seed, PFD, DDD and EN listings (paper revision v2, Figs. 8 and 10–14). PFD reinitializes frequencies on each call. DDD preserves array-order random draws and Java heap handling of equal priorities. EN preserves array order within each shell. Both radius-based selectors skip empty shells without changing the order, number of random draws, or reference work-cap outcome.

* The standalone harness compared ordered selections, eligibility changes, RNG consumption and failure classifications on 33 frozen examples, four actual Java Solution snapshots and 1,600 generated states per selector. Of the 6,400 generated states, 5,836 returned valid sequences. The remaining 564 reproduced reference anomalies or work-cap outcomes.
* Integrated replay compared 83,003 events over 768 AILS iterations on 124 cases. That includes 32,347 moves, 63 route openings and 180 fallback decisions. Final route checks passed throughout.
* Production rejects invalid selections before mutating routes. An unusable raw selection falls back to the required number of distinct eligible customers in ascending ID order. Both implementations count each fallback. On the 100 X instances seed fell back 198 times and PFD 337 times over 6,000 calls each. DDD and EN had no fallbacks in that corpus.

Evidence is in `evidence/selector-differential.txt`, `evidence/java-ahd-rust-parity.txt` and `docs/selector-reference.md`. The reference for the evolved selectors is an executable reconstruction integrated into the pinned Java backbone.

### Stage 4 · Steffen’s recurring fleet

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

### Stage 5 · Public costs, time and memory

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

### Reproduce and continue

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

### Release verification

The delivered archive is 7,149,662 bytes. SHA-256 is `f0b5dd1e085367b46d126d9119912ff3ca71df8a6d4b90e9e2fcb5a9b298e818`. The cumulative source checkpoint is `ca06d15d3dacd552ef7920715a6cfdd58f90d1e1`. All 1,321 archived file contents matched their working-source hashes. A clean extraction passed the complete offline qualification and an additional all-features/all-targets Cargo test. The archive audit rechecked 1,772 final public route sets, including the 207 feasible external results out of 220 scheduled broad external trials. The 120 synthetic fixed-fleet results and the pristine Java comparison are additional checks. Formatting passed. Clippy completed with three style advisories about argument counts and a replay closure.

## AILS-AHD native Rust · stages 6 and 7

**11 December 2026.** The cumulative release adds an offline heuristic-design campaign, a parameter-only fcmaes comparison and an operational benchmark with fixed fleets and hard dispatch deadlines. The code-designed and parameter-only finalists are compiled into the same native binary. The synthetic held-out results are reported below. Steffen’s historical dispatch days, actual deadline and minimum worthwhile saving were unavailable.

### Stage 6 · Generation, selection and deployment

The paper-inspired campaign gives a proposer four operations: an independent design, a design inspired by selected parents, modification of one parent and variation of a parent’s constants. This implementation accepts a bounded expression language for selecting customers. Its build step generates human-readable Rust and links it to the native solver. Candidates can read route features and seeded randomness; the engine retains responsibility for route mutation. Rank and greedy strategies, checked arithmetic, deterministic ties and strict selector validation keep malformed or invalid candidates out of the fitness calculation. A failed designed selector produces exit 5. Production dispatch requires neither model access nor Python.

Eight proposals were generated by the requested Sol model in two successive generations. The second generation received the parents chosen after the first generation. Source, prompts, lineage, seeds, hashes, compiler settings and the native Rust lowering are archived. The three screening reviewers used separate model contexts. Token counts and the provider’s exact build identifier were unavailable; the recorded model was `gpt-6.2-sol` and there were zero external API calls. The request/response mailbox can drive a new campaign or replay these records offline.

| Qualification | Measured result |
|---|---|
| Operational code-design pilot | Four proposal operators, two generations, eight proposals plus one bootstrap. Nine programs built, each passing 256 raw selector tests. Eight one-core workers scored a total of 480 fixed-fleet runs: 360 training and 120 fresh selection, 120 AILS iterations per run. |
| Interruption and replay | A split run resumed after generation 1 and an independent one-shot run reproduced survivor IDs, finalist scores and all 480 checked costs and route hashes. Reopening the complete run added zero attempts. |
| Public paper-design slice | Ten Appendix B.2 instances × two seeds at ten iterations per solve. The reduced-work unscreened run used 160 solves and selected Cross-route Relay, with a 4.3480% gap to the frozen BKS on fresh seeds. |
| Vote-3 | Twelve recorded votes on four first-generation programs. One was rejected 2–1 and audited on all 20 training trials. The 120-solve run selected the same public finalist; different finalist counts also affected total work. |
| Appendix B.3 | An aggressive lower stop probability of 0.9 rejected all four proposals after 44 partial evaluations. The full audit found one false rejection: Cross-route Relay scored 4.0624% against the incumbent’s 4.1642%. No eligible finalist remained in that run. |
| Paper-scale profile | Population 25, ten generations, four operators and 1,000 proposal slots. At `3n` seconds per solve, the ten instances and two seeds need 7.782 core-hours per completely scored program, or about 7,782 core-hours for 1,000 before bootstrap and validation. The full-duration design campaign remains unrun. |

All nine operational designs tied on training mean cost, 453.1. The three finalists scored 433.475, **433.025** and 433.050 on the distinct selection family and fresh seeds. The winning design favors stops near a random anchor, rewarding the saving from removing a stop relative to its depot distance and adding a smaller demand term. The compiled design source SHA-256 is `33c2e1a67eac2c2572ed0cfaae7ec4f36666d731e6efb34ac4303d9501f81dcf` (candidate input bytes).

#### Parameter-only comparator and resources

The four published selectors tied at 453.1 on training. The declared tie rule selected seed. A genuine fcmaes 2.3.0 BiteOpt run then evaluated eight proposed thresholds plus the published origin, using the same inputs, objective and 360 training + 120 selection tickets as code design. A lower threshold produced a training mean of 453.25. On selection, the published threshold of 0.5 scored **433.000**, versus 433.050 for each alternative finalist. The frozen parameter-only control therefore has the same policy as published seed. All 680 saved routes from the four-way static selection and subsequent tuning were checked again. The tuned source SHA-256 is `33007615e3e0c970e65548d031b9c0c98cb561fdc49105c4546d70abfe3c6b35`.

| Activity | Measured cost |
|---|---|
| Published static selection | 200 solves, 6.95 accounted CPU-seconds and 3.88 s elapsed |
| Parameter-only tuning | 480 solves, 16.35 accounted CPU-seconds and 9.26 s elapsed |
| Operational code design | 480 solves, 17.96 solver CPU-seconds and 139.41 s summed build wall time. Eight model proposals and nine builds. |
| Comparator selection | 288 cold-process one-second validation trials, both cold and warm starts. All 2,508 staged snapshots independently checked. OR-Tools used about 0.0274 subprocess hours, Gurobi 0.0317. |
| Example amortization over 250 dispatch days | Code design contributed 0.072 solver CPU-seconds and 0.558 summed build seconds per day. Parameter-only tuning contributed 0.065 accounted CPU-seconds per day, plus 0.028 for the preliminary static selection. |

Equal training and selection tickets control solver work. Code generation and compilation add real costs. Wall time, CPU time and model usage are separate quantities; the accounting does not assign a token price or monetize engineering effort.

### Stage 7 · Synthetic fixed-fleet experiment

The generator and historical importer support stable IDs and dated previous-day routes. Real imports pin costs, fleet policy, source-day route validity and availability at the dispatch cutoff. The cross-solver operational profile supports symmetric nonnegative travel costs, homogeneous vehicles, mandatory indivisible service and one trip per vehicle. OR-Tools Routing enforces capacity and nonempty vehicle counts. The Gurobi model uses binary arcs, route-load constraints and explicit ordering for connectivity, including zero-demand customers. It matched an exhaustive oracle on 17 directed microinstances. A restricted Gurobi 14.0.0 license and OR-Tools 9.15.6755 were actually exercised.

The frozen configurations were OR-Tools insertion with guided local search and Gurobi MIPFocus=3. They returned valid plans on 36/40 and 40/40 eligible validation case/start pairs, respectively. All held-out synthetic models fit the restricted license. Twenty distinct Gurobi MPS models cover the 24 held-out days, since the four unchanged controls share their preceding instance.

Grid-A was used for training, grid-B for selection and grid-C for held-out evaluation in later weeks. There are four independently seeded held-out series and **24 series-days across six calendar dates**. Twelve days are ordinary recurring dispatches. Four each are unchanged controls, near-capacity stress cases and small provably infeasible packing cases. Fleets have three or four vehicles; two series require exactly K tours and two permit at most K. Ordinary days have 14–24 customers at 71–85% utilization. Stress days reach 98–99% utilization. Every solver received the same information for a paired day and start. Direct reuse and deterministic repair have warm treatments only.

The primary qualification has 4,800 one-second trials, ten seeds per day, cold and warm starts and one pinned core per solver. Each complete day/seed/deadline block runs all arms on the same core. The timer starts before process launch and stops accepting routes at the deadline. A separate Rust checker has to finish before a plan can be scored. The raw archives retain route bytes, receipt and verification times, checked costs, diagnostics, memory and any certified bound. The secondary test uses the preregistered first recurring case, one seed and both starts at 10 and 60 seconds. Wait4 RSS can include an inherited subprocess-launch floor for small native solvers.

#### Held-out answer

**The evolved code provided no incremental cost saving over parameter-only tuning on this workload.** The two arms returned identical checked costs on all 400 feasible paired trials across ordinary recurring, unchanged and near-capacity days. On the primary recurring cases there were 120 mutually feasible trials per start, covering 12 series-days. The table gives mean day-level savings for designed Rust relative to the named comparator. Positive values favor designed Rust. The intervals resample complete series 10,000 times.

| One-second comparator | Cold saving, 95% interval | Warm saving, 95% interval | Feasible pairs, cold / warm |
|---|---:|---:|---:|
| Parameter-only Rust | 0.00% [0.00, 0.00] | 0.00% [0.00, 0.00] | 120/120 and 120/120 |
| Gurobi | 4.07% [1.25, 7.11] | 3.60% [0.78, 7.18] | 120/120 and 120/120 |
| OR-Tools Routing | −0.12% [−0.37, 0.00] | +0.45% [0.00, 1.35] | 120/120 and 120/120 |
| Deterministic previous-day repair | — | 4.03% [1.12, 6.94] | Warm 120/120 |
| Direct reuse | — | 3.11% [0.00, 6.22] | Warm 40/120. Designed alone was feasible on the remaining 80. |

The native AILS-II backbone and the published static Rust selectors also matched the designed arm’s day-level recurring costs. The Gurobi comparison therefore shows the value of the existing routing search at this cutoff. It supplies no evidence that changing the selector code improved on that search. Gurobi reached a matching bound and verified cost on two cold and five warm ordinary one-second trials. At 10 and 60 seconds on the prespecified 15-customer case, designed Rust, tuned Rust, OR-Tools and Gurobi all returned **357** from both starts. Gurobi also returned a matching bound of 357 each time.

On the near-capacity stress cases, both finalists and Gurobi produced timely feasible plans on all 40 trials per start. Designed Rust’s mean saving versus Gurobi was 10.75% cold and 10.24% warm. OR-Tools achieved 30/40 per start and tied the designed cost on those mutually feasible trials. Every solver failed to produce a feasible plan on the four deliberately infeasible days, as expected. Gurobi explicitly proved infeasibility in all 80 cold/warm runs on those days. Direct reuse returned a feasible plan on every unchanged control and on one third of the ordinary recurring warm trials.

Median elapsed time to the first independently verified ordinary plan was 5.89 ms cold and 6.20 ms warm for designed Rust, 61.43 ms and 57.49 ms for Gurobi, and 95.64 ms and 93.35 ms for OR-Tools. These are fresh-process latencies that charge the relevant runtime startup and validation. The full report separates time to first warm improvement, P95 elapsed time, capacity utilization, fleet size, incumbent sequences and censored runs.

Outside the held-out comparison, X-n101-k25 illustrates sensitivity to the fleet cap and restricted license. With at most 25 vehicles and five seconds, the three tested native arms and OR-Tools returned no feasible plan. With 26 allowed, designed and tuned reached 27,591 and the baseline reached 27,597, all checked. OR-Tools returned no plan in that seed. Gurobi reported a license-size limitation on both runs. These are unavailable Gurobi comparisons. An unsuccessful heuristic search supplies no infeasibility proof.

#### Verification and decision

The final primary records contain 3,860 feasible outcomes, 860 searches without a feasible result and 80 proofs of infeasibility. The archive audit independently recomputed **15,051** primary route snapshots, 58 long-deadline snapshots and 49 public diagnostic snapshots. The original Stage 6 campaigns, repeat and screening controls added 1,340 independently rechecked route sets. The parameter-only and static race added 680. These counts describe the distinct audits and include intermediate incumbents and repeat runs.

An initial portion of the timing campaign overlapped the last Stage 6 validation jobs. Before inspecting solver rankings, we identified every already-started block. All 83 affected primary blocks (1,660 trials) and both secondary blocks (16 trials) were repeated in full on dedicated benchmark CPUs. The official tables use the uncontended repeats. The earlier attempts, block list and route evidence are archived separately. The measured host was an AMD EPYC 9V45 Linux system with nine available logical CPUs. These data describe the tested fresh-process configurations on that host.

**No numbered implementation stages remain.** Steffen’s operational decision is still open. Four small synthetic series across six calendar dates cannot establish that an operator should adopt a new solver or replace Gurobi. To evaluate the real deployment, import historical days with their actual previous routes, agree on fleet semantics, primary deadline, smallest worthwhile saving and tolerable feasibility loss, then evaluate the frozen candidates on later dates. The shipped importer and runner support that experiment. The full paper-duration Stage 5 comparison and the 1,000-proposal paper-scale Stage 6 run also remain unexecuted.

### Release and reproduction

Stage 6 source checkpoint: `0fa2c39`. The tested source baseline for stages 0–5 is `ca06d15`. The pre-hold-out freeze pins 137 artifact hashes. Its SHA-256 is `ad7ba63dd6f8a9b33add005dbca775f2668b3e904e2d03ae0dcda72e36491f94`. The included x86-64 Linux deployment binary is `evidence/operational/deployment/ails-rust`, SHA-256 `0aaf5c74e6d6e101253d0ab006307a43b2f459684d09486cb2afe7a8ae996d0e`. It includes both finalists. The original plan, prior Java reference, HGS public baseline, corpus, new MIP models, candidate sources, costs, selected programs, raw records and route checkers are included.

```sh
tar -xzf AILS-AHD-Rust-stages-0-7.tar.gz
cd ails-rust
bash scripts/qualify-final.sh
```

The native solver builds offline with Rust 1.85+ and Cargo. The full source suite also uses Linux, Python, JDK 21, C and C++ compilers and standard Unix tools. To exercise the optional live solver tests, use a Python environment with the pinned comparator packages and a usable Gurobi license. Native deployment and verification of archived routes require no optimizer service. See `evolution/README.md` for generation and replay, `evolution/tuning/README.md` for fcmaes tuning, `evidence/operational/README.md` for benchmark commands and `evidence/operational/analysis/results.md` for all paired measurements.

#### Delivered archive verification

Cumulative checkpoint `3fff7af0296ad6cf7993abce0e9d1988c1cf0812` produced a 15,332,014-byte tar.gz with SHA-256 `afcac7dcbe40eb3bcabfeea57484918e1c1de256a76f46a2f84c5a2a943f6ec3`. All 1,810 archived file contents matched their working-source hashes. A fresh extraction completed `scripts/qualify-final.sh` with exit 0, including the original Java differentials, Rust all-features tests, all six live comparator tests with installed OR-Tools and Gurobi, freeze verification, both campaign replays and archive route audits. An additional timed dispatch launched from the extracted frozen binary and produced four feasible plans with six independently verified incumbent snapshots.
