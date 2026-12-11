# Native equal-work corpus results

220 instance/seed groups, 1100 independently validated route plans. Every group shares the cold construction, repair and initial local optimum. Each arm starts with fresh search state and its own deterministic random streams. The stored RSS is the process peak for the five arms together. Shared and branch times are recorded separately.

| Set | Policy | Instances | Mean gap to pinned BKS | Paired cost improvement over baseline, % (95% interval) | Raw selector fallbacks / calls |
|---|---|---:|---:|---:|---:|
| X | baseline | 100 | 2.5369% | +0.0000 [+0.0000, +0.0000] | — |
| X | seed | 100 | 2.4697% | +0.0632 [-0.0130, +0.1386] | 198 / 6000 |
| X | pfd | 100 | 2.5911% | -0.0536 [-0.1324, +0.0289] | 337 / 6000 |
| X | ddd | 100 | 2.5788% | -0.0429 [-0.1313, +0.0431] | 0 / 6000 |
| X | en | 100 | 2.6418% | -0.1043 [-0.1873, -0.0247] | 0 / 6000 |
| AGS | baseline | 10 | 9.4895% | +0.0000 [+0.0000, +0.0000] | — |
| AGS | seed | 10 | 9.5446% | -0.0507 [-0.1941, +0.0863] | 0 / 200 |
| AGS | pfd | 10 | 9.6130% | -0.1129 [-0.2070, -0.0275] | 0 / 200 |
| AGS | ddd | 10 | 9.6063% | -0.1073 [-0.1959, -0.0207] | 0 / 200 |
| AGS | en | 10 | 9.6048% | -0.1052 [-0.1874, -0.0285] | 0 / 200 |
| paper_design | baseline | 10 | 3.4424% | +0.0000 [+0.0000, +0.0000] | — |
| paper_design | seed | 10 | 3.3218% | +0.1147 [-0.0100, +0.2362] | 11 / 600 |
| paper_design | pfd | 10 | 3.4278% | +0.0136 [-0.1594, +0.1829] | 21 / 600 |
| paper_design | ddd | 10 | 3.4712% | -0.0303 [-0.2936, +0.2098] | 0 / 600 |
| paper_design | en | 10 | 3.5475% | -0.1050 [-0.3777, +0.1606] | 0 / 600 |
| independent | baseline | 90 | 2.4363% | +0.0000 [+0.0000, +0.0000] | — |
| independent | seed | 90 | 2.3751% | +0.0575 [-0.0253, +0.1428] | 187 / 5400 |
| independent | pfd | 90 | 2.4981% | -0.0611 [-0.1452, +0.0319] | 316 / 5400 |
| independent | ddd | 90 | 2.4797% | -0.0443 [-0.1384, +0.0485] | 0 / 5400 |
| independent | en | 90 | 2.5411% | -0.1043 [-0.1890, -0.0186] | 0 / 5400 |

Positive paired improvement means lower route cost. Replicates are averaged within instance before a deterministic 4,000-sample paired instance bootstrap. X includes both paper-design and independent subsets. AGS contains ten instances. The June 2026 BKS values and rounding rules are in manifest.csv. These short runs do not reproduce the paper’s long time budgets. The JSON gzip files include every route for independent audit.
