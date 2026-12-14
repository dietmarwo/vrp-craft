# Evidence guide

Each row names a question, the stored result and the command that reproduces it. Stages 3–5 produced the port, fleet and public benchmark evidence. Stages 6–7 produced the design and held-out dispatch evidence. The [complete log](../docs/complete-log.md) states what each of those results does and does not establish. The last four rows cover the later eight-thread work, the comparison with OR-Tools and HiGHS and the packing fallback, and their own logs state the limits.

| Question | Results | Reproduction |
|---|---|---|
| Do native selectors match the Java appendix implementation on the same state and draws? | [Raw differential counts](selector-differential.txt) and [integrated replay](java-ahd-rust-parity.txt) | `python3 validation/selectors/differential.py` and `python3 validation/java-ahd/check.py --sweep 8` |
| Can yesterday's plan run under the same fleet on a changed day? | [Synthetic four-day benchmark](../benchmarks/dispatch/README.md), [paired results](dispatch/paired.csv) and [checked routes](dispatch/routes/) | See the dispatch benchmark instructions. |
| How do all five native policies perform across 100 X and 10 AGS instances? | [Full corpus summary and intervals](native-corpus/native-coverage.md), [raw metrics](native-corpus/native-coverage.csv) and 220 compressed groups of final routes | `cargo build --release --bins` then `python3 benchmarks/public/coverage.py --output /tmp/native-corpus` |
| How often do the external baselines tie the native backbone? | [External equal-iteration comparisons](external-corpus/comparison.md) and [metrics](external-corpus/comparison.csv) | Run the three external campaigns below. |
| What changes at equal wall time? | [Routine X, AGS pilot and process RSS](public-benchmarks/README.md) | [Commands and clock conventions](../benchmarks/public/README.md) |
| What does immutable upstream Java cost to launch and run? | [Fresh process / fixed iterations](pristine/summary.md), [commands, checked plans and timing](pristine/runs.json) | [Pristine comparison instructions](../benchmarks/pristine/README.md) |
| Do Rust and Java with each matching selector return the same fixed-work result? | [Raw runs](selector-performance/raw.csv), [paired records](selector-performance/pairs.csv), [all checked outputs](selector-performance/trials/) | See the matching-selector command below. |
| Does the paper-duration driver actually run for 3n seconds? | [X-n101-k25, EN, seed 41](paper-duration-spot/trials/) | See the paper-duration command below. |
| Did a newly designed selector improve on parameter tuning, OR-Tools Routing or Gurobi at a dispatch deadline? | [Held-out synthetic results](operational/analysis/results.md), [raw trials and audit commands](operational/README.md) and the [frozen deployment binary](operational/deployment/) | `python3 benchmarks/operational/audit.py evidence/operational/primary evidence/operational/long` rechecks the stored routes. [Runner instructions](../benchmarks/operational/README.md) |
| Can the design and tuning campaigns be replayed? | [Design campaign records](../evolution/evidence/) and [tuning records](../evolution/tuning/evidence/) | `python3 scripts/audit-evolution.py`. [Design and replay](../evolution/README.md), [tuning](../evolution/tuning/README.md) |
| How much space does exact distance/KNN preparation consume? | [Dense versus on-demand arc/KNN fingerprints and process profiles](../validation/instances/large-coordinate-profile.md) | Use the profiling commands there with `benchmarks/public/data` as the corpus directory. |
| Is one process with eight workers as good as eight copies of the serial solver on the same eight CPUs? | [Eight-thread log](parallel8/README.md), [gates](parallel8/gates.json), [decision](parallel8/decision.json), [paired costs](parallel8/paired.csv), [summary by workload cell](parallel8/summary.csv) and the [freeze](parallel8/freeze.json) | `bash scripts/qualify-parallel8.sh PATH-TO-REFERENCE` repeats the correctness checks and the worker replay. [Campaign and audit commands](../benchmarks/parallel8/README.md) |
| Does the faster repair scan return the same plans in less time with eight workers? | [Repair log](repair8/README.md), [gates](repair8/gates.json), [fixed-work summary](repair8/fixed-summary.json) and [cases](repair8/fixed-cases.csv), [deadline summary](repair8/deadline-summary.csv), [paired costs](repair8/paired-costs.csv), [cost losses](repair8/cost-losses.csv), [matched memory](repair8/matched-memory.csv), the [selection](repair8/selection.json) and the [build record](repair8/build.json) | `python3 -m unittest discover -s benchmarks/repair8 -p 'test_*.py'` and the correctness gates in the [repair guide](../benchmarks/repair8/README.md), which also has the campaign and audit commands |
| How does vrp-craft compare with OR-Tools Routing and HiGHS at one and eight threads? | [Comparison log](open-source-comparison/README.md) and the [recheck of two cases](open-source-comparison/recheck.md) | The harness and the C++ adapters are not in the repository. The recheck lists the vrp-craft commands for X-n101-k25 and X-n573-k30 |
| Does a bounded packing fallback deliver more checked plans by the deadline than extra restarts when the fleet is nearly full? | [Packing log](packing/README.md), [scored journal](packing/qualification/trials.jsonl), [report](packing/qualification/report.md), [paired cases](packing/qualification/regressions.csv), [first-plan review](packing/qualification/review.csv), [checks](packing/qualification/checks.txt), [audit summary](packing/qualification/audit.json), [interruptions](packing/qualification/interruptions.txt) and the [freeze](packing/qualification/freeze.json) with the schedule; the [development run and test logs](packing/development/report.md) and the [publication checkpoint](packing/publication.md) | `python3 benchmarks/packing/report.py DIR` on a copy of `trials.jsonl` regenerates `report.md` and `regressions.csv` byte for byte. `python3 -m unittest discover -s benchmarks/packing -p 'test_*.py'` and the constructor sweep and parity check in the [packing guide](../benchmarks/packing/README.md), which also has the campaign and audit commands |

The two eight-thread rows differ from the earlier ones in one respect. The repository holds their logs, gates, summary tables and build records. The raw trial journals, checked routes, input manifests and archived binaries were delivered as separate evidence archives and are not in the repository, so `campaign.py audit`, `audit.py` and `report.py` need an extracted archive as their input. Both studies ran on eight logical CPUs of one Linux host with Rust 1.90.0.

The packing row holds the log, the scored journal of all 5,472 trials, the frozen schedule and the reports. The raw event streams, solver outputs, witnesses and replay scripts were delivered as a separate archive and are not in the repository, so `audit.py` needs that archive. The log's `replay-guide.md` is part of it. The study ran on one AMD EPYC 9V45 host with Rust 1.90.0.

The comparison row has the log only. Its trial records, native logs, incumbent streams and adapters were delivered as a separate archive. The log's figures were not recomputed here. The recheck reran two public cases with vrp-craft alone and did not reproduce the one-second result on X-n573-k30.

The full-corpus native run uses the Java-compatible flexible fleet, seeds 17 and 31, 30 search iterations on X and 10 on AGS. It shares cold construction only within each input/seed. All five branches receive the same starting state and configuration as independent runs. Native per-group RSS includes all five sequential arms. Historical early Python launchers include an inherited RSS floor. Use the dedicated C-launcher RSS runs for individual solver memory. Production fixed-fleet results are recorded separately.

Run the additional campaigns from the project root on Linux after `bash scripts/qualify.sh`. Replace CPU numbers with available cores. Resource limits below reproduce the recorded limits. Use fresh output directories when substituting a toolchain or binary.

```sh
python3 benchmarks/public/external_coverage.py --tier X --seed 17 --solvers java-baseline,hgs \
  --cpus 0,1,2,3,5 --out /tmp/external-corpus
python3 benchmarks/public/external_coverage.py --tier AGS --seed 17 --solvers java-baseline \
  --cpus 0 --watchdog 420 --memory-mib 5120 --out /tmp/external-corpus
python3 benchmarks/public/external_coverage.py --tier AGS --seed 17 --solvers hgs \
  --cpus 1,2,3 --watchdog 60 --memory-mib 1536 --out /tmp/external-corpus
python3 benchmarks/public/external_report.py /tmp/external-corpus /tmp/native-corpus

python3 benchmarks/public/bench.py --cpu 6 --instance X-n101-k25 --instance X-n251-k28 \
  --solvers java-seed,rust-seed,java-pfd,rust-pfd,java-ddd,rust-ddd,java-en,rust-en \
  --iterations 25 --time-ms 1000 --seed 13 --seed 29 --out /tmp/matched-selectors
python3 benchmarks/public/report.py /tmp/matched-selectors \
  --reference java-seed --reference java-pfd --reference java-ddd --reference java-en

python3 benchmarks/public/bench.py --profile paper-x --instance X-n101-k25 \
  --solvers rust-en --seed 41 --cpu 7 --out /tmp/paper-duration-spot
python3 benchmarks/public/audit.py
```

All corpus runs use rounded EUC_2D. The checker recomputes distance, load, unique coverage and route count from external IDs. Java reference builds used for the routine and broad runs have identical class and manifest contents. Their JAR timestamps differ. A measured Java AHD JAR is included in `reference-binaries/ahd.jar`. Each raw trial identifies the binary used by SHA-256. Original paths in historical command records describe the measurement host. The scripts above use paths relative to the repository root.
