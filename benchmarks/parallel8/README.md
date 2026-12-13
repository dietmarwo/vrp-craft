# Eight-CPU comparison

Use these tools from the repository root under Linux with Python 3.11 or newer. The [protocol](protocol.md) describes the questions, workload split and gates. The control runs eight copies of a clean serial build on **one instance**. The native alternatives give one Rust process the same eight CPUs and wall deadline. The parent and independent checker share that CPU mask. Only one comparison trial runs at a time.

The [qualification log](../../evidence/parallel8/README.md) reports the selected independent EN strategy, the two warm-start latency misses, timing definitions and the limits of the comparison. The neighboring freeze, decision and aggregate CSVs accompany the source patch. The large raw evidence archive is separate.

## Prepare a fresh reference

The pinned commit must exist locally. A shallow clone made after this change may require fetching that commit. Keep its worktree clean and separate from the modified checkout. Both builds use Cargo's locked offline release profile.

```bash
base=be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92
git worktree add --detach ../vrp-original "$base"
out=../parallel8-run
bench=benchmarks/parallel8
python3 "$bench/campaign.py" build "$out" --base ../vrp-original
python3 "$bench/workload.py" build "$out/inputs" --checker "$out/bin/p8"
taskset -c 0-7 bash scripts/qualify-parallel8.sh "$out/bin/p8" "$out/replay.json"
```

Adjust the CPU list to eight allowed CPUs on the host. The correctness script needs the tools in [offline qualification](../../scripts/README.md). Run the archived final qualification in the clean original worktree. It checks its original source hashes. The new candidate uses a separate freeze file.

## Screen strategies

```bash
python3 "$bench/run.py" --manifest "$out/inputs/development/manifest.json" \
  --output "$out/development" --reference "$out/bin/p8" --candidate "$out/bin/native" \
  --build-info "$out/build.json" --cpus 0-7 --profile --rotate-portfolio \
  --arm P8 --arm I8 --arm D8 --arm H8
python3 "$bench/audit.py" "$out/development"
python3 "$bench/report.py" "$out/development" --out "$out/dev-report"
taskset -c 0-7 python3 "$bench/profile.py" --binary "$out/bin/native" --out "$out/timers.json"
```

Use the profile manifest for the two large routine problems. Select up to two challengers for the selection manifest. Keep I8 as the control and disable rotation during selection. Use a new output directory for each experiment. To resume, repeat the original runner command with `--resume`. Keep interrupted attempts for audit. Do not change flags, binaries, code, CPU placement or workload.

| ID | Strategy |
|---|---|
| P8 | Eight processes running the original EN solver |
| I8 | One shared instance and eight independent EN searches |
| D8 | EN searches with different initial route constructions |
| H8 | Diverse starts and a fixed mixture of removal rules |
| F8 | An alternative mixture including the two compiled candidates |
| C8 | Timed cooperative experiment with four independent and four receiving workers |

The recorded selection ran `--arm I8 --arm D8 --arm H8` with the selection manifest, fixed selector assignments and phase timers off. To apply the [selection rule](selection.md) after a complete run, use

```bash
python3 "$bench/choose.py" "$out/selection"
```

## Seal and run

Choose one finalist using selection evidence before opening the qualification data. Set the finalist explicitly. If I8 wins, the runner uses two arms. A different finalist adds a third arm. Keep the freeze, both executables, inputs and output tree together.

```bash
python3 "$bench/campaign.py" seal "$out" --finalist I8 --cpus 0-7
python3 "$bench/campaign.py" run "$out"
python3 "$bench/campaign.py" audit "$out"
```

Print the final tables after independent audit and passing the regression suite.

```bash
python3 "$bench/report.py" "$out/qualification" --out "$out/qualification-report" \
  --finalist I8 --correctness-passed
```

The run command verifies the sealed inputs and source before solving. Repeat with `--resume` for an interrupted run. The audit command checks recorded schedules and route files offline. The archived binaries are hashed during audit. Rebuild from source for fresh measurements. The timing of asynchronous searches varies even with identical seeds.
