# AILS-AHD in native Rust

**Implementation and benchmark plan · 11 December 2026**

Build a native solver for the capacitated vehicle routing problem (CVRP) and measure whether an agent can improve its executable routing logic for an operator who repeatedly dispatches the same fleet under similar demand patterns. The first useful release runs the published seed, PFD, DDD and EN on one validated engine, with a hard vehicle limit and no model calls during dispatch. A second release adds offline automatic heuristic design (AHD). A claim about Steffen’s operation requires a final, untouched set of his dispatch days.

## 1. Reference and scope

| Reference | What to implement or measure |
|---|---|
| Xie et al., arXiv:2602.23092v2, §§3–4, appendices A–D | AILS-AHD method, training protocol, seed in Fig. 8, PFD in Figs. 10–11, DDD in Figs. 12–13, EN in Fig. 14. Use the listings to settle behavioral questions and the tables as published quality comparisons. |
| Máximo et al., Java AILS-II, inspected commit `e631331c76f001e652af9895e27f0fd8da8698c0` | Executable baseline for route construction, perturbation, moves, feasibility repair and diversity control. Preserve the pristine checkout and record any instrumentation or AHD integration as a separate patch. |
| Java AILS-II plus the paper’s listings | Build a **reconstructed Java AHD reference**. The baseline uses `Solution.Node` and separate perturbation classes. The listings use `newNode[]` and `NodeSelector.nodes_seq`. Trace the adapter and identify its assumptions. An original author release, if obtained, should be separately pinned and compared. |
| Steffen’s dispatch data | Confirm depot, fleet size, capacities, availability, distance or travel-time matrix, cost unit, deadline and optional previous routes. Start with one depot and homogeneous capacity. Record any time windows, service restrictions, heterogeneous vehicles or asymmetric travel explicitly. Qualify those features before using such days in a business comparison. |

The paper source inspected for this plan has SHA-256 `c0a0968a8decc4c4fa237d0ccfdeb02b571a3cf5b08c3d2c4752b9e6fca72fc3`. Preserve the source revision, Java license and notices, dataset hashes, JDK and Rust toolchain in the reproduction manifest. Use an independent implementation from the published algorithm where rights to redistribute an appendix transcription have not been established.

[Paper v2](https://arxiv.org/pdf/2602.23092v2) · [Pinned Java source](https://github.com/vinymax10/AILS-CVRP/tree/e631331c76f001e652af9895e27f0fd8da8698c0) · [AILS-II paper](https://doi.org/10.1287/ijoc.2023.0106) · [CVRPLIB](https://galgos.inf.puc-rio.br/cvrplib/)

## 2. Code layout and public contracts

Use a standalone Cargo workspace. Keep the route engine independently callable from Rust. Integrate with the fcmaes ecosystem through ordinary evaluators and commands after the core is qualified.

| Component | Deliverable |
|---|---|
| `ails-core` | Instance and solution types, distance access, neighbor lists, route mutations, selector implementations, construction, repair, local search and AILS control. Provide a seeded solve function, iteration or deadline budgets, a warm-start input and an incumbent callback. |
| `ails-cli` | `solve`, `check` and `replay`. Consume CVRPLIB files or a versioned dispatch schema. Write routes using external customer IDs, objective, used vehicles, status, times and work counters. |
| `validation/java` | Reproducible build for pristine Java, seeded trace adapter and reconstructed selectors. Export fixtures in a language-neutral format for offline Rust tests. |
| `ails-design` | Optional Rust campaign driver for model proposals, compilation, evaluation and population updates. Persist source, parameters, ancestry, scores and campaign progress after each candidate. |
| `benchmarks` | Frozen manifests, instance generators, adapters, result schema, paired analyses and a replay command. Use experiment-craft for parallel campaigns and optionally fcmaes-core for numerical tuning. |

Model the depot and customers with explicit IDs. Represent mutable routes with indexed predecessor/successor arrays and a separate sentinel per route. Maintain route membership, loads, costs and the metadata consumed by moves. Expose a read-only route view to the selector and give it a temporary eligibility mask, ordered output buffer and explicit random stream. The engine owns unlinking and reinsertion. Keep a test-only raw adapter that exposes exactly the mask writes in the listings so selection and physical removal can be compared separately.

Implement an independent checker directly over the serialized input and route lists. Rebuild every depot-to-depot arc, sum demand and cost, count nonempty routes and check every mandatory customer appears exactly once. It must not import the move evaluator or trust the solver’s aggregate fields. Use exact integer comparisons for integer dispatch costs and a declared absolute/relative tolerance only for floating cost modes. Reject nonfinite or negative inputs outside the supported cost model.

## 3. Staged implementation

Stages 0–4 deliver the first usable solver. Stage 5 measures it on public benchmarks. Stage 6 adds new heuristic design. Stage 7 evaluates specialization for Steffen. Freeze the operational split and decision rules in Stage 0, before any tuning. At each stage record its commit, passed gates, first unresolved discrepancy, remaining stages and whether the next experiment still answers the question.

### Stage 0 · Establish two executable references and a benchmark contract

1. Build the pinned Java source, run one small bundled instance and save instance hash, route cost, route list and configuration. Inventory random sites, ordering/tie behavior, floating types, objective rounding, KNN conventions and stopping conditions. Patch each active RNG owner with a named seed or supplied draw stream. Preserve an uninstrumented binary for performance.
2. Transcribe the four selectors against a minimal Java fixture adapter. Supply the published depot at index 0, the customer ID mapping, per-route depot links, distances, demands, KNN order and fresh eligibility mask. Inspect the baseline’s use of `solution[id-1]` and filtering of depot entries. Record which KNN rows include self or depot and how the adapter supplies the paper’s feature view.
3. Inventory the operational data contract with Steffen. Treat “fixed fleet” as **at most K nonempty routes** unless all K vehicles must actually be dispatched. Give exactly-K its own profile, with nonempty routes required. Record dates and template families for the train, selection and held-out partitions. Use synthetic profiles until real inputs are available.
4. Commit a source-to-Rust mapping and discrepancy ledger. Label each item as upstream-observed, appendix-observed, reconstructed, or production adaptation. A reliable Java AILS-II result and a reconstructed AHD result answer different questions.

**Gate:** Rebuild both Java artifacts from a clean checkout. Replay one selector and one AILS-II iteration from saved inputs with matching outputs on two runs. Publish the fleet/objective contract and split policy before performance work.

### Stage 1 · Instance representation, distances and checker

Implement the formats and edge-weight conventions actually used by the frozen manifest. Keep stable mappings between external IDs, internal IDs and route sentinels. Match the baseline’s tie order for KNN and its configured precision. The Java rounded Euclidean path narrows to a signed short. Add a distance that exceeds 32,767 to expose this behavior. Reject or separately label out-of-range parity fixtures and use checked wide cost arithmetic for dispatch. Preserve explicit matrix values and units. For asymmetric road costs, enable only move formulas tested for directed arcs, including internal arc reversals, or keep those workloads outside the qualified profile.

Add tests for empty routes, one customer, zero demand, duplicate coordinates, equal distances, multiple trips erroneously attributed to one vehicle, over-capacity routes, duplicates, omissions and inconsistent objective claims. For tiny cases, enumerate feasible customer orders and route cuts to compute the optimum or prove infeasibility independently.

**Gate:** Java and Rust agree on every distance and ordered KNN row in the supported reference fixtures. The checker accepts known routes, rejects deliberately corrupted outputs, and agrees with exhaustive enumeration on tiny fixed-fleet cases.

### Stage 2 · Port AILS-II before inserting AHD

| Java area | Rust work and tests |
|---|---|
| `SearchMethod/ConstructSolution`, `Solution` | Port initialization, selection of seed customers and insertion order. Implement clone/restore of current, reference and best solutions. Check the first feasible incumbent and zero-iteration output. |
| `Perturbation/{Concentric,Sequential,Perturbation}` | Port both baseline removals, insertion ordering, nearest and best insertion and their tie rules. Record the customer sequence before and after the baseline’s ordering step. |
| `Evaluators`, `Improvement` | Implement intra-route shift, swap and 2-opt, inter-route shift, Swap* and 2-opt*, and the feasibility phase. Match candidate restrictions, evaluation order, incremental updates and stopping at local optimality. For Swap*, test both customers’ reinsertion positions after removal. |
| `DiversityControl`, `Auxiliary/Distance`, `SearchMethod/AILSII` | Port edge-set distance, per-operator destruction intensity, reference distance and acceptance threshold. Reproduce clipping, update cadence, strict comparisons and the order of incumbent update, distance update and acceptance. Use iteration budgets for trace parity. Record elapsed-time updates separately. |

Compare every move delta with a full recomputation from the modified routes. Cover adjacent nodes, route ends, singleton/empty routes, route elimination, equal-delta ties and asymmetric cases if supported. Check membership links in both directions after each move on small fixtures. Preserve pre-iteration feasible incumbents across failed repairs.

**Gate:** Replay construction, perturbation, repair, local search and acceptance in both languages on deterministic fixtures. Require exact agreement on discrete decisions and integer objectives. For reference floating paths, log the first divergent comparison and its operands. Close or bound each discrepancy before publishing parity claims.

### Stage 3 · Port the published seed and all three evolved selectors

Implement the listings literally in reference mode first. Supply the same route snapshot, ordering, eligible flags, requested count and random draws to each language. Selection order matters because reinsertion can depend on it.

| Selector | Behavior to preserve | Discriminating fixture |
|---|---|---|
| Seed, Fig. 8 | Draw once to choose a route-successor sequence or the leading entries of one random customer’s KNN row. Skip the depot on route traversal. The KNN branch copies entries directly. | Force each branch, a route wrapping past the depot, and a KNN row containing a depot entry or too few eligible entries. |
| **PFD**, Figs. 10–11 | Allocate frequencies at 0.5 per customer for each call. A float draw above 0.8 selects a successor walk. Otherwise scan a randomly chosen KNN row in rank order, accept eligible customers with the listing’s comparison against `1 / (frequency + exp(-rank))`, mark them and multiply their frequency by 0.95. Do not invent across-iteration frequency memory. | Use draws on both sides of 0.8, a rank with threshold above one, and mixed branches after a partial selection. The walk can encounter an already marked successor. Capture raw output, eligibility writes and duplicate handling. |
| **DDD**, Figs. 12–13 | Pick a random eligible anchor, expand radius from zero in increments of one. In each shell scan eligible nodes in array order. Rank admitted nodes by `demand * float(0.9^radius) / (distance + 1) + nextFloat()`, highest first. Drain the queue before the next shell. Preserve casts, draw order and Java heap behavior on tied priorities. | Put two customers at the same distance with opposite demand rankings, script jitter to reverse the ranking, and stop halfway through a shell. Include an empty shell and tied queue keys. |
| **EN**, Fig. 14 | Pick a random eligible anchor, expand radius in increments of two and scan in node-array order on each pass. Select eligible customers inside the current radius until the quota is reached. The listing’s randomness comes from the anchor. | Place multiple customers in the same shell in an order different from nearest-first. Stop partway through it. Test exact boundaries, zero distances, sparse shells and unit scaling. |

Treat repeated selections, exhausted eligibility, out-of-range KNN access and radius loops that make no progress as explicit differential fixtures. Run questionable Java cases under a work cap. Classify their outcome as sequence, invalid output, exception or work limit. Define the production contract as exactly the requested number of distinct eligible customers, or a typed failure before route mutation. Validate the quota up front. For unusable raw output, first use a documented deterministic completion or reject the perturbation and restore the reference solution. Give each adaptation a named test and count how often it changes real runs. Keep canonical heuristic names tied to their published constants.

**Gate:** For all four selectors, compare ordered IDs, mask changes and RNG consumption. Cover every branch with scripted draws and run at least 1,000 seeded small-state comparisons per selector as a proposed CI qualification size. Require zero unexplained mismatches on valid inputs and separate expected reference anomalies. Integrate each selector with recreation and check completed routes.

### Stage 4 · Enforce the fleet limit and support previous-day routes

The pinned Java `Instance` derives a minimum route count from total load and gives the search extra route slots. `FeasibilityPhase.makeFeasible` logic in that class’s repair path can open another route when progress stalls. Audit every route creation and deletion. Implement a shared fleet policy for construction, repair, moves, warm starts, incumbent acceptance and output.

1. For the at-most-K profile, expose K vehicle slots and charge distance only for used routes, unless the operator specifies other costs. For exactly-K, preserve or restore K nonempty routes before accepting an incumbent. Include a case where at-most-K and exactly-K admit different solutions.
2. Check obvious infeasibility such as demand above capacity or total demand above total fleet capacity. A passing lower bound does not ensure the demands pack. For example, three customers each demanding 6 cannot fit into two capacity-10 vehicles. Use bounded repair/restarts inside the fleet. If the search budget expires without a plan, report `no_feasible_found`; reserve `proven_infeasible` for a checkable proof.
3. Load yesterday’s plan using stable customer IDs. For changed days, drop missing customers, mark new customers unassigned, recompute current loads/costs and repair within the current fleet and time budget. Freeze the common projected starting routes supplied to competitors. Record whether each adapter accepted, repaired or rejected the start.
4. Emit the checked incumbent immediately when available. Budget exhaustion during repair returns the last validated feasible incumbent. Report setup, first checked feasibility, search and end-to-end time separately.

**Gate:** Every accepted incumbent passes the independent fleet checker. Test saturation, failed repair, restart, route deletion, a vehicle that can stay idle, identical successive days, changed loads, new stops and a deadline during repair. Release the static-solver milestone after all four selectors run through this path.

### Stage 5 · Qualify on CVRPLIB and measure Rust performance

Use three tiers: tiny enumerated cases in CI, a frozen X-set slice spanning size/capacity/geometry for routine regression, and the full 100 X instances plus ten large AGS instances for paper-scale comparison. Pin the best-known solution (BKS) table and distance convention by date. A BKS is a comparison value unless its optimality has been proved. Track the ten paper design instances separately when reporting generalization. For example, include X-n251-k28 and X-n783-k48 as design checks, and use distinct instances for independent testing.

- **Implementation parity:** Compare pristine Java AILS-II with Rust AILS-II, then Java plus each reconstructed selector with Rust plus the same selector. Fix iteration count, disable reference-target stopping and use recorded streams for trace runs. For timed trials warm the JVM in a separate run, disable tracing, report startup policy and run release-mode Rust on the same core.
- **Heuristic effect:** Run Rust seed, PFD, DDD and EN on identical configurations and seeds. Include Java AILS-II and HGS as public baselines. Compare cost at equal iteration count and equal wall time separately. Record accepted moves, repairs, iterations/s, selector time, first-feasible time, peak RSS and independently checked cost.
- **Paper-scale replication:** Section 4.3 gives 30 independent runs at 3n seconds per instance. The large-instance convergence curve uses ten runs, and the separate BKS search uses 10n seconds. Record which experiment is being reproduced, its node-count convention and hardware differences. For Table 4a retain instance-level outcomes. Its reported average gaps are 0.1061% for AILS-II and 0.0862% for EN, with worse mean costs for EN on both Flanders instances. Use these as contextual checks. Publish differences, ties and uncertainty.
- **Large-instance memory:** At 30,000 nodes, one dense f32 matrix alone needs about 3.6 GB. Profile RSS of matrix, KNN and each worker before concurrent runs. Implement on-demand distances or exact shell indices behind the distance accessor only after parity. For EN preserve array order within each shell. For DDD preserve scan order for random draws and numeric precision. A candidate-list truncation that changes a decision gets a separate variant.

**Gate:** Publish paired raw records, elapsed time, memory, feasibility, gaps and confidence intervals. Identify any missing instances or unsupported distance formats. Approve an optimization only after move/selector fixtures still pass and equal-time validation shows a benefit or a documented memory necessity.

### Stage 6 · Implement offline automatic heuristic design

1. Generate Rust candidates against the frozen selector interface. Implement the paper’s four mutations: independent new design, a new design inspired by parents, modification of one parent and parameter variation. Record prompts, model/version, parent IDs, candidate source hash, build flags, sample seed and model usage. A recorded-response replay backend should exercise the whole pipeline without model access.
2. Reproduce population size 25, ten generations and four proposal operators as the paper-scale profile (1,000 proposal calls before retries and optional judging). Include rank/fitness selection and replacement with explicit direction for minimization, deterministic tie rules and deduplication. For every underspecified setting record the interpretation. Keep integer constants and score weights exposed to optional fcmaes-core tuning.
3. Reproduce Appendix B.2’s ten-instance manifest, two seeds per instance, 3n seconds per run and mean percentage gap. The other eight design instances besides the two named above are X-n256-k16, X-n275-k28, X-n359-k29, X-n411-k19, X-n459-k26, X-n561-k42, X-n613-k62 and X-n701-k44. Run a small pilot first. Full evaluations are expensive: budget proposal calls, judging calls, compile time and solver core-hours separately.
4. Evaluate compiled candidates in bounded workers and check ordered IDs and completed routes before assigning a score. Count compile failures, invalid outputs, duplicated candidates, timeouts and crashes. Cache by candidate hash, engine revision, profile, instance and seed. Resume interruption without double-counting results.
5. Add vote-3 screening and Appendix B.3’s probabilistic early stopping as optional experiments. Record the vote, population threshold, probability and observed partial scores. Audit a sample of screened-out programs with full evaluation. Fully reevaluate finalists without screening using fresh validation seeds. Compare designs under equal total offline budget; count all discarded work.
6. Compile the chosen heuristic into the release binary, record its hash and run dispatch with model access disabled. Keep optimization-jobs and experiment-craft at the campaign boundary. Start with eight independent evaluation workers if memory allows; label parallel campaign throughput separately from single-job latency.

**Gate:** A small recorded campaign resumes deterministically and reproduces survivor IDs and scores under a fixed work budget. At least one real model-generated candidate passes compilation, selector tests and end-to-end validation. Freeze the selected program and all tuning choices before Stage 7 opens the held-out results.

### Stage 7 · Answer Steffen’s fixed-fleet question

**Primary question.** At the dispatch deadline, does changing the solver’s code yield a practically meaningful, repeatable reduction in checked route cost over both the strongest parameter-only variant and a credible Gurobi model, while preserving the operator’s required feasible-dispatch rate? A comparison with OR-Tools Routing measures the value against a specialized routing baseline. A lower cost at a deadline is a heuristic performance result. For small instances, separately report exact bounds and optimality certificates where available.

#### Workload and information available at dispatch

| Workload | Construction | What it establishes |
|---|---|---|
| Identical-day control | Repeat exactly the same stops, demands, matrix and K. Include replay of yesterday’s checked plan with minimal processing. | Whether reoptimization adds anything when reuse is sufficient. |
| Recurring dispatch days | Use chronological historical days with the same fleet and recurring demand structure. Preserve within-day spatial and demand correlations. Record what actually changes, such as quantities, requested stops or travel costs. | Whether specialization transfers to future work for this operator. |
| Synthetic recurring days | Until history is available, fix a depot, vehicle count, capacity, customer pool and recurring demand templates. Sample correlated day-level and regional changes with held-out generator seeds. Include a feasible witness for a subset of near-capacity loads. | Reproducible engineering and sensitivity tests. Label these as synthetic throughout. |
| Stress and infeasibility | Vary capacity utilization, clustered versus dispersed changes, rush orders, and sparse versus substantial changes to yesterday’s plan. Include proved-infeasible small cases. Keep these strata separate from normal-day averages. | Where repair, route-count constraints or the shared warm start cease to help. |

Split chronologically by dispatch day or week. Keep copies, perturbations and reruns of one base day in the same partition. When template transfer matters, reserve entire template families for an additional test. Fit feature scaling, operator code, parameters and baseline configurations using training/validation data only. At test time reveal yesterday’s plan only when that plan would already have been known. Keep the warm-start construction and availability identical across solvers within each arm.

#### Competitors and ablations

| Arm | Frozen configuration and purpose |
|---|---|
| Previous plan | Replay under today’s data; add a deterministic, bounded repair arm when the original is infeasible. Record both. |
| Java and static Rust | Use the baseline for language parity, then compare Rust seed, PFD, DDD and EN inside the fixed-fleet core. Include Java in a dispatch ranking only if its fleet-adapted version enforces the same contract. |
| Tuned Rust versus code-designed Rust | Compare the best published selector, that selector with fcmaes-tuned constants, and a newly designed selector with equivalent access to training and total offline resources. Optionally add a tuned version of the new code as a separate arm. Freeze one finalist per family on validation data. |
| OR-Tools Routing | Use the same matrix, depot, mandatory customers, K slots and hard capacity dimension. Choose construction and local-search settings on validation days, support warm starts and export routes for independent checking. |
| Gurobi | Use a documented CVRP MIP with binary arc choices, customer degree constraints, depot/fleet constraints, connectivity and capacity enforcement (e.g. commodity flow plus explicit connectivity for zero-demand customers). Verify model optima by enumeration on tiny cases. Supply comparable MIP starts, test sensible solver settings on validation days and archive model/configuration. Log incumbent, bound, gap and termination reason. Prefer the operator’s existing production formulation if available and report the formulation used. |
| HGS | Run as the paper’s specialist comparator on public instances. Include in operational tables only for a configuration that enforces identical fleet and cost semantics. |

For a Gurobi installation limited by license or instance size, run every supported matched case and identify uncovered sizes. Unlicensed or missing runs are unavailable comparisons. Never count them as failures by Gurobi or extrapolate a restricted-size result to the complete workload. Include offline development/tuning time and solver hours by arm. Report amortized design cost over a stated number of dispatch days.

#### Execution and decision rules

1. **Budgets.** Use Steffen’s actual deadline as the primary endpoint once supplied. Initial engineering defaults are 1, 10 and 60 seconds, one pinned core per solve and ten paired seed replicates per stochastic arm per day. Use an eight-core arm only as a separate equal-hardware deployment scenario. Make adapters enforce the same end-to-end clock, including warm-start repair and instance-specific preprocessing. Report reusable fixed-fleet preprocessing and one-time service startup separately, with cold-process and warm-service policies documented.
2. **Pairing.** Run each solver on the same day, start condition, machine class and deadline. Randomize run order in blocks. Prevent CPU oversubscription. Capture solver and dependency versions, CPU model, affinity, thread and memory limits. Use cold/warm starts as separate arms. Repeated seeds estimate solver variance; the day or template block is the independent unit for claims about dispatch.
3. **Measurements.** Report feasible-by-deadline proportion over all eligible days, checked route cost at deadline on paired feasible days, time to first feasible plan with timeouts censored, incumbent cost over time, vehicles used, peak memory and tail latency. On warm-start days also report time to first improvement over the supplied checked plan. Publish counts where only one solver succeeds or neither succeeds. A cost comparison restricted to mutually feasible days always carries those coverage counts alongside it.
4. **Preregister a meaningful win.** Before opening the hold-out, have Steffen set the smallest worthwhile saving in km, minutes or cost percent, the tolerated shortfall in feasible-dispatch rate and the primary deadline. For example, an illustrative target is a 1% cost saving with no observed loss of feasibility, subject to a predeclared confidence bound for reliability. If no business threshold is supplied, report measured effects without an adoption verdict.
5. **Analysis.** Compute per-day paired improvement as `100 × (baseline cost − candidate cost) / baseline cost` for positive costs, and absolute differences for zero-cost cases. Summarize over seeds within each day, report median and mean day effects, wins/ties/losses and 95% paired block-bootstrap intervals across days or weeks. Choose the block length, primary aggregate and minimum number of held-out days from training variability before unblinding. Use a paired interval for the feasibility-rate difference as a co-primary reliability check. Report inconclusive results when intervals are too wide.
6. **Decision.** Claim an advantage from code specialization only if it clears the preregistered cost and feasibility criteria against the parameter-only finalist on held-out days. Evaluate Gurobi and OR-Tools separately using the same rules. Report any advantage by fleet size, utilization and deadline; cite the instance coverage and actual comparator formulation. Archive failures, the model and exact binary used. An adverse outcome still answers the experiment.

**Gate:** A third party can rerun a public or synthetic dispatch example and recover its verified results from the manifest. The operational report identifies the independent day count, matched instances, cold/warm arms, hardware, tuning cost, uncertainty and unavailable comparisons. A claim about Steffen’s real dispatch performance requires his historical data, confirmed fleet semantics and deadline.

## 4. Evidence to retain and progression decisions

| Checkpoint | Evidence | If the gate fails |
|---|---|---|
| Java parity, Stages 0–2 | Pinned sources, build recipe, trace schema, RNG adapter, fixtures with independent route checks | Reduce the first mismatch to one move or one RNG draw. Distinguish an upstream artifact from an incorrect port before tuning. |
| Published AHD port, Stages 3–4 | Four selectable implementations, Java/Rust differential results, anomaly counts, fleet and warm-start tests | Repair the adapter or label the specific behavioral deviation. Re-run every selector on the same fixed-fleet fixtures. |
| Public qualification, Stage 5 | Machine-readable runs, convergence data, RSS, reproduction table and per-instance differences | Split correctness, iterations per second and quality per iteration. Profile the stage responsible and repeat the same frozen slice. |
| Offline AHD, Stage 6 | Candidate sources, lineage, budgets, deterministic campaign replay and frozen finalist binaries | Check validity, ranking, screening bias and selection overfitting. Use validation data for any redesign. |
| Operational comparison, Stage 7 | Per-day feasibility, paired cost and deadline metrics, uncertainty, Gurobi coverage and a business conclusion | Identify whether failures arose from model mismatch, warm-start repair, insufficient evidence or weak search. Once results inform a redesign, reserve a fresh hold-out for its final evaluation. |

For each run, store at minimum the instance and matrix hashes, fleet policy and K, solver/config/candidate hashes, start-solution hash, random seed, split, time and core budgets, run status, time-stamped incumbents, final routes, independently recomputed objective and checker verdict. Log the first trace mismatch with iteration, phase, move, old/new route links, cost delta, load delta, RNG site and adaptive state. Keep a rerun command beside each result.

**Order of investment:** Build and compare the four static selectors before funding model-generated candidates. The earliest decision point is whether one of these four improves on a simple previous-day repair or OR-Tools under the real fleet cap. The final decision point is whether new code improves further on a held-out workload at an operationally meaningful deadline.
