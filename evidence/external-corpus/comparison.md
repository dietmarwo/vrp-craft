# External equal-iteration comparisons

One seed (17) per instance. The comparison uses the verified native AILS-II baseline on the identical input and budget. Positive percentages indicate a lower external cost. Intervals resample matched instances 4,000 times. Unavailable outcomes remain in the denominator. HGS and AILS iterations perform different work; use the timed routine for latency comparisons.

| Set | External solver | Checked / scheduled | No feasible | Timeout | Memory limit | Other failures | Cheaper / tied / dearer | Mean gain vs native, % [95% interval] |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| AGS | hgs | 1/10 | 0 | 5 | 4 | 0 | 1/0/0 | +1.8759 (one pair) |
| AGS | java-baseline | 10/10 | 0 | 0 | 0 | 0 | 0/10/0 | +0.0000 [+0.0000, +0.0000] |
| X | hgs | 96/100 | 4 | 0 | 0 | 0 | 41/0/55 | -0.1409 [-0.2632, -0.0233] |
| X | java-baseline | 100/100 | 0 | 0 | 0 | 0 | 0/100/0 | +0.0000 [+0.0000, +0.0000] |

X uses 30 iterations, a 180-second watchdog and a 2,048 MiB per-trial envelope. AGS uses ten iterations, a 420-second watchdog and a 5,120 MiB Java envelope. The AGS HGS run uses a 60-second watchdog and 1,536 MiB envelope. Four dense-matrix HGS cases exceeded the configured launch estimate. Timeout is a run limit, not a proof of infeasibility. Only verified routes contribute to cost statistics. Historical wait4 measurements can include the Python launcher's inherited RSS floor. Use evidence/pristine and the routine RSS rerun for direct per-process memory comparisons.
