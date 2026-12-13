# vrp-craft documentation

Start with the [project README](../README.md) for building, the command line and a summary of results. The pages below go deeper.

## Using the solver

| Page | Read it for |
|---|---|
| [Library guide](internal-api.md) | Rust entry points, result fields, budgets and timing rules |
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
| [Qualification notes](../scripts/README.md) | What `scripts/qualify.sh` and `scripts/qualify-final.sh` run |

## Benchmarks and evidence

| Page | Read it for |
|---|---|
| [Evidence guide](../evidence/README.md) | Where each result lives and the command that reproduces it |
| [Public benchmarks](../benchmarks/public/README.md) | CVRPLIB X and AGS runs, Java and HGS baselines, clock conventions |
| [Dispatch contract](../benchmarks/dispatch-contract.md) | The fixed-fleet protocol frozen before any tuning |
| [Eight-worker results](../evidence/parallel8/README.md) | Selection, qualification, memory, latency and limitations |
| [Eight-worker benchmark](../benchmarks/parallel8/README.md) | Eight-process reference, native dispatch strategies, frozen comparison and audit |
| [Operational benchmark](../benchmarks/operational/README.md) | The held-out dispatch runner, [comparators](../benchmarks/operational/comparators.md) and [preregistration](../benchmarks/operational/preregistration.md) |
| [Held-out results](../evidence/operational/analysis/results.md) | Paired cost and feasibility tables for the synthetic dispatch days |
| [Heuristic design](../evolution/README.md) | The offline design campaign, replay and [parameter tuning](../evolution/tuning/README.md) |

## Project record

| Page | Read it for |
|---|---|
| [Implementation plan](implementation-plan.md) | The original eight-stage plan and its decision rules |
| [Complete log](complete-log.md) | The consolidated record of stages 0–7, with every measured result and its limits |
| [Stage logs](history/) | The three delivery logs as written, the qualification transcript and a Git bundle of the original seven-commit history |

The plan and the logs are records. They keep their original wording, including earlier archive names such as `AILS-AHD-Rust-stages-0-7.tar.gz` and the directory name `ails-rust`. To recover the original history, run `git clone docs/history/solver-history.bundle`.
