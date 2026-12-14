# Packing and publication benchmark

144 recorded trials. Paired comparisons match day, case, group, start, fleet rule, solver seed, repeat, deadline, and thread count. A success is an independently verified plan strictly before the external deadline.

[Paired cases and diagnostics](regressions.csv) contains 0 coverage losses, 32 rescues, 20 cost regression records, 0 missing trial records, and 0 complete feasible blocks missed by every arm. Rescued rows include reference costs when supplied.

Safety diagnostics cover 0 trials with invalid output, 0 unexpected proofs, 0 timely plans on impossible controls, 0 unexpected exits, and 0 trials with reported late events.

## Primary packing comparison

Tight cold at-most fleets at 1,000 ms on one thread. C versus B is the primary comparison. C versus A provides the unchanged-policy comparison. The coverage difference averages repeats within seeds and seeds within days. The 95% percentile interval resamples whole days 10,000 times using analysis seed 63001.

No primary observations.

## Paired timely coverage

| Stratum | Pair | Pairs | Incomplete pairs | Candidate timely | Control timely | Capped first latency saved (ms) | Both | Candidate only | Control only | Neither |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| public · cold · at most · 1000 ms · 1T | C vs B | 12 | 0 | 12/12 (100%) | 9/12 (75%) | 282.953737 | 9 | 3 | 0 | 0 |
| public · cold · at most · 1000 ms · 1T | C vs A | 12 | 0 | 12/12 (100%) | 4/12 (33.333333%) | 632.66134 | 4 | 8 | 0 | 0 |
| public · cold · at most · 1000 ms · 8T | C vs B | 12 | 0 | 12/12 (100%) | 12/12 (100%) | 93.930395 | 12 | 0 | 0 | 0 |
| public · cold · at most · 1000 ms · 8T | C vs A | 12 | 0 | 12/12 (100%) | 7/12 (58.333333%) | 387.437314 | 7 | 5 | 0 | 0 |
| public · cold · at most · 5000 ms · 1T | C vs B | 12 | 0 | 12/12 (100%) | 9/12 (75%) | 1284.997613 | 9 | 3 | 0 | 0 |
| public · cold · at most · 5000 ms · 1T | C vs A | 12 | 0 | 12/12 (100%) | 4/12 (33.333333%) | 3295.447521 | 4 | 8 | 0 | 0 |
| public · cold · at most · 5000 ms · 8T | C vs B | 12 | 0 | 12/12 (100%) | 12/12 (100%) | 94.273945 | 12 | 0 | 0 | 0 |
| public · cold · at most · 5000 ms · 8T | C vs A | 12 | 0 | 12/12 (100%) | 7/12 (58.333333%) | 2054.996459 | 7 | 5 | 0 | 0 |

## Timely coverage and first-plan latency by arm

Misses are right-censored at the cutoff. Capped means use the deadline for each miss. Success percentiles use only timely verifications.

| Stratum | Arm | Timely | Normal exit available | Proofs | Invalid events | Late events | Censored | Capped mean (ms) | Success p50 (ms) | Success p95 (ms) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| public · cold · at most · 1000 ms · 1T | A | 4/12 (33.333333%) | 4 | 0 | 0 | 0 | 8 | 690.413055 | 80.366467 | 87.531232 |
| public · cold · at most · 1000 ms · 1T | B | 9/12 (75%) | 9 | 0 | 0 | 0 | 3 | 340.705451 | 76.218814 | 435.735999 |
| public · cold · at most · 1000 ms · 1T | C | 12/12 (100%) | 12 | 0 | 0 | 0 | 0 | 57.751715 | 76.011592 | 86.768275 |
| public · cold · at most · 1000 ms · 8T | A | 7/12 (58.333333%) | 7 | 0 | 0 | 0 | 5 | 450.892505 | 82.35389 | 96.213047 |
| public · cold · at most · 1000 ms · 8T | B | 12/12 (100%) | 12 | 0 | 0 | 0 | 0 | 157.385587 | 79.581884 | 591.920426 |
| public · cold · at most · 1000 ms · 8T | C | 12/12 (100%) | 11 | 0 | 0 | 0 | 0 | 63.455191 | 83.960294 | 92.39162 |
| public · cold · at most · 5000 ms · 1T | A | 4/12 (33.333333%) | 4 | 0 | 0 | 0 | 8 | 3355.497671 | 72.416249 | 89.193181 |
| public · cold · at most · 5000 ms · 1T | B | 9/12 (75%) | 9 | 0 | 0 | 0 | 3 | 1345.047763 | 79.966483 | 463.901055 |
| public · cold · at most · 5000 ms · 1T | C | 12/12 (100%) | 11 | 0 | 0 | 0 | 0 | 60.05015 | 75.717339 | 97.652893 |
| public · cold · at most · 5000 ms · 8T | A | 7/12 (58.333333%) | 7 | 0 | 0 | 0 | 5 | 2114.604167 | 68.304678 | 94.301113 |
| public · cold · at most · 5000 ms · 8T | B | 12/12 (100%) | 9 | 0 | 0 | 0 | 0 | 153.881654 | 77.890028 | 562.038468 |
| public · cold · at most · 5000 ms · 8T | C | 12/12 (100%) | 12 | 0 | 0 | 0 | 0 | 59.607709 | 75.248882 | 90.485747 |

## Feasible days missed by every arm

A day is missed when no arm in the indicated complete blocks finds a plan. The final column uses days whose observed blocks were all complete.

| Stratum | Arms | Observed blocks | Complete blocks | Missed days with complete blocks | Missed days with all blocks complete |
| --- | --- | --- | --- | --- | --- |
| public · cold · at most · 1000 ms · 1T | A/B/C | 12 | 12 | 0/4 | 0/4 |
| public · cold · at most · 1000 ms · 8T | A/B/C | 12 | 12 | 0/4 | 0/4 |
| public · cold · at most · 5000 ms · 1T | A/B/C | 12 | 12 | 0/4 | 0/4 |
| public · cold · at most · 5000 ms · 8T | A/B/C | 12 | 12 | 0/4 | 0/4 |

## Paired route cost on common successes

Positive savings favor the candidate. A/B/C uses only blocks with timely plans from all three packing arms. Review triggers are a mean cost increase above 1% or any single increase above 5%. The CSV lists every paired increase and flags each over 5%.

| Stratum | Pair | Scope | Cost | Common | W/T/L | Median candidate / control | Mean / median saving (%) | Worst increase (%) | Zero control n / mean saving / worst increase (cost units) | Cost trigger |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| public · cold · at most · 1000 ms · 1T | C vs B | paired | first | 9 | 5/4/0 | 210051 / 294869 | 13.687984 / 20.17299 | — | 0 / — / — | — |
| public · cold · at most · 1000 ms · 1T | C vs B | A/B/C | first | 4 | 0/4/0 | 295072.5 / 295072.5 | 0 / 0 | — | 0 / — / — | — |
| public · cold · at most · 1000 ms · 1T | C vs B | paired | final | 9 | 6/0/3 | 161442 / 161170 | 3.657738 / 0.139476 | 0.466916 | 0 / — / — | — |
| public · cold · at most · 1000 ms · 1T | C vs B | A/B/C | final | 4 | 2/0/2 | 161733 / 161220.5 | -0.121721 / -0.079723 | 0.466916 | 0 / — / — | — |
| public · cold · at most · 1000 ms · 1T | C vs A | paired | first | 4 | 0/4/0 | 295072.5 / 295072.5 | 0 / 0 | — | 0 / — / — | — |
| public · cold · at most · 1000 ms · 1T | C vs A | A/B/C | first | 4 | 0/4/0 | 295072.5 / 295072.5 | 0 / 0 | — | 0 / — / — | — |
| public · cold · at most · 1000 ms · 1T | C vs A | paired | final | 4 | 1/0/3 | 161733 / 161302.5 | -0.155907 / -0.044498 | 0.582922 | 0 / — / — | — |
| public · cold · at most · 1000 ms · 1T | C vs A | A/B/C | final | 4 | 1/0/3 | 161733 / 161302.5 | -0.155907 / -0.044498 | 0.582922 | 0 / — / — | — |
| public · cold · at most · 1000 ms · 8T | C vs B | paired | first | 12 | 6/5/1 | 226250 / 277289 | 9.568914 / 0.301137 | 9.072381 | 0 / — / — | Review |
| public · cold · at most · 1000 ms · 8T | C vs B | A/B/C | first | 7 | 1/5/1 | 227199 / 231890 | 2.291125 / 0 | 9.072381 | 0 / — / — | Review |
| public · cold · at most · 1000 ms · 8T | C vs B | paired | final | 12 | 11/0/1 | 175818.5 / 175838 | 2.338159 / 1.473449 | 0.001048 | 0 / — / — | — |
| public · cold · at most · 1000 ms · 8T | C vs B | A/B/C | final | 7 | 6/0/1 | 160639 / 160694 | 1.688334 / 0.153793 | 0.001048 | 0 / — / — | — |
| public · cold · at most · 1000 ms · 8T | C vs A | paired | first | 7 | 0/7/0 | 227199 / 227199 | 0 / 0 | — | 0 / — / — | — |
| public · cold · at most · 1000 ms · 8T | C vs A | A/B/C | first | 7 | 0/7/0 | 227199 / 227199 | 0 / 0 | — | 0 / — / — | — |
| public · cold · at most · 1000 ms · 8T | C vs A | paired | final | 7 | 4/0/3 | 160639 / 160411 | 5.157564 / 0.159047 | 0.223131 | 0 / — / — | — |
| public · cold · at most · 1000 ms · 8T | C vs A | A/B/C | final | 7 | 4/0/3 | 160639 / 160411 | 5.157564 / 0.159047 | 0.223131 | 0 / — / — | — |
| public · cold · at most · 5000 ms · 1T | C vs B | paired | first | 9 | 5/4/0 | 210051 / 294869 | 13.687984 / 20.17299 | — | 0 / — / — | — |
| public · cold · at most · 5000 ms · 1T | C vs B | A/B/C | first | 4 | 0/4/0 | 295072.5 / 295072.5 | 0 / 0 | — | 0 / — / — | — |
| public · cold · at most · 5000 ms · 1T | C vs B | paired | final | 9 | 6/0/3 | 159359 / 159326 | 1.496686 / 0.036409 | 0.042052 | 0 / — / — | — |
| public · cold · at most · 5000 ms · 1T | C vs B | A/B/C | final | 4 | 2/0/2 | 159376 / 159347 | -0.009176 / -0.01553 | 0.042052 | 0 / — / — | — |
| public · cold · at most · 5000 ms · 1T | C vs A | paired | first | 4 | 0/4/0 | 295072.5 / 295072.5 | 0 / 0 | — | 0 / — / — | — |
| public · cold · at most · 5000 ms · 1T | C vs A | A/B/C | first | 4 | 0/4/0 | 295072.5 / 295072.5 | 0 / 0 | — | 0 / — / — | — |
| public · cold · at most · 5000 ms · 1T | C vs A | paired | final | 4 | 1/0/3 | 159376 / 159432 | -0.005815 / -0.038294 | 0.109678 | 0 / — / — | — |
| public · cold · at most · 5000 ms · 1T | C vs A | A/B/C | final | 4 | 1/0/3 | 159376 / 159432 | -0.005815 / -0.038294 | 0.109678 | 0 / — / — | — |
| public · cold · at most · 5000 ms · 8T | C vs B | paired | first | 12 | 6/6/0 | 223154 / 242444.5 | 9.715795 / 0.965695 | — | 0 / — / — | — |
| public · cold · at most · 5000 ms · 8T | C vs B | A/B/C | first | 7 | 1/6/0 | 225301 / 225301 | 2.523367 / 0 | — | 0 / — / — | — |
| public · cold · at most · 5000 ms · 8T | C vs B | paired | final | 12 | 10/0/2 | 174900 / 174973.5 | 0.518767 / 0.045455 | 0.794795 | 0 / — / — | — |
| public · cold · at most · 5000 ms · 8T | C vs B | A/B/C | final | 7 | 5/0/2 | 159199 / 159191 | 0.462091 / 0.022034 | 0.794795 | 0 / — / — | — |
| public · cold · at most · 5000 ms · 8T | C vs A | paired | first | 7 | 2/5/0 | 225301 / 225301 | 2.762367 / 0 | — | 0 / — / — | — |
| public · cold · at most · 5000 ms · 8T | C vs A | A/B/C | first | 7 | 2/5/0 | 225301 / 225301 | 2.762367 / 0 | — | 0 / — / — | — |
| public · cold · at most · 5000 ms · 8T | C vs A | paired | final | 7 | 6/0/1 | 159199 / 159168 | 1.040471 / 0.08284 | 0.052146 | 0 / — / — | — |
| public · cold · at most · 5000 ms · 8T | C vs A | A/B/C | final | 7 | 6/0/1 | 159199 / 159168 | 1.040471 / 0.08284 | 0.052146 | 0 / — / — | — |

## Resource use

| Stratum | Arm | Trials with packing | Packing passes p50 | Peak RSS p50 (KiB) | CPU p50 (s) | Elapsed p50 (ms) |
| --- | --- | --- | --- | --- | --- | --- |
| public · cold · at most · 1000 ms · 1T | A | 0/12 (0%) | 0 | 51868 | 0.079956 | 84.900681 |
| public · cold · at most · 1000 ms · 1T | B | 0/12 (0%) | 0 | 51868 | 0.992179 | 994.902607 |
| public · cold · at most · 1000 ms · 1T | C | 8/12 (66.666667%) | 1 | 51868 | 0.992387 | 995.23525 |
| public · cold · at most · 1000 ms · 8T | A | 0/12 (0%) | 0 | 51778 | 1.18604 | 995.051048 |
| public · cold · at most · 1000 ms · 8T | B | 0/12 (0%) | 0 | 51778 | 7.771021 | 996.708803 |
| public · cold · at most · 1000 ms · 8T | C | 9/12 (75%) | 11 | 51778 | 7.735965 | 996.874003 |
| public · cold · at most · 5000 ms · 1T | A | 0/12 (0%) | 0 | 51834 | 0.079378 | 82.026761 |
| public · cold · at most · 5000 ms · 1T | B | 0/12 (0%) | 0 | 51818 | 4.970047 | 4995.318756 |
| public · cold · at most · 5000 ms · 1T | C | 8/12 (66.666667%) | 1 | 51834 | 4.970547 | 4995.625422 |
| public · cold · at most · 5000 ms · 8T | A | 0/12 (0%) | 0 | 51868 | 5.194958 | 4995.153658 |
| public · cold · at most · 5000 ms · 8T | B | 0/12 (0%) | 0 | 51868 | 39.637142 | 4996.954708 |
| public · cold · at most · 5000 ms · 8T | C | 9/12 (75%) | 11 | 51868 | 39.589824 | 4996.673133 |
