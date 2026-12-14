# vrp-craft · A feasible dispatch when the fleet is nearly full

**Topic 2 · Implementation and qualification plan · 13 December 2026**

**First decision.** When ordinary construction has exhausted its restarts and time remains, does a two-pass packing fallback deliver more independently checked plans by the deadline than spending that time on more restarts?

**Recommendation.** Build the fallback as an opt-in experiment. Start with one serial dispatch on `X-n101-k25`. Compare three policies before investing in tuning. Keep one thread, the existing restart count, repair settings, warm starts and all other defaults unchanged.

**Separate decision.** On `X-n573-k30`, can an operator receive a better route before initial local search finishes? Trace that delay separately. A worker that already has a feasible plan will never enter the proposed fallback.

[Evidence](#evidence) · [Implementation](#implementation) · [Tests](#tests) · [Timing](#timing) · [Qualification](#qualification) · [Decision](#decision) · [Handoff](#handoff) · [Runnable probe](#probe)

## Evidence

I checked [GitHub HEAD at 460133c3372be0bff201eb8b879ff6ca51d6523b](https://github.com/dietmarwo/vrp-craft/tree/460133c3372be0bff201eb8b879ff6ca51d6523b). It matches the revision in the travel plan. I ran its Python example unchanged under Python 3.12.16, then ran a second implementation with the distance and retry conventions proposed below. Both used the checksummed [public manifest](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/benchmarks/public/manifest.csv) and the repository's independent Python route checker with a separate maximum fleet check.

| Untimed Python result | Travel prototype | Proposed Rust ordering simulated in Python |
|---|---:|---:|
| First pass | 97/100 | 97/100 |
| Recovered on one retry | 3/3 | 3/3 |
| Median initial gap to best known | 47.0483% | 47.6619% |
| X-n101-k25 | 37,747 | 37,747 |
| X-n469-k138, retry | 249,486 | 253,996 |
| X-n586-k159, retry | 208,471 | 210,051 |
| X-n819-k171, retry | 187,031 | 189,252 |

**Why two columns matter.** The original sorts by raw Euclidean distance and retries with Python's `Random(0)`. The second sorts by the model's rounded distance, breaks ties by external ID and retries with a separate SplitMix64 stream derived from seed 31001. This supports explicit matrices and on-demand distances through the existing Rust interface. The same three cases needed a retry. Use the right column as the developer fixture for those conventions. Require neither identical costs across conventions nor a Python RNG reimplementation.

For `X-n101-k25`, demand is 5,147 against 25 × 206 = 5,150. The loads were 23 × 206, 204 and 205. I also checked the plan with the operational checker under both fleet rules. The 37,747 start is **36.81% above** the 27,591 reference. It gives local search something to improve. All 100 X instances are development data. No fresh native timing, release claim or optimality result follows from these probes.

The [recorded native recheck](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/evidence/open-source-comparison/recheck.md) used source `b5b5db4` with `repair-candidate`. Serial EN exhausted eight **additional** restarts for all three seeds in 6–168 ms at five seconds. Eight workers found plans for two seeds at 990 ms. Re-establish these observations on the current build before interpreting differences. The [earlier comparison](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/evidence/open-source-comparison/README.md) describes the external timing protocol and its limits.

## Implementation

### Stage 0 · Establish the cheap alternative first

Run from a clean vrp-craft checkout. Record the actual commit, compiler, build flags, binary SHA-256, CPU affinity and workload hashes. If HEAD moved, diff the files below against the pinned revision and keep the two baselines distinct.

```bash
git rev-parse HEAD
rustc -Vv
cargo test --locked
cargo test --locked --features repair-candidate
cargo build --release --locked --features repair-candidate --bin ails-rust
solver=target/release/ails-rust
model=benchmarks/public/data/X-n101-k25.vrp
sha256sum "$solver" "$model" benchmarks/public/manifest.csv
out=$(mktemp -d)
echo "$out"
for seed in 31001 31002 31003; do
  for restarts in 8 1000000; do
    dir="$out/$seed-$restarts"
    mkdir "$dir"
    rc=0
    "$solver" solve "$model" --selector en --max-routes 25 \
      --restarts "$restarts" --seed "$seed" --time-ms 990 \
      --incumbents "$dir/events" >"$dir/routes" 2>"$dir/log" || rc=$?
    printf '%s\n' "$rc" >"$dir/exit"
    case "$rc" in
      0) "$solver" check "$model" "$dir/routes" --max-routes 25 || exit 1 ;;
      3) echo "No plan for $dir" ;;
      *) cat "$dir/log" >&2; exit 1 ;;
    esac
  done
done
```

This is a smoke test. Repeat at 4,990 ms and with `--threads 8 --strategy independent` in fresh directories. A high restart ceiling lets the ordinary algorithm try until success or timeout. Use it only with a time limit. Log the actual count and flag any cap hit. As a cheap diagnostic, also export the probe plan in `AILS-ROUTES 1 external-ids` format and pass it with `--previous` to estimate improvement potential. This gives the solver a free start, so exclude it from scored comparisons.

**Exit check.** Identify the last completed phase for every miss. If setup or an interrupted repair consumes the deadline, the fallback has no opportunity on that trial. Keep these rows in overall coverage.

### Stage 1 · Add a bounded constructor

Create a private `src/dispatch/packing.rs` module with a stop callback, explicit work limits, per-attempt counters and a result that distinguishes success, packing failure, resource limit and interruption. Keep packing independent of the search engine. Use a test-only entry point to force it even when normal construction succeeds.

1. Run existing validation and the current elementary infeasibility checks first. Work on dense internal customer indices. Index zero is the depot. Use stable external IDs for tie breaks and exported routes. Never allocate by external ID.
2. Set the route limit to `min(K, customer_count)` after the existing exact-fleet checks. Defer zero-demand customers. For each route, pick the heaviest remaining positive demand, breaking ties by smallest external ID. On pass two discard the entire first packing and draw an anchor from the ID-sorted remainder for each route.
3. Use a new `ConstructionRng(worker_seed ^ 0x5041434B5F445031)` for pass two only. Each selection takes `next() % remaining_count`. Keep the ordinary restart RNG, Java-style search RNG, worker seeds and selector state untouched. Serial uses the master seed. The appendix defines exact replay.
4. Sort other candidates by `(Instance::dist(anchor, j), external_id(j))` using a total order. Inspect the full remaining set within the limits. A nearest-neighbor cutoff can exclude the only fitting demand. Cache keys for that one anchor.
5. Fill the remaining room by 0/1 subset sum. Keep a vector of reachable sums in first-discovery order, beginning with zero. For each customer scan only the vector's original length. For a new sum store its predecessor and customer once, then append it. Skip an addition when demand exceeds remaining room. Stop when the room is filled exactly or the candidates end. Backtrack from the largest sum and reverse the chain before appending it after the anchor.
6. Remove only the selected customers. If remaining demand exceeds the combined capacity of remaining vehicles, abandon **this pass**. A different earlier choice could succeed. A pass that runs out of routes with customers left is also a miss.
7. Assign deferred zero-demand stops to empty required routes first, then use cheapest insertion with deterministic ties. For an all-zero nonempty day start at least one route. If `Exactly(K)` still has too few routes, split customers from routes of length ≥2 into singletons until K are nonempty. Prefer the smallest cost increase, then stable ID. With nonnegative demands, splitting a feasible route preserves capacity. `AtMost(K)` may leave vehicles idle. Keep the existing empty-instance contract.
8. Rebuild via `Solution::from_routes`, mark dirty as for cold construction, and use the normal checked publication path. Never send a partially packed candidate to a callback.

**Initial resource limits to test.** These are proposed settings. Freeze them after the development sweep.

| Limit per worker | Initial value | Enforcement |
|---|---:|---|
| Packing passes | 2 | One deterministic pass and at most one retry after a packing miss |
| Dense DP states including zero | 65,536 | Reduce by the GCD of positive demands, floor the residual capacity in scaled units, clamp to remaining demand, then check the state count before allocation |
| Extra scratch storage | 8 MiB | Account for predecessor arrays, reachable sums, ordering keys, masks and temporary routes. Use checked byte arithmetic and fallible reservation. Eight workers may use 64 MiB extra |
| DP transitions | 2,000,000 | Count every state inspected, including overshoots, across both passes |
| Other work | 4,000,000 operations | Count anchor scans, distance keys, comparisons, insertions, splits and reconstruction. Bound resets with touched lists |
| Poll interval | At most 256 work units | Also poll before allocation, between routes, on reconstruction and around checking. Use bounded sorted chunks and a cancellable merge if sorting could block |

The largest DP scan count in the appendix was 588,017 on `X-n895-k37`. That supports a first limit for development. It says nothing about elapsed time on new instances. For large co-prime demands, skip the DP cleanly if the scaled state bound fails. Avoid truncation, lossy bucketing and unchecked `i64` to `usize` conversion. Count allocation failures separately. Stop the fallback on resource exhaustion. Never retry cancellation. For fixed-iteration tests, enforce the same work and storage caps without adding a wall-clock cutoff. For timed solves, the existing absolute deadline remains decisive even if work limits have plenty of headroom.

### Stage 2 · Integrate without changing normal dispatch

| Location | Change and invariant |
|---|---|
| [src/dispatch.rs](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/src/dispatch.rs) | Preserve warm projection, repair, `prepare_cold` and attempts 0 through `max_restarts`. Distinguish a fully exhausted series of stalls from interruption. Try packing only after exhaustion with no retained feasible plan and a live budget. |
| [src/parallel.rs](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/src/parallel.rs) | In worker initialization, preserve retained warm solutions, check failures and cancellation. Apply the same rule per eligible worker after ordinary cold starts. Use `WorkerIncumbents::check`, existing mailboxes and the shared deadline. No barrier or ninth search worker. |
| [src/engine.rs](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/src/engine.rs) | Publish the checked start at iteration zero through the existing caller. Hand the solution to normal improvement with the original stop callback. Preserve the start if search stops before improving it. |
| `src/main.rs`, `src/parallel_cli.rs` | Propose `--packing-fallback` for fixed fleets. Reject misplaced or duplicate flags. Record the packing source separately from ordinary restart counts. Keep existing route output unchanged. |
| Rust and Python APIs | Use additive Rust entry points or option wrappers. Existing callers construct `DispatchConfig` and `ParallelOptions` with struct literals. Avoid adding mandatory fields or public enum variants. After CLI qualification, expose a keyword-only Python option defaulting to false and test parity. |

For the first comparison use independent workers. Duplicate first passes are acceptable as a measured cost of this simple policy. Record how many workers repeat the same start. Preserve the ordinary counter at eight when fallback runs after eight restarts and record packing attempts separately. Test a single designated packing worker only if duplication matters. Keep the other strategies unchanged until explicitly covered, and reject unsupported option combinations clearly. Do not place the fallback inside `cold_from` where the research path can cache attempt zero alone.

A failed independent check is an implementation error. Preserve the current error path. A normal packing miss returns `NoFeasibleFound` if no plan exists. Only existing elementary proofs may produce `ProvenInfeasible`. Keep `WarmStartStatus` truthful when a bad previous plan is rejected and packing later succeeds.

## Tests

### Stage 3 · Prove the boundaries before measuring speed

| Test | Expected result |
|---|---|
| Existing restart fixture in `tests/dispatch.rs`, capacity 10, demands 1,2,2,2,3,5,6,9 and K=3 | With four restarts the original success at restart 3 remains unchanged. With zero restarts verify that packing is eligible only after attempt zero stalls. |
| Forced constructor on all 100 X cases | Reproduce first-pass misses, check every success and compare the four listed costs with the appendix. Also force exact fleets. Investigate every difference in ordering or reconstruction. |
| K=2, capacity 10, demands 6,6,6 | Total demand fits but no packing exists. No feasible event, no new proof. Test separately with one demand 11, aggregate demand 21 and K greater than customer count under exact mode. |
| K=3, capacity 10, demands 4,3,2 and variants with zero-demand stops | With a maximum of three, one vehicle suffices. Exact requires three nonempty routes. Cover all-zero, singleton, empty and K=0 input contracts. |
| Repeated demands, tied distances, sparse IDs, nonstandard depot, matrix and coordinate models | No customer reuse within one DP pass. Check first-discovery tie order and stable ID round trips. Test dense and on-demand storage. |
| Valid prior, changed prior, duplicate, depot in route, departed or new customer | Preserve accepted and repaired warm plans. Respect existing rejection and projection behavior. Corrupt a candidate after reconstruction and verify checker failure before publication. |
| Near-`i64` capacity, GCD-friendly scaling, co-prime values, forced tiny caps | No overflow, panic or uncontrolled allocation. Verify counters, cancellation and exact load reconstruction. |
| Deterministic interrupt at each phase | Inject stops during ordering, DP, backtracking, splitting, validation and immediately before publication. No partial or late plan. Keep the last timely checked incumbent. |
| One and eight workers, fallback disabled and enabled | Compare fixed-work seed streams, route hashes, first checked plans, objectives and restart counts against the pinned build. For parallel runs compare workers and final tie breaks, allowing callback order to vary. |

Add an exhaustive tiny bin-packing oracle with symmetry pruning for up to ten customers. A returned packing must always validate. A missed feasible packing is a measured heuristic miss. Check DP fill against exhaustive subsets for each small anchor. Test cancellation by work count independently of noisy wall-clock tests.

Run `cargo fmt --check`, `cargo test --locked`, `cargo test --locked --features repair-candidate` and the existing parallel, repair and replay suites applicable to changed paths. Verify the original example and bindings still build. Keep heavy all-X tests in a reproducible release-mode runner.

**Exit check.** Zero invalid published plans, false proofs, unexpected default changes or broken cancellation tests. Review a small patch here before the timing experiment.

## Timing

### Stage 4 · Find where X-n573-k30 loses its first improvement

The same 77,915 starting cost appeared on both hosts. One recorded only that plan by one second. On the other, initial local search finished in about 330–620 ms and the serial final costs were 51,273–51,851. The hosts, compiler versions and available CPU resources differed. Exclude this disputed result from solver rankings.

I verified that `improve_dispatch_impl` considers the initial local-search result only after `local.completed` and another stop check. [local_search_until](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/src/improvement.rs) runs intra-route work followed by inter-route search. The CLI's `write_routes` already flushes each complete record. Instrument the time between finding a better state and delivering it.

1. **Trace first.** With packing disabled, use `--max-routes 30`, EN, seeds 31001–31003 and eight restarts. Repeat each 1 s and 5 s block three times at one and eight threads on a single host. Add 100, 250 and 500 ms diagnostic cutoffs to expose partial progress. Pin compiler and binary before comparing hosts. If testing Rust 1.90 versus 1.97, build both on the same host and change only that factor.
2. **Record phases.** Capture launch, model and KNN setup, construction, first internal check, first external verification, end of intra-route work, first committed inter-route improvement, end of initial local search, first improved verified route and completed iterations. Include CPU time, scheduler throttling, worker ID, move counts, checker time and mailbox coalescing. Use the existing parallel profile where possible. Measure trace overhead with traces disabled.
3. **Test one change at a time.** P0 is current publication. P1 additionally offers a snapshot after the complete initial intra-route sweep. P2 also offers one after the first improving inter-route move and once per 16 further committed moves. Take inter-route snapshots only after both affected routes have finished their intra-route updates. If the sweep alone dominates, separately test every fourth completed route. Never observe a half-applied move or run this callback during repair.
4. **Preserve search behavior.** Snapshot only a strictly cheaper complete plan. Normalize empty routes on a copy for maximum fleets, reject empty slots for exact fleets and use the existing checked publication path. Keep stop checks before and after validation. Leave active route IDs, move ranking, dirty flags, acceptance state, random draws and reference replay untouched. Cover the case where a check starts on time and completes late.
5. **Decide independently.** Compare time to first checked improvement, fraction ending with the initial cost, paired final costs, work completed, check overhead and late events. Require identical completed fixed-work results, no lost timely plans and reproducible earlier improvements at the relevant cutoff. If gains occur only on artificial cutoffs, retain the trace and defer changing publication. Repeat on the 250-customer cases behind trials 1177 and 1279 if the archived inputs can be matched by hash.

Keep P0 fixed for the primary packing comparison. If both changes qualify, use a second 2×2 experiment with fallback off/on and P0/winning publication policy on fresh cases. Report any interaction.

## Qualification

### Stage 5 · Compare under one clock

Use a small dedicated runner under `benchmarks/packing/`. Reuse the [parallel campaign](https://github.com/dietmarwo/vrp-craft/tree/460133c3372be0bff201eb8b879ff6ca51d6523b/benchmarks/parallel8) scheduling, resource checks and resumable journal, plus [operational/problem.py](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/benchmarks/operational/problem.py) for independent scoring. The existing parallel runner reserves 4 ms and defines other arms. Set this experiment's reserve explicitly to 10 ms to match the December comparison. Leave archived protocols untouched.

| Arm | Ordinary restarts | After exhaustion |
|---|---:|---|
| A · Unchanged | 8 | Return existing status |
| B · More restarts | 1,000,000 ceiling, timed only | Continue ordinary attempts to success or cutoff, recording actual attempts |
| C · Packing | 8 | At most two packing passes, followed by normal improvement on success |

For the scored campaign, use the same candidate binary with features and instrumentation fixed for all three arms. Before scoring, compare A with the unmodified base at fixed work. Every arm uses EN, matching fleet policy, immutable inputs, prior routes, seed, thread count and deadline. A and C have the same ordinary prefix. B uses the same construction stream and can stop as soon as it succeeds. Do not call `cold_from(..., 9)` to extend the stream because it initializes its RNG again.

For example, C adds `--packing-fallback` to the Stage 0 eight-restart command once implemented. Measure a first route and a final route separately. Do not infer dispatch coverage from the process exit code or the solver’s internal timestamp.

**Small development matrix.** Begin with the four cases in the evidence table, three seeds and both deadlines and thread settings. That gives 144 trials across A/B/C. Run all 100 X cases separately through the forced constructor. Add unchanged and perturbed historical examples from the existing recurring dispatch suite. Keep the timed cases distinct from forced-constructor results. Check whether C had any opportunity to run and how much time was left.

**Clock and scoring contract**

- Start a monotonic parent timer immediately before launching the child. Give it 990 or 4,990 ms internally. Count process launch, model reading, setup, construction, repair, packing, search, streaming and external checking against 1,000 or 5,000 ms. Never restart the budget.
- Poll all arms identically, approximately every millisecond. Timestamp complete events on receipt and after independent checking. Only an externally verified event completed strictly before cutoff qualifies. Recompute depot legs, coverage, no duplicates, capacity, nonempty fleet count and cost. Preserve the cheapest timely plan even if the child subsequently times out. Record normal-exit availability as a second endpoint.
- Keep incomplete, late, invalid and checker-timeout records separate. A 100 ms cleanup window may collect diagnostics only. Audit all complete events offline and replay exported routes with the Rust checker. Fail qualification on invalid output, including any discovered only during replay.
- Run one trial at a time. Pin one or eight physical solver cores and put the observer on another core. Use native `--threads 8 --strategy independent` for eight. Omit `--threads` for serial. Randomize A/B/C within each paired block with a saved schedule. Preserve unsuccessful runs, CPU quotas, peak RSS and exact commands. Use unique output paths on resume.
- Log each attempt's reason for stopping, restarts, pass, anchor seed, transitions, peak scratch usage, time left at entry, candidate cost, first checked cost, first improvement, last timely cost, worker and route hash. Separate worker-local checks from global publication and external verification. Keep tracing optional and consistent between arms.

### Stage 6 · Freeze first, then generate the January holdout

Freeze candidate and baseline commits, binaries, feature flags, generator, parameter grid, solver seeds, analysis code and decision rules. Generate a **new** master seed after the freeze, record it once, and archive hashes before solving. Never select instances by which solver fails. Follow the repository's [dispatch contract](https://github.com/dietmarwo/vrp-craft/blob/460133c3372be0bff201eb8b879ff6ca51d6523b/benchmarks/dispatch-contract.md). This is a proposed synthetic design pending actual operator data.

| Input group | Construction | Profiles before solver seeds |
|---|---|---:|
| Tight | 3 sizes × 2 geometries × 2 slack bands × 4 independent draws = 48 days, each cold under both fleet rules | 96 |
| Loose | 12 independent new days with 15–25% spare capacity, each cold under both rules | 24 |
| Recurring | For 12 of the tight days also provide a verified prior-day route file, both fleet rules | 24 |
| Impossible | Two elementary proof cases and two packing-only contradictions, both fleet rules | 8 |
| **Total** | **152 profiles** | **152** |

**Generate a feasible witness.** Use (customers, vehicles) of (100, 25), (250, 50), (500, 75), with capacities 206 and 1,000 balanced across draws. Use dispersed and clustered coordinates. Draw integer fleet slack in 0–0.1% and 0.5–2% bands with integer endpoints rounded inward. Allocate slack across K vehicles, keeping positive target loads. Allocate each vehicle at least one stop and split its load into positive integer pieces by random cut points. Include both skewed and balanced demand compositions. Randomize customer IDs and input order independently of packing. Keep witness routes separate from solver inputs. Check both fleet rules independently before freezing the manifest.

For the 12 warm cases choose one draw per size, geometry and tightness combination before running any arm. Build prior-day files using stable IDs with four unchanged, four demand-change and four customer-replacement histories. Ensure every prior is feasible on its own day. Never pass a hidden current-day witness as a warm start. Group warm and cold observations of the same day in analysis. For impossible cases, use an oversized demand, aggregate overload, and two K+1 heavy-item constructions with each heavy demand above half capacity but total demand within K vehicles. Ensure at least K customers so exact occupancy is not the cause.

**Proposed run budget.** Use fresh solver seeds 61001–61003. The full matrix is 152 × 3 seeds × 2 deadlines × 2 thread counts × 3 arms = **5,472 trials**. Nominal solver time at full deadlines is **4 h 33 min 36 s** sequentially, before overhead and early exits. This excludes the separate publication study. Run on one verified machine first. Keep all arms for each block on that machine. If spreading blocks across hosts later, balance and report host effects.

## Decision

### Stage 7 · Decide separately for serial and eight workers

The proposed primary comparison is **C versus B on the 48 tight, cold, at-most-K days at one second, serial**. Five seconds, exact-K, warm starts, loose cases and eight workers each get separate tables. Steffen's actual cutoff and fleet policy can replace this primary choice before freezing. Confirm the smallest worthwhile saving and the typical changes from yesterday before making any operational recommendation.

For each stratum show the denominator, timely checked plans, both, C-only, comparator-only and neither. Show C versus A as well as C versus B. Count missed feasible days even if all arms fail. Analyze impossible controls separately. Report time to first verified plan with failures censored at the deadline, plus median and p95 among successes. Report first and final cost, paired wins/ties/losses and worst regression on common successes. Use paired percentage saving `100 × (comparator − C) / comparator` for positive costs and absolute differences for zero costs. Show the same three-arm intersection as a sensitivity check.

Average paired coverage differences over seeds within each day. Bootstrap whole independent days with all associated seeds and profiles together, 10,000 resamples with a recorded analysis seed, and report a 95% interval. Also list every lost case and all rescues. Treat rare or zero discordances as limited evidence. Do not count seed replicas as independent problems.

| Observation | Decision |
|---|---|
| Invalid plan, false proof, default drift, resource escape, or publication after cancellation | Block the patch and reduce the failure to a regression test. |
| C loses an A or B timely success | Flag the exact pair. Reproduce with randomized ordering and retained raw evidence. Withhold qualification for the affected configuration. |
| C beats A but ties or loses to B in coverage | Prefer ordinary restarts for that setting. Report any timing advantage separately. Do not infer a packing benefit from the A comparison alone. |
| C preserves all successes, has strictly higher primary coverage than B, and the paired 95% interval excludes zero | Retain the opt-in fallback for the supported setting if quality and resource checks also pass. Require separate evidence for eight workers. |
| No eligible misses, very few rescues or an interval spanning zero | Mark the result inconclusive. Collect an independent, predeclared batch if warranted. Keep defaults unchanged. |

**Proposed quality guardrail.** Flag a mean cost increase above 1% on common successes or any single increase above 5% against either control. Investigate before retaining C. Show costs on newly rescued cases separately against a known feasible witness or a documented reference. Witness cost is not an optimum. These thresholds are engineering review triggers, pending operator input.

If the fallback rescues days but leaves expensive routes, test cheapest insertion or route-local 2-opt **after** publishing the first checked packing, charging all work to the same deadline. If two passes often miss while B succeeds, test resuming the original restart RNG after the DP attempt. Treat each as a new arm, never tune it on the frozen holdout, and requalify on fresh data.

## Handoff

**December, phone review.** Request the baseline table and serial patch first, then the independent-worker tests. Review a separate timing patch for X-n573. Keep external solver rankings, selector evolution, Gurobi licensing and broad parameter tuning outside these decisions.

**January, first machine session.** Run the 144-trial development comparison, verify replay, freeze once, then run the fresh cohort. Review one screen giving the decision, A/B/C coverage, C-only and lost cases, first-plan latency, paired final cost and the worst regression. Retain the following with the implementation.

- A patch ZIP against the recorded Git base, with the fallback and timing changes separable and a clean apply check.
- An implementation log with commands, test totals, compiler and hardware, failed attempts, regressions, limits and remaining work.
- A replayable evidence archive containing input hashes, witnesses isolated from solver inputs, schedule, raw events, trial rows, checker output and analysis scripts. Include a one-command replay and a list of unrun cells.

**Prompt for the first coding session**

> Read this plan and inspect vrp-craft at the pinned revision. Recheck HEAD. Run Stage 0, implement Stages 1–3 behind the proposed opt-in flag, and exercise the development matrix where hardware permits. Preserve default behavior and all existing RNG streams. Use the appendix as a constructor-level reference. Compare ordinary restarts fairly. Return a tested patch ZIP, log Markdown, and one-screen summary with a link to every lost case. Keep the publication experiment in a separate change. Do not generate the January holdout during development.

## Probe

This is the rounded-order Python check run for this plan. It covers the positive-demand public X data with depot ID 1. The simple dictionary and copied paths make it easy to audit. The bounded Rust implementation must use predecessor arrays, cancellation and the general input rules above.

Save the following as `probe_native_order.py` at the pinned repository root. Run `PYTHONPATH=benchmarks/public:benchmarks/operational python3 probe_native_order.py`. Expect the four costs in the right-hand column, the three retry names, 100 successes, median gap 47.661925% and maximum scan count 588,017.

```python
"""Run from vrp-craft with PYTHONPATH=benchmarks/public:benchmarks/operational."""
import csv, math, statistics
from collections import Counter
from bench import HERE, read_instance, verify_routes
from problem import load

MASK = (1 << 64) - 1
TAG = 0x5041434B5F445031  # PACK_DP1

def draws(seed):
    x = seed ^ TAG
    while True:
        x = (x + 0x9E3779B97F4A7C15) & MASK
        z = ((x ^ (x >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        yield z ^ (z >> 31)

def construct(xy, d, cap, k, seed=None):
    left = set(d) - {1}
    routes, scans = [], 0
    gen = draws(seed) if seed is not None else None
    while left and len(routes) < k:
        a = (min(left, key=lambda i: (-d[i], i)) if gen is None
             else sorted(left)[next(gen) % len(left)])
        left.remove(a)
        room = cap - d[a]
        dp = {0: []}
        for j in sorted(left, key=lambda j: (dist(xy, a, j), j)):
            if room in dp:
                break
            scans += len(dp)
            for t in list(dp):
                u = t + d[j]
                if u <= room and u not in dp:
                    dp[u] = dp[t] + [j]
        route = [a] + dp[max(dp)]
        left.difference_update(route)
        routes.append(route)
    return (None if left else routes), scans

def dist(xy, a, b):
    return int(math.dist(xy[a], xy[b]) + 0.5)

gaps, misses, work = [], [], []
for row in csv.DictReader((HERE / "manifest.csv").open()):
    if row["set"] != "X":
        continue
    xy, d = read_instance(row)
    name, cap = row["instance"], int(row["capacity"])
    k = int(name.split("-k")[1])
    r, scans = construct(xy, d, cap, k)
    if r is None:
        misses.append(name)
        r, extra = construct(xy, d, cap, k, 31001)
        scans += extra
    assert r and len(r) <= k, name
    cost = sum(dist(xy, a, b) for route in r
               for a, b in zip([1]+route, route+[1]))
    verify_routes(xy, d, cap, r, cost)
    if name in misses or name == "X-n101-k25":
        p = load(HERE / row["file"], k, True)
        assert p.check(p.internal(r)) == cost
        print(name, len(r), cost, scans)
    if name == "X-n101-k25":
        print(Counter(sum(d[j] for j in route) for route in r))
    gaps.append(100 * (cost / float(row["bks"]) - 1))
    work.append((scans, name))
print(misses, len(gaps), statistics.median(gaps), max(work))
```
