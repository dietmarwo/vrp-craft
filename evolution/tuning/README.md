# Published selector selection and parameter tuning

The published control races seed, PFD, DDD and EN with their original constants on training days. The winning selector gets a separate validation run and is the sole selector family available to the parameter optimizer. Ranking requires a checked feasible route for every case and seed. The score is mean checked cost, with ties resolved in the listed order. The cost is independently recomputed by the native `check` command under the same fixed fleet.

The parameter arm runs the published constants once and calls `fcmaes.bitecpp` BiteOpt for eight more configurations. The parameter space changes only numerical constants in the winning selector. Shell steps, if selected for tuning, resolve to powers of two. PFD frequency decay stays at its published setting because the mask excludes customers as soon as their frequency decays. An unsuccessful checked route receives a finite optimizer penalty above feasible costs. The three highest-ranked distinct feasible training configurations go to fresh selection days. The lowest validation score wins, with ties resolved by training rank.

Both arms use cold starts, the same 20 feasible cases per partition, 120 native AILS iterations per solve and up to eight restarts. Two common seeds per case are 10101 and 10102 for training and 20101 and 20102 for selection. The manifest's four infeasible control cases per partition do not enter the cost objective. The four-arm static race and its confirmation are charged separately from parameter-only optimization. The parameter arm's nine training and three selection configuration slots match the candidate campaign's production-design accounting.

| Arm | Train configurations | Selection configurations | Train solves | Selection solves | Nominal native iterations |
|---|---:|---:|---:|---:|---:|
| Published static race and confirmation | 4 | 1 | 160 | 40 | 24,000 |
| Parameter-only search | 9 | 3 | 360 | 120 | 57,600 |

Each `trials.csv` records the cost, feasibility, parameters, route digest, observed iterations, selector calls, fallbacks and timings of each solver invocation. Each `checked-routes.jsonl.gz` retains the raw solver routes and checker stdout. Each `summary.json` records per-arm work, exact instance and binary digests, optimizer proposals, and the frozen configuration digest. Elapsed time is measured by a monotonic clock. CPU seconds use process accounting for the driver and its native children. Summed solver and checker process wall times are recorded separately and can exceed elapsed time when calls overlap.

## Recorded result

All 680 included solves returned independently checked feasible routes and used their full 120 iterations. The four published selectors tied on every training case and seed. The fixed ordering selected seed. The fcmaes callbacks explored eight distinct alternative walk thresholds. The training cost mean was 453.10 at the published threshold, 453.25 at one alternative, and 453.10 at the other seven.

| Seed walk threshold | Training mean checked cost | Fresh selection mean checked cost |
|---:|---:|---:|
| 0.5 | 453.10 | 433.00 |
| 0.066508448133 | 453.10 | 433.05 |
| 0.212601281662 | 453.10 | 433.05 |

The parameter arm retained the published default. The native frozen build matched the runtime-parameter candidate's route bytes, iterations, restarts, selector calls and fallbacks on all 40 selection executions. The recorded tuning phase supports no improvement from parameter search on this synthetic workload.

## Reproduction

Run from the Rust repository root with Python 3.10+ and the native release build.

```sh
python -m pip install 'fcmaes==2.3.0'
cargo build --locked --release
python benchmarks/operational/workload.py --partition train --output /tmp/ails-tuning-train
python benchmarks/operational/workload.py --partition selection --output /tmp/ails-tuning-selection
python evolution/tuning/run.py \
  --train /tmp/ails-tuning-train/manifest.json \
  --selection /tmp/ails-tuning-selection/manifest.json \
  --output /tmp/ails-tuning-reproduction
```

For a small end-to-end run with the same native entry points and optimizer, add `--limit-cases 1 --iterations 4 --optimizer-evals 3 --finalists 2` and a fresh output directory. Both stages can also run independently. Use `--stage static` to produce the static freeze and `--stage tune --static-config PATH` to consume it.

The recorded optimizer used Python 3.12 and the fcmaes 2.3.0 Linux x86-64 wheel with SHA-256 `75e199faafb9346a868f6539aaddaca51a80ae5545f9c6c3a096c263290f60d3`. Installed numerical package versions were NumPy 2.3.5 and SciPy 1.17.0.

Compile the frozen candidate with `AILS_TUNED_FILE` set to the absolute path of `frozen-tuned.ails`, then select it with `--selector tuned`.

Recompute each published objective ticket by verifying the archived raw routes against the original fixed fleets and exact instance digests.

```sh
for arm in published-static parameter-only; do
  python evolution/tuning/verify.py \
    --train /tmp/ails-tuning-train/manifest.json \
    --selection /tmp/ails-tuning-selection/manifest.json \
    --arm "evolution/tuning/evidence/$arm"
done
```
