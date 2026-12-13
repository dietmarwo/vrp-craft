# Eight-thread parallel dispatch for vrp-craft

Implementation and evaluation plan • 13 December 2026 • [Source revision be55b6b](https://github.com/dietmarwo/vrp-craft/tree/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92) • Rust package `ails-rust` 0.1.0

## Decision to make

Can one dispatch use eight CPU threads to return a cheaper independently verified plan before the same deadline, while preserving the chance of finding a feasible plan? Would sharing the instance and search results help more than launching eight copies of today's solver?

**Build independent multi-start first.** Then diversify the starting routes, vary the removal rules and test limited cooperation. Keep the simplest version that earns its complexity. Preserve today's serial API and default CLI behavior. Offer the new mode explicitly with `--threads 8`.

Every timed comparison gets **exactly eight solver threads and an eight-CPU allocation**, one dispatch at a time. The reference runs eight concurrent single-threaded processes on that same dispatch and takes their best checked result. There is no thread-count sweep. Serial replay is a correctness test only. These experiments can measure the value of different eight-thread designs. They cannot establish speedup over a single core.

This document specifies work to implement. All thresholds and experiment sizes below are proposed in advance. No parallel performance results have been measured.

## 1. Start from the existing implementation

| Source at the pinned revision | Consequence for the design |
|---|---|
| [Dispatch construction and repair](https://github.com/dietmarwo/vrp-craft/blob/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92/src/dispatch.rs) | Attempt zero sorts by decreasing demand. Random shuffling begins on later attempts. Different seeds can therefore produce eight identical first plans. A valid warm start is also deterministic. |
| [Search engine](https://github.com/dietmarwo/vrp-craft/blob/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92/src/engine.rs) | `improve_dispatch` performs local search before the first randomized perturbation. Measure duplication both before and after that local search. Each search owns its reference, best solution, random streams, adaptation and selector state. |
| [Instance storage](https://github.com/dietmarwo/vrp-craft/blob/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92/src/instance.rs) | Share one immutable instance, including distance data, external IDs and nearest neighbors. Cloning the instance copies the vectors. Large coordinate cases already support on-demand distances. |
| [CLI](https://github.com/dietmarwo/vrp-craft/blob/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92/src/main.rs) | The clock starts before input loading. Route records flush after the cost line. Keep one writer, the existing format and exclusive file creation. |
| [Operational runner](https://github.com/dietmarwo/vrp-craft/blob/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92/benchmarks/operational/run.py) | The current pool pins a trial to one CPU. A child inherits that mask. Simply passing a new thread flag would leave eight threads competing on one CPU. |
| [Prior dispatch evidence](https://github.com/dietmarwo/vrp-craft/tree/be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92/evidence/operational) | Several methods tied on the small recurring days. Use them for latency and regression tests. Include larger fixed-fleet cases to expose differences in route quality. |

Scope covers `--exact-routes K` and `--max-routes K`, rounded and unrounded costs, cold starts and `--previous`. Preserve the flexible-fleet Java reference path, move replay, candidate compilation, checker rules and existing experiment archives. Defer flexible-fleet parallelism, distributed search, GPU work and changes to external solvers.

## 2. Define the eight-thread contract

### Proposed interface

```sh
# Proposed commands after implementation
cargo build --release --locked --bin ails-rust
solver=target/release/ails-rust
model=vendor/ails-java/data/E-n22-k4.vrp
out=$(mktemp -d)
"$solver" solve "$model" --exact-routes 4 --threads 8 --strategy independent \
  --selector en --seed 41 --iterations 30 > "$out/previous.routes"
"$solver" check "$model" "$out/previous.routes" --exact-routes 4
"$solver" solve "$model" --exact-routes 4 --threads 8 --strategy portfolio \
  --previous "$out/previous.routes" --seed 41 --time-ms 1000 \
  --incumbents "$out/events" > "$out/today.routes"
"$solver" check "$model" "$out/today.routes" --exact-routes 4
```

- Add `src/parallel.rs` and export `solve_dispatch_parallel` from the library. Accept borrowed instance, existing dispatch config, optional previous routes, parallel options and a fallible incumbent sink. Return the winner, global timings, termination reason and eight worker summaries. Avoid adding required fields to existing public structs.
- With no new options use today's code path. The target CLI example assumes the portfolio passes its tests. If it is dropped, use independent mode with EN for the second solve. Accept only eight for the new parallel mode. Default to `independent` when enabled. Reject unsupported combinations clearly, including parallel flexible fleet, parallel options on `check`, and explicit selector overrides in a predefined mixed portfolio. Record the full effective configuration.
- Use scoped standard-library threads. The caller runs worker 0 and launches seven peers. Include output coordination in worker 0. No extra solver coordinator, nested worker pool, or new Rust dependency. Keep CLI files and the user callback on the caller thread.
- `--iterations N` means up to N AILS iterations **per worker** after initialization. Report actual totals and local iteration of the winner. `--restarts N` remains N extra fresh attempts per worker after the first. Preserve N = 0 behavior. A target may end a worker's own search. Avoid cross-worker early exit during deterministic replay.
- `--time-ms T` means one absolute monotonic deadline for the whole dispatch. Charge input, setup, projection, thread creation, repair, initial local search and checking. Pass the remaining time to the engine once per worker and the common cutoff through every stop hook. Keep the time-based adaptation in `src/engine/control.rs` continuous. Record shutdown overrun separately.

### Worker seeds and ordering

Worker 0 receives the supplied seed unchanged. Derive the other seven with a versioned SplitMix64 sequence keyed by master seed and worker ID, using wrapping arithmetic. The search and selector generators mask to 48 bits. Reject a derived seed if any of its low-48-bit offsets 0 through 4 overlaps another worker's reserved offsets, including wraparound. Advance deterministically and log the final seeds. Test seed 0, 41, values separated by 2⁴⁸ and `u64::MAX`. Distinct initial states do not guarantee independent random streams.

For fixed work, select the minimum by checked cost, worker ID, then local iteration and emission index. Use the existing integer or floating objective type, reject nonfinite costs and keep the checker tolerance separate from ranking. A tie can change final route identity without a cost improvement. Emit only strictly improving costs. Require deterministic final route bytes and worker counters for independent fixed work. Timed runs and asynchronous event order can vary.

### Publication, cancellation and failures

1. Validate the instance, fleet and all eight configurations before spawning. Compute projection and simple infeasibility proofs once. Share projection read-only. Preserve its single output file even if a cold worker wins. Report warm-start disposition and winning start type separately.
2. Each worker uses private mutable solutions, random state, scratch arrays, statistics and repair state. Reuse `checked_incumbent` and `check_routes` before publication. Never share a mutable route. Store an immutable best snapshot per worker with cost, worker, iteration and check completion time.
3. Give each peer a bounded mailbox holding the first checked solution until consumed and the latest improvement. Use short locked swaps and a dirty flag. Coalesce superseded improvements. Avoid blocking search on a slow writer. Worker 0 drains at safe stop polls, on its own improvements and while waiting for peers. Throttle polls by time, initially 0.5 ms. Measure notification delay and coalescing. Never hold a lock across checking, file I/O or callbacks.
4. Use strict cutoff checks before and after verification and before dispatching an event. Track internal check, stream visibility and external verification as distinct timestamps. At final reduction include every worker’s best internally checked in time, even if its event was coalesced. Score only externally verified records completed before the parent cutoff. A slow callback cannot extend the cutoff. No partial record can win.
5. Cancel peers on fatal errors, join every launched thread and surface the cause. Keep exit codes 0 for a checked plan, 2 for execution or input error, 3 for exhausted budget without a plan, 4 for a valid direct proof and 5 for a compiled selector contract failure. Treat a checker mismatch, panic, writer error or selector failure as fatal even after earlier emissions. Invalidate the trial in the runner. Exhaustion across eight searches never proves infeasibility.

## 3. Implementation sequence and stopping rules

After each stage record the commit, tests, measured change, failures, remaining stages and whether the next step is justified. Preserve a working fallback after every stage. Run experiments on development inputs until the final freeze.

### Stage A — Build the matched reference and runner

Create `benchmarks/parallel8/` with a manifest builder, runner, audit, report and tests. Reuse operational input validation, route parsing and checker logic. Keep the archived runner reproducible.

- **P8** launches eight instances of the pinned CLI with selector EN, identical input, one seed each, separate stream files and one parent deadline. Start the clock before the first launch. Give each child only the remaining budget. Rotate launch order by block. Select the best externally verified plan from all eight streams.
- Apply one common eight-CPU affinity mask to the runner, all solver children and checker subprocesses. Choose eight distinct allowed logical CPUs, prefer distinct physical cores when visible and log topology. Refuse a smaller mask or known quota below eight CPUs. Verify inherited masks through Linux task status. Record CPU model, effective quota, throttling, RAM, toolchain and executable hashes. No spare CPU is assumed for checking.
- Run exactly one trial at a time. Keep unrelated work off those CPUs. Set numerical library thread limits to one. Count solver threads and sample per-thread CPU time on a long smoke case. Confirm eight active searches and zero overlapping trial groups. Never combine eight outer campaign workers with an eight-thread solve.
- Use one observer for both arms. Read complete records fairly across streams. Deduplicate by route hash, check the first candidate promptly and prioritize the cheapest pending improvement. Verify with a pinned checker and the matching fleet and rounding flags. Audit every scored route after the run. Record checker backlog and time. Cap the launch reserve identically across arms, initially the existing 4 ms. Do not adjust it per solver.
- Freeze the reference build from the pinned source with the same compiler and release flags used for the candidate. Keep historical deployment files intact. Randomize arm order within paired blocks using a recorded seed. Support resume only when all source, workload, hardware and settings hashes match. Repeat a whole interrupted block and retain its earlier records.

**Exit test.** Deliberately use a one-CPU mask, delayed check, truncated stream, stale route, bad cost, native exit 5 after a valid record, forced timeout and interrupted resume. Verify rejection or correct timeout classification. A parent timeout keeps only previously verified events and is distinct from a fatal solver error. Report how often the parent had to kill a process.

### Stage B — Implement independent multi-start

**I8** uses the same eight seeds, selector EN, start policy, attempt order and budgets as P8. Share parsed data and projection. Keep the original first construction and initial local search in each worker to isolate the effect of the execution model. Extract common helpers in `src/dispatch.rs` while retaining the original serial entry point. Add cancellation to the existing stop closure and incumbent checks. Route CLI selection through `src/main.rs`.

**Exit test.** On fixed iterations, independently replay each worker through the original solver. Compare checked route bytes, objective, warm disposition, repair counts and iterations. I8 must return the same minimum. Verify the time-budget path separately. Profile setup, duplicate plans, initial local search, total work, peak memory and publication latency. If I8 loses feasible cases, investigate affinity, deadline handling and stream contention before adding heuristics.

### Stage C — Diversify construction without changing selectors

**D8** retains EN everywhere. Use the following table for the first attempt. An accepted warm start is always retained as a checked candidate before perturbation. If no previous plan exists or repair fails, use the specified cold policy. Keep the restart cap fixed and use the existing repair and local search after each construction.

| Workers | Cold construction | When previous routes are usable |
|---|---|---|
| 0 | Original attempt zero | Original projection and repair, unchanged |
| 1 | Original demand order with shuffled ties | Same checked start with a different search seed |
| 2–3 | Different shuffled customer orders | Remove 5% and 10% of customers respectively, then reinsert and repair |
| 4–5 | Demand order with independent randomized ties and all allowed slots | Fresh starts |
| 6–7 | Randomized order with all allowed slots | Fresh starts |

For at-most fleets, retain the original minimum-slot first attempt for workers 0–3. Exact fleets always start with K slots. Never mutate the shared warm plan. Keep the last customer of a route when removing would violate exact occupancy, cap removal at eligible customers, and fall back safely if reinsertion stalls. Use separate construction randomness so the AILS streams remain paired. Measure distinct undirected edge sets, first checked cost, failure rates, time to first plan and winning worker frequencies. If diversity rises but coverage or cost deteriorates, retain I8.

### Stage D — Compare a fixed selector portfolio

**H8** changes only the eight selectors relative to D8. Assign workers 0–7 respectively to EN, baseline, PFD, DDD, seed, EN, PFD and DDD. Rotate assignments for workers 1–7 across development blocks to diagnose confounding between start policy and selector. Keep one fixed mapping throughout selection and qualification. Compare H8 against D8 and I8. Inspect improvements after the initial local search, selector overhead, feasibility rescues and marginal wins when each worker is omitted from the recorded results. This last calculation is diagnostic only.

Test one additional portfolio replacing the duplicate PFD and DDD with the frozen `tuned` and `designed` selectors only if the development results show selector-dependent gains. Run both candidate contract checks first. Freeze a single mapping before selection. Keep EN throughout if the portfolio offers no reproducible advantage.

### Stage E — Test cooperation only when workers stall

Proceed if at least 25% of feasible development trials have a worker that completes 100 iterations without improvement while another worker has a better checked plan. Otherwise document the observed stall rate and skip this stage.

**C8** starts from the strongest simpler design. Keep workers 0–3 independent. At completed iteration boundaries only, workers 4–7 may import a checked solution after 100 stagnant iterations, at most twice per run. Require a strict advantage over the worker's reference and at least 5% different edges, measured with a canonical undirected edge multiset including depot links. Preserve multiplicity for single-customer routes. Copy the donor's routes, rebuild indexed links and loads with `Solution::from_routes`, mark modified routes, recheck, then apply the receiver's next perturbation. Keep the receiver's own best, streams, acceptance controls and remaining budget. Never copy a donor's caches or reset the deadline.

Start with one published best snapshot. Measure successful imports, improvements after import, diversity loss, copying time and lock delays. Use asynchronous snapshots only for wall-time mode. For deterministic tests publish at fixed iteration epochs in worker order, handle early retirement explicitly and test cancellation with one worker missing. If deterministic exchange adds too much complexity, scope the experimental CLI strategy to time budgets and replay a recorded sequence of imports in tests. Drop cooperation if gains disappear against its direct predecessor.

### Stage F — Profile before parallelizing local search

Instrument construction, repair, initial and subsequent local search, selector, checking, waiting and publication separately. Measure overhead with detailed instrumentation disabled and enabled. If repeated initial construction or local search dominates, first compute a common deterministic start once and clone the checked result for equivalent workers. Confirm fixed-work trajectory equality. Keep the independent implementation for comparison.

Only prototype parallel move evaluation if local search consumes over 60% of search CPU, profiling identifies a large read-only scan and the simpler eight-worker designs fail the quality target. Reuse all eight workers for a single common initial scan, then release them to independent searches. Partition candidate enumeration, retain original visit indices, merge in serial order and apply moves on one owner. Compare move traces and fleet occupancy after each accepted move. Never create nested pools. Abandon the prototype if barriers, memory traffic or changed move ordering erase the benefit. Record a justified skip as a completed decision.

### Stage G — Freeze, qualify and document

Choose one finalist on selection data. Lock code, build flags, selector hashes, seeds, deadlines, generated instances, hardware policy, score definitions and the decision rule before timed qualification. Keep `evidence/operational/freeze.json` and its archived deployment unchanged. The old final qualification checks current source hashes. Run its original audit from a separate clean checkout of the pinned revision. Add a new versioned freeze and audit under `evidence/parallel8/` for the new code. Preserve old hash failures as meaningful evidence of a changed revision. Never relabel old timings as measurements of the new build.

## 4. Workloads and measurement budget

### Development and confirmation split

1. **Correctness.** Use the bundled E-n22-k4 example, the existing tiny exhaustive cases, dispatch tests, explicit matrices and unrounded coordinates. Include one on-demand coordinate storage test for accidental instance duplication. No speed claim follows from these checks.
2. **Development.** Use the eight X rows marked `routine=1` in `benchmarks/public/manifest.csv` and the 24 synthetic training days. Run three master seeds 41001–41003, one second per public case and 250 ms per synthetic start. That is 60 seconds of scheduled deadlines per arm. Use both cold and warm starts on synthetic days. Add profiling runs on the two largest routine cases at five seconds.
3. **Selection.** Use the 24 synthetic selection days and a disjoint public slice. For each size band below, use hashed ranks 7 and 8 from the same eligible pool. Run seeds 42001–42005, both synthetic starts at 250 ms and public cold starts at one and five seconds. This costs 300 seconds per arm. Compare at most the two best development variants with I8. Freeze the winner before opening qualification results.
4. **Qualification.** Run P8, I8 and one distinct finalist. If I8 wins selection, run only P8 and I8. Use seeds 43001–43005 for every arm. The existing held-out days have published results. Treat them as regressions. Reserve the following X cases for confirmation of this change, with no tuning on their timings.

The 24 confirmation files below were selected from `set=X`, `split=independent`, `routine=0`. Within each band, sort by ascending input SHA-256 and take six. The file hashes and those of the eight routine cases were checked against the pinned manifest while preparing this plan.

| Customers | Reserved confirmation cases |
|---|---|
| 100–249 | X-n120-k6, X-n153-k22, X-n214-k11, X-n167-k10, X-n139-k10, X-n110-k13 |
| 250–499 | X-n322-k28, X-n351-k40, X-n344-k43, X-n303-k21, X-n367-k17, X-n313-k71 |
| 500–749 | X-n641-k35, X-n733-k159, X-n599-k92, X-n513-k21, X-n502-k39, X-n670-k130 |
| 750–1,000 | X-n766-k71, X-n957-k87, X-n856-k95, X-n876-k59, X-n895-k37, X-n979-k58 |

Use the operational public importer with the filename K as an **at-most** constraint. Treat K as an experimental fleet setting. Avoid assuming that the paper's best-known cost used that same fleet policy. Keep tight cases even if all methods fail. Run a separately labeled K+1 sensitivity test on every reserved case at one second. Never pool K and K+1.

### Larger recurring dispatch cases

Create eight fresh, reproducible synthetic series for the warm-start test. Use two series at each of 100, 250, 500 and 1,000 customers. Use stable IDs, integer rounded Euclidean costs, capacity 100 and exactly one vehicle per ten initial customers. Generate ten customers per planted route with demands from 4 to 9. Place the route centers in overlapping clusters and shuffle customer IDs. Save an independently checked historical plan for day zero.

- Day 1 changes demands and moves 5% of coordinates. Keep each witness route feasible by bounding demands at 10 and retain its previous membership.
- Day 2 replaces 10% of customer IDs with new stops of bounded demand, keeping the fleet and total stop count fixed. Substitute the new customers in the same route slots to preserve a hidden feasible witness with ten stops per route.
- Day 3 keeps all day-2 IDs. Pair the previous ten-stop routes. Set every demand to 9, then raise two demands in the first route of each pair to 18 and lower two in the second to 1. Previous loads become 108 and 74. Exchange one 18 and one 1 in the hidden witness to obtain 91 and 91. Check that the previous plan fails capacity and the witness passes.

Use fixed generation seeds 53001–53008. Only yesterday's checked historical routes are exposed for a warm start. Give every arm the same prior bytes, dates and availability timestamps. Never pass today's witness, future routes or another arm's outputs to a solver. Include one additional development series per size using seeds 51001–51004 to test the generator and importer. Freeze the generator and all input hashes. Label these synthetic results separately from actual operator data.

### Qualification runtime

| Workload | Cases × starts × seeds | Deadlines | Trials per arm | Scheduled seconds per arm |
|---|---:|---|---:|---:|
| Public X, at most K | 24 × 1 × 5 | 1 s and 5 s | 240 | 720 |
| Public X, at most K+1 | 24 × 1 × 5 | 1 s | 120 | 120 |
| Existing synthetic days | 24 × 2 × 5 | 250 ms and 1 s | 480 | 300 |
| Larger recurring days | 24 × 2 × 5 | 1 s | 240 | 240 |
| **Total** | | | **1,080** | **1,380** |

Three arms give **3,240 trials and 69 minutes** of summed deadlines. Two arms give 2,160 trials and 46 minutes. These are scheduling estimates. Launch, cleanup, compilation, replay, warm-ups, audit and retries require additional time. Early exits may save time. Do not multiply by eight again. All eight searches run concurrently within one trial.

## 5. How to decide what ships

**Primary outcome.** On the 24 reserved public X cases at K and one second, compare checked cost of the finalist with I8. If I8 is the finalist, compare it with P8. Always report P8 versus I8 and the final choice versus P8. For each seed on which both arms return a checked plan, calculate `100 × (reference cost − candidate cost) / reference cost`. Positive means cheaper. If reference cost is zero report the absolute difference separately. Average paired savings within each instance, then weight instances equally. Report unpaired failures, jointly feasible counts and both-failed counts next to every cost estimate.

**Uncertainty.** Use 10,000 paired bootstrap resamples with seed 63001, resampling whole instances or entire recurring series and retaining all associated seeds and days. Report the mean, median, 95% interval and win/tie/loss counts. Keep time limits, fleet policies and start modes separate. Four or eight series give weak evidence about generalization. Publish individual series outcomes. If fewer than 18 of 24 primary instances have at least three paired feasible seeds, mark the cost result inconclusive. Keep all failures visible.

**Proposed promotion gates**

| Gate | Required result |
|---|---|
| Correctness | Zero invalid scored routes, incorrect proofs, accepted late records, deadlocks, silent worker failures or fixed-work replay mismatches. |
| Feasibility | No loss of checked feasible trials in aggregate on the primary set versus either control. No new complete loss of an instance solved by a control. Review every paired loss in warm and stress cases. |
| Additional search complexity | Require at least 0.5% mean primary saving over I8 with the 95% interval above zero, or at least a 2 percentage point absolute gain in primary feasibility with no mean paired cost loss. Report the paired feasibility interval as well. |
| Responsiveness | On the small recurring cases, p95 time to first externally verified plan may increase by at most the larger of 2 ms and 10% relative to I8. Report missing plans separately and count timeouts at the cutoff for the capped latency summary. |
| Resource use | Confirm the eight-CPU limit, bounded queues and no stranded processes. Report solver-group peak memory versus P8 and I8. Investigate a finalist exceeding I8 peak memory by more than 20% before promotion. |

For choosing I8 over P8, accept comparable primary quality within 0.25% mean cost loss and identical or better coverage if peak memory or p95 first-plan latency falls by at least 15%. A direct quality or feasibility gain meeting the thresholds above can also justify I8. If neither holds, retain P8 as the practical reference and label native mode experimental. If an advanced strategy fails its gates, retain the simpler qualifying design. Never tune on the confirmation results and rerun the same set as fresh evidence.

**Additional diagnostics.** Capture per-worker iterations, construction attempts, failed repairs, moves, selector calls, useful imports, first checked time, winner ID, time to last improvement, elapsed CPU seconds and shutdown delay. Capture route hashes and verified improvement traces. Report setup and search separately. For P8, sample the sum of simultaneous process memory, preferably proportional set size on Linux. A maximum of eight independent RSS peaks cannot represent aggregate consumption. Record measurement overhead and missing samples. Lower time to a checked target and lower cost at deadline are separate findings.

## 6. Regression suite and handoff

- Add `tests/parallel_dispatch.rs` and CLI integration tests. Cover both fleet policies, empty and singleton cases, demands above capacity, total-demand proofs, infeasible packing without a supported proof, zero iterations, setup exhaustion and deadline expiry during repair, local search, callback and checking.
- Check accepted, repaired and rejected previous plans, duplicate IDs, vanished and new customers, missing slots, empty routes, bad projections and exclusive output creation. Assert independent checker success and cost at least the exact optimum on tiny solvable cases. Require equality only on fixtures where it is guaranteed.
- Exercise equal-cost solutions, floating ties, seed wraparound, worker launch failure, injected panic, poisoned state, slow callback, full mailbox, broken output and cancellation during exchange. Repeat a fixed-work case 50 times with perturbed scheduling. Compare final bytes and per-worker work counts. Use an injected clock or synchronization hook for race tests.
- Run the existing Rust tests with all features, candidate checks, Java parity and move replay, CLI round trips, new runner tests and a full route audit. Keep historical and new freeze verification separate. Rebuild checksums after updating documentation. Record skipped checks and their reasons.

### Deliverables for implementation

1. A patch against `be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92` containing Rust changes, runner, tests, example commands, README and library guide updates. Keep bulky raw evidence in a separate archive.
2. A stage log with hypotheses, commands, seeds, hardware, measured effects, rejected variants, remaining stages and decisions. Include an explicit recommendation for independent starts, the portfolio, cooperation and parallel local search.
3. Versioned manifests, source and binary hashes, trial and per-worker CSVs, verified routes, checker outputs, run order, failures and a resume ledger. Supply one command to rerun the frozen comparison and one to audit saved evidence offline.
4. A short report showing feasibility first, then paired costs, latency and memory by workload. State which eight-thread mode to use for a cold solve and for recurring dispatch. If the evidence is inconclusive, identify the limiting case and leave the default unchanged.
