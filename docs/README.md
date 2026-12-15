# vrp-craft documentation

Start with the [project README](../README.md) for building, the command line and a summary of results. The pages below go deeper.

## Using the solver

| Page | Read it for |
|---|---|
| [Rich routing](rich.md) | Time windows, heterogeneous fleets, required arcs and robust capacity in one model |
| [Python API](python-api.md) | The `vrp_craft` package: installation, node IDs, every function, argument, result field and exception, and how it maps to the command line |
| [Library guide](internal-api.md) | Rust entry points, result fields, budgets and timing rules, the eight-worker entry point and the build features |
| [Candidate language](../candidates/README.md) | The selector specification format, tunable constants and the `candidate-*` commands |
| [Historical input contract](../benchmarks/operational/operator-input.md) | How to supply real dispatch days and previous routes |

## How the port was verified

| Page | Read it for |
|---|---|
| [Reference map](reference-mapping.md) | Which Java component each Rust module follows, and the known differences |
| [Selector reference](selector-reference.md) | The seed, PFD, DDD and EN listings, fixture format and Rust parity rules |
| [Java reference build](../validation/java/README.md) | The seeded, instrumented Java AILS-II used for replay |
| [Java selector integration](../validation/java-ahd/README.md) | The reconstructed Java AILS-AHD reference |
| [Parity harness](../validation/parity/README.md) | Move-by-move Java/Rust comparison |
| [Qualification notes](../scripts/README.md) | What `scripts/qualify.sh`, `scripts/qualify-final.sh`, `scripts/qualify-parallel8.sh` and `scripts/qualify-python.sh` run, and which frozen record matches which revision |

## Benchmarks and evidence

| Page | Read it for |
|---|---|
| [Evidence guide](../evidence/README.md) | Where each result lives and the command that reproduces it |
| [Public benchmarks](../benchmarks/public/README.md) | CVRPLIB X and AGS runs, Java and HGS baselines, clock conventions |
| [Dispatch contract](../benchmarks/dispatch-contract.md) | The fixed-fleet protocol frozen before any tuning |
| [Operational benchmark](../benchmarks/operational/README.md) | The held-out dispatch runner, [comparators](../benchmarks/operational/comparators.md) and [preregistration](../benchmarks/operational/preregistration.md) |
| [Held-out results](../evidence/operational/analysis/results.md) | Paired cost and feasibility tables for the synthetic dispatch days |
| [Heuristic design](../evolution/README.md) | The offline design campaign, replay and [parameter tuning](../evolution/tuning/README.md) |
| [Eight-thread benchmark](../benchmarks/parallel8/README.md) | The eight-process reference, the native strategies, the frozen comparison and its audit |
| [Eight-thread results](../evidence/parallel8/README.md) | Selection, qualification, memory, latency and limits, with the [gates](../evidence/parallel8/gates.json), [paired costs](../evidence/parallel8/paired.csv) and [summary](../evidence/parallel8/summary.csv) |
| [Repair benchmark](../benchmarks/repair8/README.md) | The `repair-candidate` build, the 20 research switches, state capture and replay, and the campaign commands |
| [Repair results](../evidence/repair8/README.md) | The 20 screened changes, the fixed-work and deadline comparisons and the merge gates, with the [gates](../evidence/repair8/gates.json), [fixed-work summary](../evidence/repair8/fixed-summary.json), [paired costs](../evidence/repair8/paired-costs.csv) and [cost losses](../evidence/repair8/cost-losses.csv) |
| [Comparison with OR-Tools and HiGHS](../evidence/open-source-comparison/README.md) | vrp-craft, OR-Tools Routing and a HiGHS arc model at one and eight threads: plans before the deadline, costs on shared successes, proofs, timing and solver exits |
| [Recheck of two cases](../evidence/open-source-comparison/recheck.md) | A rerun of X-n101-k25 and X-n573-k30 with vrp-craft alone, and which figures of the comparison it puts in question |
| [Packing benchmark](../benchmarks/packing/README.md) | The `--packing-fallback` and `--initial-publication` options, their limits and Rust API, the constructor sweep, the parity check against 0.1.0, and the campaign commands |
| [Packing results](../evidence/packing/README.md) | Standard dispatch, extra restarts and the fallback on tight, warm, loose and impossible days: plans before the deadline, latency, cost and first-plan quality, with the [report](../evidence/packing/qualification/report.md), the [scored journal](../evidence/packing/qualification/trials.jsonl) and the [publication checkpoint](../evidence/packing/publication.md) |

## Project record

| Page | Read it for |
|---|---|
| [Implementation plan](implementation-plan.md) | The original eight-stage plan and its decision rules |
| [Complete log](complete-log.md) | The consolidated record of stages 0–7, with every measured result and its limits |
| [Stage logs](history/) | The three delivery logs as written, the qualification transcript and a Git bundle of the original seven-commit history |
| [Eight-thread plan](../benchmarks/parallel8/protocol.md) | The implementation and evaluation plan for eight-thread dispatch: stages A–G, workloads and promotion gates, written before any measurement |
| [Eight-thread selection rule](../benchmarks/parallel8/selection.md) | The tie-breaking and grouping choices the plan left open |
| [Eight-thread log](../evidence/parallel8/README.md) | What stages A–G did and found, and the decision for independent EN workers |
| [Repair log](../evidence/repair8/README.md) | The repair optimization on eight threads: experiments, holdout results, gates and the recommendation to merge |
| [Comparison log](../evidence/open-source-comparison/README.md) | The comparison with OR-Tools and HiGHS as written, including its measurement rules and execution log |
| [Packing plan](../benchmarks/packing/plan.md) | The implementation and qualification plan for the packing fallback and the publication experiment |
| [Packing log](../evidence/packing/README.md) | The packing qualification as written: holdout decision, operating conditions, latency, cost, first-plan quality, protocol and checks |
| [Changelog](../CHANGELOG.md) and [release steps](../RELEASING.md) | What each release contains, and how a release is made |

The plans and the logs are records. They keep their original wording, including earlier archive names such as `AILS-AHD-Rust-stages-0-7.tar.gz` and the directory name `ails-rust`. The two eight-thread logs also refer to the patch files and evidence archives in which the work was delivered. The patches are merged here. The raw evidence archives are not part of the repository; the summaries under `evidence/parallel8/` and `evidence/repair8/` are. The comparison log refers to a companion archive with its harness, C++ adapters and trial records. That archive is not part of the repository either. The packing log refers to a patch archive, now merged, and to an evidence archive with the raw event streams and `replay-guide.md`, which is not part of the repository. To recover the original stage 0–7 history, run `git clone docs/history/solver-history.bundle`.
