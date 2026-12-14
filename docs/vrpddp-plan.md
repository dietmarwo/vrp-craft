# An incremental VRPDDP solver for vrp-craft

14 December 2026 · delivery and pickup routing · implementation plan

## Scope and success criteria

Extend the Rust crate at dietmarwo/vrp-craft revision `45193c59fd022c56150f28a06aa35f1936f36502`. Preserve the existing AILS-II CVRP interface, its defaults and its fixed-seed behavior. Give the new problem its own module, executable, independent Python validation and reproducible experiments. Keep external solvers optional. The deliverable is a reusable source patch. Competition packaging is a separate decision after testing. Do not publish or upload anything to the portal.

## 1. Freeze the model and baselines

Minimize the sum of supplied integer distances on depot-to-depot routes. The number of vehicles is unrestricted. Each customer i has two indivisible services. Use i for delivery and n+i for pickup. Each occurs once, possibly on different vehicles. The starting load is the sum of deliveries on that vehicle. Track the load after every service. A delivery immediately followed by its own pickup is legal. The reverse adjacency is forbidden. Separate visits on one route are allowed. Preserve matrix distances, including zeros and rounding. Do not infer distances from coordinates.

Use the archived Practice 10 large and tiny checks (13,053 and 948) and the three prior single-run 60-second generated comparisons (17,657 mixed, 49,766 clustered 163, 5,003 dense). Separate the measured historical results from fresh paired runs. Do not ship contest fixtures, checker source, private inputs or solutions. Record the Rust toolchain, commit, source and input fingerprints, hardware allowance, seeds, wall times, failures and cost. Check the baseline CVRP build before changing its entry points.

## 2. Implement model, objective and verification

Add a checked instance constructor and typed solution with internal routes that omit both depot endpoints. Reject invalid dimensions, out-of-range nodes, invalid quantities, asymmetric or negative costs and arithmetic overflow. Test zero distances, full loads, two vehicles for one customer, a forbidden reverse, a capacity peak in the middle, duplicates, missing visits and inconsistent objective. Use a direct load walk for validation. Provide a separate evaluator for moves. A segment can be summarized by starting delivery, net change and maximum prefix change. Concatenating summaries must give the same peak as a full walk. Test against an independently enumerated tiny oracle. Gate all shared or returned solutions on full validation.

## 3. Establish a feasible start

Always construct the paired single-customer fallback first. Try capacity-aware whole-customer savings or insertion and an alternative based on separate services, so large demands can exploit pairing across customers. Compare with provided warm starts and keep the cheapest feasible result. Preserve a deterministic fixed-work mode for tests. Stop immediately with an incumbent for a zero improvement budget. No early optimality claim based on a restricted route set.

## 4. Implement adaptive neighborhoods

Start with block relocation and exchange, then split a pair, shift either service independently, join compatible services and exchange route tails. Check both directions and forbidden boundaries. Use small exact repairs or short route permutations where inexpensive. Include removal and reinsertion with adaptive perturbation size, reactive memory to discourage immediate reversal, aspiration for new bests and a restart from an elite solution after stagnation. Track attempted and accepted moves, improvements and effort. Bias moves toward paired services on long routes and individual services on tight routes. Do not hard-code fixture identities. Keep each operator only if validation passes. Measure contributions by ablation.

## 5. Cooperate under a deadline

Compare one worker and two differently seeded workers with bounded exchange of validated incumbents. Keep all workers under one monotonic deadline, poll long loops, avoid unbounded queues and join before return. Keep a bounded pool of feasible routes keyed by the covered service set, retaining the cheapest version. Include current incumbent columns even when pruning. Compare fixed-work repeatability in serial and equal-time results with two CPUs. A worker must never erase the best feasible answer. Use a conservative margin for the external checker and process cleanup.

## 6. Expose the solver and recombine routes

Offer a documented dependency-free Rust API and CLI plus a Python bridge reading matrix JSON and emitting depot-wrapped routes, roles, quantities and recomputed objective. Validate the serialized result separately. Support a warm start, explicit seed and time limit. Optionally solve a binary set partitioning master with one equality per service using highspy. Supply a known feasible start, bound the solve and independently verify coverage, capacities and cost. Retain the incumbent on timeout, missing dependency or rejected result. Report the effect of the master separately. Keep the CLI usable without Python.

## 7. Benchmark and iterate

Run Rust formatting and tests, existing CVRP regressions, a release build, malformed-input tests, exact tiny comparisons and cross-language checks. Generate original low-, mixed- and high-demand instances with reproducible seeds. Include paired-friendly and split-heavy cases. Compare short fixed-work configurations and one vs two workers. Run time-limited comparisons at 10 and 60 seconds with two pinned CPUs and a 300-second diagnostic on an unresolved case when useful. Reserve time for output inside each budget. Compare min-cost objectives and wall times, including regressions. Analyze route counts, split fractions and whether the best incumbent improved after the master. If high-demand instances stagnate, prioritize route enumeration and better columns. If low-demand instances stagnate, prioritize moves that preserve customer pairs. Repeat the weakest comparison after changes. Keep limitations visible in the results.

## 8. Decide on Practice 11 separately

Require checker acceptance, no timeouts, matching public objectives, and repeatable improvement on held-out generated cases before recommending a replacement. Compare the hybrid with keeping Practice 10 as a fallback under the same total time and two-CPU ceiling. A roughly 3% uniform reduction is a research target based on the earlier leaderboard, never an inferred private score. Defer automated selector evolution until the stable baseline and held-out data justify it. Confirm Main-track eligibility for a native library before any packaging. Any contest solver changes must be generated and recorded through the team workflow. Build and test wheels before a separate release decision. Keep the other five solvers untouched.

## Literature and provenance

- [Nagy et al., Transportation Science, 2015](https://doi.org/10.1287/trsc.2013.0501) motivates selective splitting, shift, swap and reactive tabu memory. Compare demand regimes separately, especially Set 3.
- [Polat, Computers & Operations Research, 2017](https://doi.org/10.1016/j.cor.2017.03.009) motivates cooperative variable neighborhood search. Treat the implementation as an independent adaptation. Reproducing published records would require the corresponding benchmark data and experimental protocol.
- The existing vrp-craft AILS work motivates adaptive perturbation and seed-controlled comparisons. The two-service model requires its own capacity logic.
- [FrontierOR submission format](https://frontieror-challenge.com/docs/main/submission-format) and [challenge terms](https://frontieror-challenge.com/terms) govern any later competition use. The supplied checker is the local acceptance test.

## Distribution addendum

Use the existing PyO3 bindings to package the Python API and its native library in a single wheel built from the checked-out Rust sources. The Rust CLI remains a separate development tool. Neither a crates.io dependency nor a separate Rust release is needed. Check that an isolated install can solve and validate a fixture outside the checkout with no Rust toolchain on PATH. Inspect the native dependencies, wheel platform and package contents. Test source distribution rebuilds where available. A Linux wheel built on a specific host is only a local test artifact until its platform tag and target compatibility are verified. Leave PyPI publication, credentials, name ownership and competition acceptance for a separate release step.
