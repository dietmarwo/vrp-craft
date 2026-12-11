# Offline selector design

The campaign proposes ruin selectors for the native AILS engine, builds each valid entry in offline release mode and scores only independently checked routes. Generated programs use a bounded score language compiled to Rust. The engine owns ordered customer IDs, eligibility, quota and seeded randomness. For operational runs the independent checker uses the manifest's sparse external IDs, depot, capacity and exact or at-most fleet policy. The public checker recomputes every rounded EUC_2D arc against the pinned CVRPLIB input.

## Run the recorded pilot

Run commands from the Rust project root with Rust, Python 3 and Linux `taskset`. The pilot uses 20 eligible synthetic training days and 20 separate selection days, two seeds per day, eight construction restarts and 120 outer iterations per solve. No held-out inputs are read.

```bash
python3 benchmarks/operational/workload.py --output /tmp/ails-train --partition train
python3 benchmarks/operational/workload.py --output /tmp/ails-selection --partition selection
python3 evolution/campaign.py --profile evolution/profiles/operational-pilot.json \
    --train-manifest /tmp/ails-train/manifest.json \
    --validation-manifest /tmp/ails-selection/manifest.json \
    --replay evolution/proposals/recorded.jsonl --out /tmp/ails-ahd-pilot --workers 8
```

Supply `--stop-after-generation 1` for a controlled pause after evaluating the first generation. Rerun the same command without that flag. Use the same output directory, affinity, source tree, toolchain and profile to reuse completed work. The runner stores an engine-only build snapshot, so changes to the deployment candidate defaults do not affect campaign binaries. One process may own an output directory at a time. JSON attempts are atomically committed. Abandoned launches are charged at their reserved maximum and may be relaunched where the remaining budget permits. The operational profile's launch count exactly matches its normal 480-trial work allocation. Use a predeclared retry allowance for experiments that need to admit work after unexpected process kills. The restart example uses generation-boundary checkpoints, and the ledger regression covers in-flight attempts.

Each solve is pinned to one CPU with one solver process per worker, and builds are serial. Select available cores using `--cpus 0,1,2,3,4,5,6,7`. The work ledger distinguishes proposal and judging responses, build attempts and wall seconds, and actual solver CPU hours. It retains failures, duplicates, partial screening work and audit completions. A watchdog kills a compile or solver process group when it exceeds its limit. The budget counts failures and screened work even when no candidate score is assigned. Sequential campaign timing includes serialization and compile time. Solve timings describe individual processes.

The manifest in `frozen/` identifies the winner, exact program SHA-256, native executable SHA-256 and selection score. Its native binary `frozen/ails-rust` runs without a provider connection or model credentials. Production dispatch links the chosen designer and tuned baseline together and pins that executable separately. Archive campaign evidence without intermediate binaries with `python3 evolution/archive.py /tmp/ails-ahd-pilot OUTPUT`.

## Use the model mailbox

For a new experiment, point `--replay` to a JSONL file in the same directory as the proposed source files. It may start empty or absent. The runner evaluates its bootstrap and writes one `requests/NNNN.json` prompt per slot of the current generation. Each prompt records the operator, sample seed, selected parent IDs, their exact candidate sources and training scores. Feed these prompts to the configured proposer in an external experiment runner. Write the returned `.ails` files, append their records in an atomic update, then rerun the campaign command. This boundary supports model access during offline design and a replay using the same records with no model access. The operational pilot's model calls were generated in the project conversation, and its actual and canonical campaign prompts are both preserved.

Every response record includes zero-based `slot`, relative `source`, `prompt`, `model`, `version`, `sample_seed` and a `usage` object. Include `operator` and `parents` to validate lineage against the request. Record usage fields unavailable to the proposer as null and report whether it could apply the campaign seed to model sampling. Optionally add `response.source_sha256` to bind exact source bytes. Once a slot is charged, its response and source are immutable within the campaign. Later generations must use the parent lineage emitted by that run. Replacing a failed response consumes a separate trial slot within the configured budget.

## Paper profiles and interpretation

```bash
python3 evolution/campaign.py --profile evolution/profiles/paper-b2.json --plan
python3 evolution/campaign.py --profile evolution/profiles/public-check.json \
    --replay evolution/proposals/recorded.jsonl --out /tmp/ails-ahd-public --workers 8
python3 evolution/campaign.py --profile evolution/profiles/public-screened.json \
    --replay evolution/proposals/recorded-screened.jsonl --out /tmp/ails-ahd-screened --workers 8
python3 evolution/campaign.py --profile evolution/profiles/public-b3.json \
    --replay evolution/proposals/recorded.jsonl --out /tmp/ails-ahd-b3 --workers 8
```

The `paper-b2` profile schedules four operators × 25 slots × 10 generations, with a retained population of 25, two fixed seeds per Appendix B.2 instance and `3 × n` seconds per solve. The depot is included in `n`, consistent with the public qualification profile. Every result uses the pinned paper BKS. The objective first averages the two percentage gaps within an instance, then averages over the ten equally weighted instances. One full candidate evaluation schedules 7.7817 core-hours. One thousand proposals schedule at most 7,781.67 core-hours of training, plus the seed, compilation, judging, any audits and finalist evaluation. The long profile is configured and the work plan was checked. The public campaigns in the evidence used ten iterations per solve. Validation there uses fresh seeds on the same Appendix B.2 cases. The operational campaign instead uses fresh seeds and temporally and structurally distinct synthetic selection days.

Each generation starts from a frozen parent population. Retention uses ascending mean objective, then lexicographic SHA-256 ID. Parent selection weights ranks from population size down to one, giving lower-cost candidates more probability. Inspired generation draws up to two parents without replacement. Modification and parameter variation draw one. Independent generation has no parent. The independent, inspired, modify and parameter operators request, respectively, new designs, new designs motivated by parents, structural edits and changed numeric literals. The authored seed prefers eligible customers near a random anchor. It enters the parent race and has its own cost ledger. The deployable finalist comes from retained generated proposals. Same-source and canonical DSL duplicates are charged as model responses and skipped for native evaluation. This minimizes computed costs explicitly and resolves selection direction, the parent distribution and tie handling that need interpretation in the paper.

Vote-3 rejects on a majority of three separately stored judgments. Each ballot records `decision` (`evaluate` or `reject`), `model`, `version`, `prompt`, `sample_seed` and `usage` in the response's `judges` array. The optional Appendix B.3 rule activates with a full generation-start population. The cutoff is the worst survivor's full mean gap, and the provisional gap is the mean of both seeds on the just-completed instance. For a worse provisional gap, draw a seeded Bernoulli event with `min(p + 0.1, max(p, gap_percent / 100))`. The run logs observed seed scores, the cumulative average, cutoff, probability and draw. The selected minimum probability is explicit in the profile. An audit completes the full training manifest for its sampled rejections, reusing checked trials from the same cache and accounting for them at their original launch. Audits are recorded separately from candidate selection. Validation evaluates every finalist without screening. The mailbox lineage can differ under alternate screening policies, so the first-generation comparison uses shared responses with no descendant lineage to reconcile.

See the [paper v2](https://arxiv.org/abs/2602.23092v2), [recorded proposal provenance](proposals/README.md) and [operational parameter-only experiment](tuning/README.md).

## Recorded results

| Campaign | Proposals | Judge responses | Checked solves | Compile wall seconds | Solver core-hours | Selected result |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Operational resumed pilot | 8 | 0 | 480 | 139.41 | 0.004988 | 433.025 mean cost on selection |
| Appendix B.2 reduced-work check | 4 | 0 | 160 | 106.86 | 0.006498 | 4.3480% mean gap on fresh seeds |
| Appendix B.2 Vote-3 experiment | 4 | 12 | 120 | 108.09 | 0.004744 | 4.3480% mean gap on fresh seeds |

All three used eight workers. The operational work matched the parameter-only experiment's 360 training solves and 120 selection solves. Both ran 120 iterations per solve. Compilation and proposal generation were additional costs of code design. All nine campaign candidates tied at a checked training mean cost of 453.1. The three selected for independent re-evaluation scored 433.475, 433.025 and 433.05. The parameter-only finalist scored 433.0 on the same selection cases and seeds. The chosen design `02-depot-normalized-saving.ails` is used as the locked code-design comparator in Stage 7. These means describe synthetic development data.

The Vote-3 panel screened the first-generation numeric variation on a 2–1 vote. Full audit yielded a checked 4.1698% mean gap across 20 runs, compared with the seed's 4.1642%. The population was still underfilled when the judgments were used. The vote experiment evaluated one finalist and the unscreened check evaluated three. These differing validation and judging allocations do not quantify acceleration from voting. All 20 audited solves count in the screening campaign's budget.

The raw archive in each evidence directory includes route bytes, native diagnostics, checked scores, solver CPU and wall time, compiler and selector-test results, exact linked Rust source, model prompts, lineage and usage. Each attempt's ID is the summary's trial reference. Verify the unit regressions with `python3 evolution/test_campaign.py`.

The Appendix B.3 stress run used a one-member population and an aggressive minimum stopping probability of 0.9. All four programs were stopped after 44 partial solves. The complete audit reused those solves and launched 36 more, for 100 checked solves including the bootstrap. One audited program reached a 4.0624% mean gap and would have beaten the 4.1642% cutoff. It was stopped at X-n613-k62 after observing a 5.7638% two-seed gap, despite a 3.8894% running mean through that case. This arm yielded no finalist and spent 143.62 compile wall seconds and 0.003922 solver core-hours. [Appendix B.3 raw evidence](evidence/public-b3/).

A fresh one-shot operational replay recovered exactly the same survivor IDs, finalist scores and chosen source as the pilot resumed after generation 1. The independent checked objective and route SHA-256 matched for all 480 trials. Reopening the complete fresh campaign kept the ledger at 497 attempts, comprising 480 solves, nine builds and eight proposal responses. The fresh executable was built from an isolated engine snapshot. It scheduled the same solver work, charged 0.004506 solver core-hours and recorded 204.51 compile wall seconds while other campaigns were running. [Reproducibility check](evidence/reproducibility.json).
