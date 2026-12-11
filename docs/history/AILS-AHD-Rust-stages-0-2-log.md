# AILS-AHD native Rust implementation log · stages 0–2

**11 December 2026.** Implemented the first three numbered stages of the eight-stage plan. The native solver runs the AILS-II backbone. Seed, PFD, DDD and EN now have executable Java references and fixtures for the next Rust stage.

## Delivery and reproduction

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

## Stage 0 · Java references and benchmark contract

Built separate pristine and instrumented Java JARs. The instrumentation supplies four named random streams via a master seed and records draw sites, moved nodes, route states and adaptive decisions. Recorded the source checksums, pristine sample and a one-iteration seeded trace. Recreated the four appendix selectors in an isolated Java adapter and bridged all four to an actual upstream E-n22-k4 solution. The bridge translates the per-route depot sentinels, customer indices, KNN rows and eligibility mask.

**Gate passed.** Repeated clean builds reproduced 33 selector fixtures and four upstream bridge traces. The 33 intentionally include 20 valid sequences, six invalid outputs, four exceptions and three work-limit cases. Those classifications preserve actual behavior in boundary cases, including selecting a depot or repeatedly selecting an already marked customer. The seeded Java AILS-II trajectory reproduced its saved one-iteration trace. The pinned E-n22-k4 input has SHA-256 `64abec768ee250e25523efe16519de5caa321ccea98aa927fc7b626629b09899`. One saved pristine run produced four routes of total cost 375.

The dispatch contract provisionally uses at most K nonempty routes, one round trip per vehicle, homogeneous capacity and mandatory service. It also names exactly-K as a separate policy. The synthetic training, selection and held-out windows and families are recorded in `benchmarks/synthetic-split.csv`. Real dispatch days, their partitions, the deadline and fleet policy await Steffen’s data and confirmation. No contact with Steffen was made.

**Seven stages remained after Stage 0.** The adapter exposes enough reference behavior to proceed with a native instance representation.

## Stage 1 · Instance representation, independent checker and tiny exact oracle

Implemented depot and external-ID mapping, rounded/unrounded Euclidean distances, matrix input and stable KNN order. Rust preserves wide integer matrix values for exact objective checks. The independent checker traverses route lists, reconstructs all depot arcs, computes costs and loads, checks mandatory coverage, rejects repeated vehicle use and enforces the requested fleet policy. The exhaustive oracle enumerates customer orders and partitions into nonempty routes for up to eight customers, including infeasible cases.

**Gate passed.** Seven supported fixtures matched Java on every stored distance bit and every retained KNN entry. The eighth fixture demonstrates that Java narrows a distance of 40,000 to −25,536. The reference-mode Rust loader rejects that rounded input. Ten instance/checker tests also exercised ties, duplicate coordinates, idle vehicles, an over-capacity route, a wrong objective, exact arithmetic on directed explicit weights and tiny fixed-fleet optima. These ten tests also passed when run from the isolated Stage 1 checkpoint.

Rust accepts folded LOWER_ROW data such as the bundled E-n13-k4. The upstream explicit reader expects particular physical line boundaries and earlier point initialization. Java all-row comparisons use the separate compatible fixture. Directed matrix checking and enumeration are available; native AILS-II move evaluation requires symmetric costs.

**Six stages remained after Stage 1.** The checker and fixtures provide a reference independent of the search implementation.

## Stage 2 · Native AILS-II and Java differential qualification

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

### One intentional incumbent difference

On E-n22-k4, seed 0, initialization gives cost 375. Java retains its initial routes but leaves the comparison objective at its sentinel. Its first iteration can overwrite that incumbent with cost 382. The reference replay reproduces this behavior. The public Rust solver keeps cost 375 at both zero and one iteration. This is covered by a regression test. The differential campaign also caught an early discrepancy in the *reported* destruction size on small instances. The final replay records the same clipped size as Java.

### Remaining work and limits

**Five stages remain.** Stage 3 will add the four published selectors to native search and compare their raw output and eligibility-mask changes with the Java fixtures. Stage 4 will enforce a hard fleet limit during search, add previous-day starts and qualify deadline interruption. Stages 5–7 cover public performance benchmarks, offline heuristic evolution and the held-out fixed-fleet evaluation.

The Stage 2 solver follows Java’s flexible-fleet repair. It can open a vehicle, and the checker can reject the resulting plan under a stricter fleet policy. Runtime limits are checked between iterations; initialization or a single long iteration may overrun a short budget. Whole-instance and large-scale performance, paper-level AHD replication and a result on Steffen’s workload remain unmeasured.

### Inspecting the results

Use `evidence/java-rust-parity.txt` for the per-case Java comparison and tool versions, `validation/parity/accepted_moves.csv` for frozen per-move counts, `validation/instances/` for full Java tables and `validation/selectors/fixtures/` for the JSONL oracle. The source-to-Rust mapping and discrepancy ledger are in `docs/reference-mapping.md`. The archive contains source and evidence; all local checkpoint identifiers above refer to this implementation run.
