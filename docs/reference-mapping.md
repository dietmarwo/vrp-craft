# Reference map and discrepancy ledger

The native crate implements all eight stages (0–7) of the [implementation plan](implementation-plan.md). It retains the flexible AILS-II reference path and adds the four published selectors, a fleet-constrained dispatch path, compiled selector candidates and the public and operational benchmark tooling. The repository preserves the pinned upstream Java source unchanged and stores instrumentation and AHD integration as separate patches.

Each row below carries the evidence class required by the plan: observed in the upstream Java source, observed in the paper's appendix, reconstructed for this project, or adapted for production use.

| Evidence class | Upstream component or decision | Native / validation location |
|---|---|---|
| Upstream-observed | Data/Instance, Data/NodeKnn and SearchMethod/InputParameters | src/instance.rs, validation/instances, validation/java/src/Validation/InstanceDump.java |
| Upstream-observed | Solution/Node, Route, Solution | src/solution.rs, indexed customer/depot links, ordered route membership, incremental costs, loads and prefix demands |
| Upstream-observed | AILSII.search and ConstructSolution | src/engine.rs, greedy construction, working/reference/incumbent copies and outer loop |
| Upstream-observed | Sequential, Concentric and Perturbation | src/engine/perturbation.rs, removal traces, two-draw shuffling and reinsertion |
| Upstream-observed | Evaluators, Improvement, IntraLocalSearch | src/moves.rs, src/improvement.rs, src/improvement/intra.rs |
| Upstream-observed | Distance, Mean, IdealDist, DistAdjustment, OmegaAdjustment, AcceptanceCriterion | src/engine.rs and src/engine/control.rs |
| Reconstructed | Named Java RNG owners, seeded validation and event wire format | validation/java/patches, src/engine/random.rs, src/engine/trace.rs, validation/parity |
| Appendix-observed / reconstructed adapter | Seed, PFD, DDD, EN from the paper and their eligibility-mask behavior | src/selectors.rs, src/engine/selector.rs, validation/selectors, docs/selector-reference.md |
| Reconstructed integration | Java selector integration with seeded AILS-II construction, perturbation and diagnostics | validation/java-ahd, evidence/java-ahd-rust-parity.txt |
| Independent implementation | External solution checker and tiny exact oracle | src/checker.rs and tests/instance_and_checker.rs |
| Production adaptation | Fixed-fleet dispatch, warm-start projection, bounded restarts and checked deadlines | src/dispatch.rs, src/improvement.rs, tests/dispatch.rs, scripts/dispatch-roundtrip.sh |
| Independent qualification | Public CVRPLIB coverage and reproducible external solver comparisons | benchmarks/public, benchmarks/pristine, evidence/native-corpus, evidence/pristine |
| Benchmark protocol | Operational fixed-fleet evaluation | benchmarks/dispatch-contract.md, benchmarks/synthetic-split.csv, benchmarks/operational/preregistration.md |
| Production adaptation | Compiled selector candidates: the bounded scoring language and parameter-only variants of the published selectors | build.rs, src/selectors/candidate.rs, src/selectors/parameters.rs, candidates/ |
| Independent qualification | Offline design campaign, parameter tuning and the held-out dispatch comparison with OR-Tools Routing and Gurobi | evolution/, benchmarks/operational, evidence/operational |

## Known differences and their treatment

1. **Fleet and infeasibility.** Java can introduce additional route slots during repair. The flexible native solver preserves that policy. Fixed-fleet dispatch bounds construction and repair by K, and exactly-K dispatch restores empty slots before search and excludes moves that would erase a required route. Dispatch reserves `proven_infeasible` for direct proofs and reports bounded-search failure separately.
2. **Cost interpretation.** Rounded EUC_2D exceeding Java’s signed-short range is rejected by the reference-mode loader. Rust can check wider or fractional explicit costs without Java truncation. For unrounded Euclidean inputs the Java solver sorts neighbors using the distance before storing it as f32. The precise neighbor order and the stored distance are tested separately.
3. **Input conventions.** Java’s explicit LOWER_ROW reader expects each physical line to contain one matrix row. The original bundled E-n13-k4 has folded lines. Rust reads the token stream; validation also includes a Java-readable explicit fixture. External IDs stay in route files. The first depot in our ordered internal representation has ID 0, and a distinct physical sentinel belongs to each route.
4. **RNG.** Unpatched Java creates separate unseeded Random instances. The seeded reference injects fixed owner seeds strictly for replay. It records individual named draws. An uninstrumented build remains available separately.
5. **Incumbent.** Java copies the initial feasible solution but defers initializing its comparison objective. The first iteration can replace a better initial incumbent. The replay profile measures Java behavior; the public Rust result keeps the best checked-cost candidate it has seen. E-n22-k4 seed 0 exposes the discrepancy.
6. **Time.** Use iteration-limited traces to compare search decisions. Wall-clock runs depend on host timing and setup. Dispatch polls for expiry during projection, construction, repair, local search and perturbation, and checks the deadline before and after independent incumbent validation. End-to-end process time also includes output and work between cooperative checks.
7. **Supported search envelope.** Symmetric costs are required for the native move formulas. The checker can recompute directed route costs. The native engine rejects instances outside its conservative reference objective range. Rounded large coordinate instances use on-demand exact distances and retain bounded, ordered neighbor lists. The public evidence records which policies, instances and budgets were actually exercised.
8. **Implementation cost.** Native state keeps ordered customer vectors together with indexed links. Individual insertions/removals refresh metadata within the affected route. Solver decisions can match with this implementation even when time per move differs from Java. The public study reports equal-iteration and equal-time work separately. The pristine Java study records cold-process time and memory separately from seeded replay.
9. **Operational evidence.** The fixed-fleet comparison uses frozen synthetic training, selection and held-out windows. The public CVRP benchmark uses flexible fleet policy. Operational conclusions about Steffen’s fleet require representative dispatch days, a confirmed deadline and an agreed fleet policy.
10. **Selector fallback.** Raw replay retains appendix anomalies, including invalid IDs, repeats, exceptions and exhausted work caps. The integrated engine validates the entire sequence before editing routes and deterministically substitutes a full sequence of eligible customers in increasing ID order when the raw result is unusable. Fallback counts are logged.
