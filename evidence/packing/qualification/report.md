# Packing and publication benchmark

5472 recorded trials. Paired comparisons match day, case, group, start, fleet rule, solver seed, repeat, deadline, and thread count. A success is an independently verified plan strictly before the external deadline.

[Paired cases and diagnostics](regressions.csv) contains 0 coverage losses, 697 rescues, 930 cost regression records, 0 missing trial records, and 0 complete feasible blocks missed by every arm. Rescued rows include reference costs when supplied.

Safety diagnostics cover 0 trials with invalid output, 0 unexpected proofs, 0 timely plans on impossible controls, 0 unexpected exits, and 1 trials with reported late events.

## Primary packing comparison

Tight cold at-most fleets at 1,000 ms on one thread. C versus B is the primary comparison. C versus A provides the unchanged-policy comparison. The coverage difference averages repeats within seeds and seeds within days. The 95% percentile interval resamples whole days 10,000 times using analysis seed 63001.

| Pair | Pairs | Days | Both | C only | Control only | Neither | Difference (pp) | 95% interval (pp) | Discordant days |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| C vs B | 144 | 48 | 103 | 41 | 0 | 0 | 28.472222 | 16.666667 to 41.666667 | 14 |
| C vs A | 144 | 48 | 89 | 55 | 0 | 0 | 38.194444 | 25 to 52.083333 | 19 |

## Paired timely coverage

| Stratum | Pair | Pairs | Incomplete pairs | Candidate timely | Control timely | Capped first latency saved (ms) | Both | Candidate only | Control only | Neither |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| impossible · cold · at most · 1000 ms · 1T | C vs B | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · at most · 1000 ms · 1T | C vs A | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · at most · 1000 ms · 8T | C vs B | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · at most · 1000 ms · 8T | C vs A | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · at most · 5000 ms · 1T | C vs B | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · at most · 5000 ms · 1T | C vs A | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · at most · 5000 ms · 8T | C vs B | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · at most · 5000 ms · 8T | C vs A | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · exact · 1000 ms · 1T | C vs B | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · exact · 1000 ms · 1T | C vs A | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · exact · 1000 ms · 8T | C vs B | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · exact · 1000 ms · 8T | C vs A | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · exact · 5000 ms · 1T | C vs B | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · exact · 5000 ms · 1T | C vs A | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · exact · 5000 ms · 8T | C vs B | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| impossible · cold · exact · 5000 ms · 8T | C vs A | 12 | 0 | 0/12 (0%) | 0/12 (0%) | 0 | 0 | 0 | 0 | 12 |
| loose · cold · at most · 1000 ms · 1T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.140593 | 36 | 0 | 0 | 0 |
| loose · cold · at most · 1000 ms · 1T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.176135 | 36 | 0 | 0 | 0 |
| loose · cold · at most · 1000 ms · 8T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.792944 | 36 | 0 | 0 | 0 |
| loose · cold · at most · 1000 ms · 8T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.138192 | 36 | 0 | 0 | 0 |
| loose · cold · at most · 5000 ms · 1T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 1.066427 | 36 | 0 | 0 | 0 |
| loose · cold · at most · 5000 ms · 1T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.927764 | 36 | 0 | 0 | 0 |
| loose · cold · at most · 5000 ms · 8T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.367228 | 36 | 0 | 0 | 0 |
| loose · cold · at most · 5000 ms · 8T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.109093 | 36 | 0 | 0 | 0 |
| loose · cold · exact · 1000 ms · 1T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.018155 | 36 | 0 | 0 | 0 |
| loose · cold · exact · 1000 ms · 1T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.294555 | 36 | 0 | 0 | 0 |
| loose · cold · exact · 1000 ms · 8T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.18433 | 36 | 0 | 0 | 0 |
| loose · cold · exact · 1000 ms · 8T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.055958 | 36 | 0 | 0 | 0 |
| loose · cold · exact · 5000 ms · 1T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.249155 | 36 | 0 | 0 | 0 |
| loose · cold · exact · 5000 ms · 1T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.094885 | 36 | 0 | 0 | 0 |
| loose · cold · exact · 5000 ms · 8T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.139968 | 36 | 0 | 0 | 0 |
| loose · cold · exact · 5000 ms · 8T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.090724 | 36 | 0 | 0 | 0 |
| tight · cold · at most · 1000 ms · 1T | C vs B | 144 | 0 | 144/144 (100%) | 103/144 (71.527778%) | 298.742575 | 103 | 41 | 0 | 0 |
| tight · cold · at most · 1000 ms · 1T | C vs A | 144 | 0 | 144/144 (100%) | 89/144 (61.805556%) | 373.314503 | 89 | 55 | 0 | 0 |
| tight · cold · at most · 1000 ms · 8T | C vs B | 144 | 0 | 144/144 (100%) | 111/144 (77.083333%) | 236.243619 | 111 | 33 | 0 | 0 |
| tight · cold · at most · 1000 ms · 8T | C vs A | 144 | 0 | 144/144 (100%) | 96/144 (66.666667%) | 324.883204 | 96 | 48 | 0 | 0 |
| tight · cold · at most · 5000 ms · 1T | C vs B | 144 | 0 | 144/144 (100%) | 108/144 (75%) | 1366.045043 | 108 | 36 | 0 | 0 |
| tight · cold · at most · 5000 ms · 1T | C vs A | 144 | 0 | 144/144 (100%) | 89/144 (61.805556%) | 1900.587422 | 89 | 55 | 0 | 0 |
| tight · cold · at most · 5000 ms · 8T | C vs B | 144 | 0 | 144/144 (100%) | 112/144 (77.777778%) | 1138.946975 | 112 | 32 | 0 | 0 |
| tight · cold · at most · 5000 ms · 8T | C vs A | 144 | 0 | 144/144 (100%) | 96/144 (66.666667%) | 1658.867677 | 96 | 48 | 0 | 0 |
| tight · cold · exact · 1000 ms · 1T | C vs B | 144 | 0 | 144/144 (100%) | 102/144 (70.833333%) | 298.679101 | 102 | 42 | 0 | 0 |
| tight · cold · exact · 1000 ms · 1T | C vs A | 144 | 0 | 144/144 (100%) | 89/144 (61.805556%) | 372.556045 | 89 | 55 | 0 | 0 |
| tight · cold · exact · 1000 ms · 8T | C vs B | 144 | 0 | 144/144 (100%) | 111/144 (77.083333%) | 237.057305 | 111 | 33 | 0 | 0 |
| tight · cold · exact · 1000 ms · 8T | C vs A | 144 | 0 | 144/144 (100%) | 96/144 (66.666667%) | 325.067503 | 96 | 48 | 0 | 0 |
| tight · cold · exact · 5000 ms · 1T | C vs B | 144 | 0 | 144/144 (100%) | 108/144 (75%) | 1366.491714 | 108 | 36 | 0 | 0 |
| tight · cold · exact · 5000 ms · 1T | C vs A | 144 | 0 | 144/144 (100%) | 89/144 (61.805556%) | 1900.320895 | 89 | 55 | 0 | 0 |
| tight · cold · exact · 5000 ms · 8T | C vs B | 144 | 0 | 144/144 (100%) | 112/144 (77.777778%) | 1139.269719 | 112 | 32 | 0 | 0 |
| tight · cold · exact · 5000 ms · 8T | C vs A | 144 | 0 | 144/144 (100%) | 96/144 (66.666667%) | 1658.80599 | 96 | 48 | 0 | 0 |
| tight · warm · at most · 1000 ms · 1T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.948945 | 36 | 0 | 0 | 0 |
| tight · warm · at most · 1000 ms · 1T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.015028 | 36 | 0 | 0 | 0 |
| tight · warm · at most · 1000 ms · 8T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.310402 | 36 | 0 | 0 | 0 |
| tight · warm · at most · 1000 ms · 8T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.045614 | 36 | 0 | 0 | 0 |
| tight · warm · at most · 5000 ms · 1T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.456925 | 36 | 0 | 0 | 0 |
| tight · warm · at most · 5000 ms · 1T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.3079 | 36 | 0 | 0 | 0 |
| tight · warm · at most · 5000 ms · 8T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -1.027436 | 36 | 0 | 0 | 0 |
| tight · warm · at most · 5000 ms · 8T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -1.063432 | 36 | 0 | 0 | 0 |
| tight · warm · exact · 1000 ms · 1T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.113185 | 36 | 0 | 0 | 0 |
| tight · warm · exact · 1000 ms · 1T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.202557 | 36 | 0 | 0 | 0 |
| tight · warm · exact · 1000 ms · 8T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -1.344858 | 36 | 0 | 0 | 0 |
| tight · warm · exact · 1000 ms · 8T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.645306 | 36 | 0 | 0 | 0 |
| tight · warm · exact · 5000 ms · 1T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.299588 | 36 | 0 | 0 | 0 |
| tight · warm · exact · 5000 ms · 1T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.616054 | 36 | 0 | 0 | 0 |
| tight · warm · exact · 5000 ms · 8T | C vs B | 36 | 0 | 36/36 (100%) | 36/36 (100%) | 0.033315 | 36 | 0 | 0 | 0 |
| tight · warm · exact · 5000 ms · 8T | C vs A | 36 | 0 | 36/36 (100%) | 36/36 (100%) | -0.155224 | 36 | 0 | 0 | 0 |

## Timely coverage and first-plan latency by arm

Misses are right-censored at the cutoff. Capped means use the deadline for each miss. Success percentiles use only timely verifications.

| Stratum | Arm | Timely | Normal exit available | Proofs | Invalid events | Late events | Censored | Capped mean (ms) | Success p50 (ms) | Success p95 (ms) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| impossible · cold · at most · 1000 ms · 1T | A | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · at most · 1000 ms · 1T | B | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · at most · 1000 ms · 1T | C | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · at most · 1000 ms · 8T | A | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · at most · 1000 ms · 8T | B | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · at most · 1000 ms · 8T | C | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · at most · 5000 ms · 1T | A | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · at most · 5000 ms · 1T | B | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · at most · 5000 ms · 1T | C | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · at most · 5000 ms · 8T | A | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · at most · 5000 ms · 8T | B | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · at most · 5000 ms · 8T | C | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · exact · 1000 ms · 1T | A | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · exact · 1000 ms · 1T | B | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · exact · 1000 ms · 1T | C | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · exact · 1000 ms · 8T | A | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · exact · 1000 ms · 8T | B | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · exact · 1000 ms · 8T | C | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 1000 | — | — |
| impossible · cold · exact · 5000 ms · 1T | A | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · exact · 5000 ms · 1T | B | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · exact · 5000 ms · 1T | C | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · exact · 5000 ms · 8T | A | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · exact · 5000 ms · 8T | B | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| impossible · cold · exact · 5000 ms · 8T | C | 0/12 (0%) | 0 | 6 | 0 | 0 | 12 | 5000 | — | — |
| loose · cold · at most · 1000 ms · 1T | A | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 9.266427 | 7.289658 | 15.317501 |
| loose · cold · at most · 1000 ms · 1T | B | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 9.583155 | 7.448227 | 17.482919 |
| loose · cold · at most · 1000 ms · 1T | C | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 9.442562 | 7.531624 | 15.711181 |
| loose · cold · at most · 1000 ms · 8T | A | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 12.179041 | 8.597264 | 24.482531 |
| loose · cold · at most · 1000 ms · 8T | B | 36/36 (100%) | 32 | 0 | 0 | 0 | 0 | 11.524289 | 9.800728 | 21.974865 |
| loose · cold · at most · 1000 ms · 8T | C | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 12.317233 | 9.685578 | 24.308007 |
| loose · cold · at most · 5000 ms · 1T | A | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 10.470771 | 7.303815 | 20.673299 |
| loose · cold · at most · 5000 ms · 1T | B | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 10.609434 | 8.041156 | 20.324619 |
| loose · cold · at most · 5000 ms · 1T | C | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 9.543007 | 7.434773 | 15.021772 |
| loose · cold · at most · 5000 ms · 8T | A | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 11.050598 | 8.988005 | 21.548672 |
| loose · cold · at most · 5000 ms · 8T | B | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 10.792463 | 8.762038 | 17.710846 |
| loose · cold · at most · 5000 ms · 8T | C | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 11.159691 | 8.436349 | 22.07837 |
| loose · cold · exact · 1000 ms · 1T | A | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 9.966732 | 7.443045 | 18.6483 |
| loose · cold · exact · 1000 ms · 1T | B | 36/36 (100%) | 33 | 0 | 0 | 0 | 0 | 9.690333 | 7.408627 | 16.930508 |
| loose · cold · exact · 1000 ms · 1T | C | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 9.672177 | 7.096616 | 18.302488 |
| loose · cold · exact · 1000 ms · 8T | A | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 11.758719 | 8.755377 | 22.987199 |
| loose · cold · exact · 1000 ms · 8T | B | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 11.518431 | 9.895732 | 21.538923 |
| loose · cold · exact · 1000 ms · 8T | C | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 11.702761 | 9.348042 | 22.655786 |
| loose · cold · exact · 5000 ms · 1T | A | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 10.251862 | 7.617599 | 19.450213 |
| loose · cold · exact · 5000 ms · 1T | B | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 9.907823 | 7.863051 | 17.927374 |
| loose · cold · exact · 5000 ms · 1T | C | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 10.156978 | 7.848278 | 19.144392 |
| loose · cold · exact · 5000 ms · 8T | A | 36/36 (100%) | 32 | 0 | 0 | 0 | 0 | 11.948094 | 9.889982 | 23.168668 |
| loose · cold · exact · 5000 ms · 8T | B | 36/36 (100%) | 33 | 0 | 0 | 0 | 0 | 11.997338 | 9.668726 | 22.31938 |
| loose · cold · exact · 5000 ms · 8T | C | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 11.85737 | 8.943462 | 21.966375 |
| tight · cold · at most · 1000 ms · 1T | A | 89/144 (61.805556%) | 86 | 0 | 0 | 0 | 55 | 388.796632 | 8.286814 | 21.739147 |
| tight · cold · at most · 1000 ms · 1T | B | 103/144 (71.527778%) | 97 | 0 | 0 | 0 | 41 | 314.224704 | 9.377445 | 182.91473 |
| tight · cold · at most · 1000 ms · 1T | C | 144/144 (100%) | 135 | 0 | 0 | 0 | 0 | 15.482129 | 12.74463 | 39.88553 |
| tight · cold · at most · 1000 ms · 8T | A | 96/144 (66.666667%) | 90 | 0 | 0 | 0 | 48 | 342.299639 | 10.400697 | 26.960642 |
| tight · cold · at most · 1000 ms · 8T | B | 111/144 (77.083333%) | 106 | 0 | 0 | 0 | 33 | 253.660054 | 11.379348 | 111.772694 |
| tight · cold · at most · 1000 ms · 8T | C | 144/144 (100%) | 130 | 0 | 0 | 0 | 0 | 17.416435 | 13.966355 | 40.178045 |
| tight · cold · at most · 5000 ms · 1T | A | 89/144 (61.805556%) | 89 | 0 | 0 | 0 | 55 | 1916.365171 | 8.169338 | 20.367532 |
| tight · cold · at most · 5000 ms · 1T | B | 108/144 (75%) | 107 | 0 | 0 | 0 | 36 | 1381.822792 | 9.209661 | 879.505445 |
| tight · cold · at most · 5000 ms · 1T | C | 144/144 (100%) | 144 | 0 | 0 | 0 | 0 | 15.77775 | 12.656327 | 39.088351 |
| tight · cold · at most · 5000 ms · 8T | A | 96/144 (66.666667%) | 95 | 0 | 0 | 0 | 48 | 1675.380947 | 10.371252 | 26.218752 |
| tight · cold · at most · 5000 ms · 8T | B | 112/144 (77.777778%) | 109 | 0 | 0 | 1 | 32 | 1155.460245 | 12.931629 | 177.209557 |
| tight · cold · at most · 5000 ms · 8T | C | 144/144 (100%) | 141 | 0 | 0 | 0 | 0 | 16.51327 | 12.839753 | 37.059586 |
| tight · cold · exact · 1000 ms · 1T | A | 89/144 (61.805556%) | 86 | 0 | 0 | 0 | 55 | 388.24007 | 8.101311 | 18.015758 |
| tight · cold · exact · 1000 ms · 1T | B | 102/144 (70.833333%) | 101 | 0 | 0 | 0 | 42 | 314.363126 | 8.907686 | 105.456172 |
| tight · cold · exact · 1000 ms · 1T | C | 144/144 (100%) | 139 | 0 | 0 | 0 | 0 | 15.684024 | 12.609034 | 43.577685 |
| tight · cold · exact · 1000 ms · 8T | A | 96/144 (66.666667%) | 91 | 0 | 0 | 0 | 48 | 342.133445 | 9.606876 | 25.673603 |
| tight · cold · exact · 1000 ms · 8T | B | 111/144 (77.083333%) | 105 | 0 | 0 | 0 | 33 | 254.123247 | 13.883195 | 99.940241 |
| tight · cold · exact · 1000 ms · 8T | C | 144/144 (100%) | 138 | 0 | 0 | 0 | 0 | 17.065942 | 13.443672 | 38.335272 |
| tight · cold · exact · 5000 ms · 1T | A | 89/144 (61.805556%) | 89 | 0 | 0 | 0 | 55 | 1916.348062 | 8.225109 | 19.927043 |
| tight · cold · exact · 5000 ms · 1T | B | 108/144 (75%) | 105 | 0 | 0 | 0 | 36 | 1382.518881 | 9.887365 | 903.132975 |
| tight · cold · exact · 5000 ms · 1T | C | 144/144 (100%) | 142 | 0 | 0 | 0 | 0 | 16.027167 | 12.518535 | 37.744003 |
| tight · cold · exact · 5000 ms · 8T | A | 96/144 (66.666667%) | 94 | 0 | 0 | 0 | 48 | 1675.130814 | 10.318893 | 23.084613 |
| tight · cold · exact · 5000 ms · 8T | B | 112/144 (77.777778%) | 112 | 0 | 0 | 0 | 32 | 1155.594542 | 12.149327 | 153.69629 |
| tight · cold · exact · 5000 ms · 8T | C | 144/144 (100%) | 140 | 0 | 0 | 0 | 0 | 16.324823 | 13.062316 | 37.252804 |
| tight · warm · at most · 1000 ms · 1T | A | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 9.561205 | 6.814357 | 18.873762 |
| tight · warm · at most · 1000 ms · 1T | B | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 10.525179 | 7.711687 | 20.078654 |
| tight · warm · at most · 1000 ms · 1T | C | 36/36 (100%) | 32 | 0 | 0 | 0 | 0 | 9.576233 | 7.241545 | 18.133234 |
| tight · warm · at most · 1000 ms · 8T | A | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 11.838686 | 9.296197 | 21.791423 |
| tight · warm · at most · 1000 ms · 8T | B | 36/36 (100%) | 33 | 0 | 0 | 0 | 0 | 12.194701 | 10.051009 | 22.689191 |
| tight · warm · at most · 1000 ms · 8T | C | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 11.8843 | 9.19432 | 22.490981 |
| tight · warm · at most · 5000 ms · 1T | A | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 9.848503 | 6.874666 | 19.284099 |
| tight · warm · at most · 5000 ms · 1T | B | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 9.997528 | 7.446891 | 20.360224 |
| tight · warm · at most · 5000 ms · 1T | C | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 9.540603 | 7.536688 | 18.441747 |
| tight · warm · at most · 5000 ms · 8T | A | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 10.404686 | 8.708395 | 15.839097 |
| tight · warm · at most · 5000 ms · 8T | B | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 10.440681 | 8.044611 | 16.777405 |
| tight · warm · at most · 5000 ms · 8T | C | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 11.468118 | 9.996468 | 20.649424 |
| tight · warm · exact · 1000 ms · 1T | A | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 9.674804 | 6.967375 | 18.786398 |
| tight · warm · exact · 1000 ms · 1T | B | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 9.359061 | 7.668638 | 16.154481 |
| tight · warm · exact · 1000 ms · 1T | C | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 9.472247 | 6.791959 | 20.272628 |
| tight · warm · exact · 1000 ms · 8T | A | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 11.551376 | 9.075591 | 21.369112 |
| tight · warm · exact · 1000 ms · 8T | B | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 10.851824 | 9.223256 | 20.612451 |
| tight · warm · exact · 1000 ms · 8T | C | 36/36 (100%) | 32 | 0 | 0 | 0 | 0 | 12.196682 | 9.625899 | 24.484875 |
| tight · warm · exact · 5000 ms · 1T | A | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 10.10883 | 8.114677 | 19.657871 |
| tight · warm · exact · 5000 ms · 1T | B | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 9.792364 | 7.696101 | 18.320093 |
| tight · warm · exact · 5000 ms · 1T | C | 36/36 (100%) | 36 | 0 | 0 | 0 | 0 | 9.492776 | 7.4074 | 18.488329 |
| tight · warm · exact · 5000 ms · 8T | A | 36/36 (100%) | 34 | 0 | 0 | 0 | 0 | 11.295063 | 8.869446 | 20.285027 |
| tight · warm · exact · 5000 ms · 8T | B | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 11.483603 | 8.372843 | 22.906267 |
| tight · warm · exact · 5000 ms · 8T | C | 36/36 (100%) | 35 | 0 | 0 | 0 | 0 | 11.450287 | 10.134083 | 18.849346 |

## Feasible days missed by every arm

A day is missed when no arm in the indicated complete blocks finds a plan. The final column uses days whose observed blocks were all complete.

| Stratum | Arms | Observed blocks | Complete blocks | Missed days with complete blocks | Missed days with all blocks complete |
| --- | --- | --- | --- | --- | --- |
| loose · cold · at most · 1000 ms · 1T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| loose · cold · at most · 1000 ms · 8T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| loose · cold · at most · 5000 ms · 1T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| loose · cold · at most · 5000 ms · 8T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| loose · cold · exact · 1000 ms · 1T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| loose · cold · exact · 1000 ms · 8T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| loose · cold · exact · 5000 ms · 1T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| loose · cold · exact · 5000 ms · 8T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| tight · cold · at most · 1000 ms · 1T | A/B/C | 144 | 144 | 0/48 | 0/48 |
| tight · cold · at most · 1000 ms · 8T | A/B/C | 144 | 144 | 0/48 | 0/48 |
| tight · cold · at most · 5000 ms · 1T | A/B/C | 144 | 144 | 0/48 | 0/48 |
| tight · cold · at most · 5000 ms · 8T | A/B/C | 144 | 144 | 0/48 | 0/48 |
| tight · cold · exact · 1000 ms · 1T | A/B/C | 144 | 144 | 0/48 | 0/48 |
| tight · cold · exact · 1000 ms · 8T | A/B/C | 144 | 144 | 0/48 | 0/48 |
| tight · cold · exact · 5000 ms · 1T | A/B/C | 144 | 144 | 0/48 | 0/48 |
| tight · cold · exact · 5000 ms · 8T | A/B/C | 144 | 144 | 0/48 | 0/48 |
| tight · warm · at most · 1000 ms · 1T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| tight · warm · at most · 1000 ms · 8T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| tight · warm · at most · 5000 ms · 1T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| tight · warm · at most · 5000 ms · 8T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| tight · warm · exact · 1000 ms · 1T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| tight · warm · exact · 1000 ms · 8T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| tight · warm · exact · 5000 ms · 1T | A/B/C | 36 | 36 | 0/12 | 0/12 |
| tight · warm · exact · 5000 ms · 8T | A/B/C | 36 | 36 | 0/12 | 0/12 |

## Paired route cost on common successes

Positive savings favor the candidate. A/B/C uses only blocks with timely plans from all three packing arms. Review triggers are a mean cost increase above 1% or any single increase above 5%. The CSV lists every paired increase and flags each over 5%.

| Stratum | Pair | Scope | Cost | Common | W/T/L | Median candidate / control | Mean / median saving (%) | Worst increase (%) | Zero control n / mean saving / worst increase (cost units) | Cost trigger |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| impossible · cold · at most · 1000 ms · 1T | C vs B | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 1T | C vs B | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 1T | C vs B | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 1T | C vs B | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 1T | C vs A | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 1T | C vs A | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 1T | C vs A | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 1T | C vs A | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 8T | C vs B | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 8T | C vs B | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 8T | C vs B | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 8T | C vs B | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 8T | C vs A | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 8T | C vs A | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 8T | C vs A | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 1000 ms · 8T | C vs A | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 1T | C vs B | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 1T | C vs B | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 1T | C vs B | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 1T | C vs B | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 1T | C vs A | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 1T | C vs A | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 1T | C vs A | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 1T | C vs A | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 8T | C vs B | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 8T | C vs B | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 8T | C vs B | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 8T | C vs B | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 8T | C vs A | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 8T | C vs A | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 8T | C vs A | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · at most · 5000 ms · 8T | C vs A | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 1T | C vs B | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 1T | C vs B | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 1T | C vs B | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 1T | C vs B | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 1T | C vs A | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 1T | C vs A | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 1T | C vs A | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 1T | C vs A | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 8T | C vs B | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 8T | C vs B | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 8T | C vs B | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 8T | C vs B | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 8T | C vs A | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 8T | C vs A | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 8T | C vs A | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 1000 ms · 8T | C vs A | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 1T | C vs B | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 1T | C vs B | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 1T | C vs B | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 1T | C vs B | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 1T | C vs A | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 1T | C vs A | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 1T | C vs A | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 1T | C vs A | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 8T | C vs B | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 8T | C vs B | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 8T | C vs B | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 8T | C vs B | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 8T | C vs A | paired | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 8T | C vs A | A/B/C | first | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 8T | C vs A | paired | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| impossible · cold · exact · 5000 ms · 8T | C vs A | A/B/C | final | 0 | 0/0/0 | — / — | — / — | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 1T | C vs B | paired | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 1T | C vs B | A/B/C | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 1T | C vs B | paired | final | 36 | 15/9/12 | 36013 / 36011.5 | 0.023991 / 0 | 0.34307 | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 1T | C vs B | A/B/C | final | 36 | 15/9/12 | 36013 / 36011.5 | 0.023991 / 0 | 0.34307 | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 1T | C vs A | paired | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 1T | C vs A | A/B/C | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 1T | C vs A | paired | final | 36 | 17/6/13 | 36013 / 36045 | 0.042958 / 0 | 0.329145 | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 1T | C vs A | A/B/C | final | 36 | 17/6/13 | 36013 / 36045 | 0.042958 / 0 | 0.329145 | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 8T | C vs B | paired | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 8T | C vs B | A/B/C | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 8T | C vs B | paired | final | 36 | 14/12/10 | 35946.5 / 35981 | 0.009483 / 0 | 0.251194 | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 8T | C vs B | A/B/C | final | 36 | 14/12/10 | 35946.5 / 35981 | 0.009483 / 0 | 0.251194 | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 8T | C vs A | paired | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 8T | C vs A | A/B/C | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 8T | C vs A | paired | final | 36 | 11/11/14 | 35946.5 / 35925.5 | -0.013617 / 0 | 0.462676 | 0 / — / — | — |
| loose · cold · at most · 1000 ms · 8T | C vs A | A/B/C | final | 36 | 11/11/14 | 35946.5 / 35925.5 | -0.013617 / 0 | 0.462676 | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 1T | C vs B | paired | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 1T | C vs B | A/B/C | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 1T | C vs B | paired | final | 36 | 15/10/11 | 35916 / 35915 | 0.007832 / 0 | 0.482859 | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 1T | C vs B | A/B/C | final | 36 | 15/10/11 | 35916 / 35915 | 0.007832 / 0 | 0.482859 | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 1T | C vs A | paired | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 1T | C vs A | A/B/C | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 1T | C vs A | paired | final | 36 | 10/10/16 | 35916 / 35924 | 0.004162 / 0 | 0.405507 | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 1T | C vs A | A/B/C | final | 36 | 10/10/16 | 35916 / 35924 | 0.004162 / 0 | 0.405507 | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 8T | C vs B | paired | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 8T | C vs B | A/B/C | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 8T | C vs B | paired | final | 36 | 11/15/10 | 35902.5 / 35903 | -0.003621 / 0 | 0.218826 | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 8T | C vs B | A/B/C | final | 36 | 11/15/10 | 35902.5 / 35903 | -0.003621 / 0 | 0.218826 | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 8T | C vs A | paired | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 8T | C vs A | A/B/C | first | 36 | 0/36/0 | 82940 / 82940 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 8T | C vs A | paired | final | 36 | 9/16/11 | 35902.5 / 35911 | 0.002581 / 0 | 0.100835 | 0 / — / — | — |
| loose · cold · at most · 5000 ms · 8T | C vs A | A/B/C | final | 36 | 9/16/11 | 35902.5 / 35911 | 0.002581 / 0 | 0.100835 | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 1T | C vs B | paired | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 1T | C vs B | A/B/C | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 1T | C vs B | paired | final | 36 | 20/7/9 | 37747.5 / 37767.5 | 0.051408 / 0.010367 | 0.230734 | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 1T | C vs B | A/B/C | final | 36 | 20/7/9 | 37747.5 / 37767.5 | 0.051408 / 0.010367 | 0.230734 | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 1T | C vs A | paired | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 1T | C vs A | A/B/C | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 1T | C vs A | paired | final | 36 | 18/7/11 | 37747.5 / 37814 | 0.050968 / 0.006555 | 0.230734 | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 1T | C vs A | A/B/C | final | 36 | 18/7/11 | 37747.5 / 37814 | 0.050968 / 0.006555 | 0.230734 | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 8T | C vs B | paired | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 8T | C vs B | A/B/C | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 8T | C vs B | paired | final | 36 | 19/7/10 | 37738.5 / 37729.5 | 0.015551 / 0.003537 | 0.204091 | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 8T | C vs B | A/B/C | final | 36 | 19/7/10 | 37738.5 / 37729.5 | 0.015551 / 0.003537 | 0.204091 | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 8T | C vs A | paired | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 8T | C vs A | A/B/C | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 8T | C vs A | paired | final | 36 | 18/9/9 | 37738.5 / 37748.5 | 0.011327 / 0.004177 | 0.204091 | 0 / — / — | — |
| loose · cold · exact · 1000 ms · 8T | C vs A | A/B/C | final | 36 | 18/9/9 | 37738.5 / 37748.5 | 0.011327 / 0.004177 | 0.204091 | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 1T | C vs B | paired | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 1T | C vs B | A/B/C | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 1T | C vs B | paired | final | 36 | 13/10/13 | 37806.5 / 37788 | -0.01263 / 0 | 0.483042 | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 1T | C vs B | A/B/C | final | 36 | 13/10/13 | 37806.5 / 37788 | -0.01263 / 0 | 0.483042 | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 1T | C vs A | paired | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 1T | C vs A | A/B/C | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 1T | C vs A | paired | final | 36 | 11/6/19 | 37806.5 / 37719.5 | -0.04926 / -0.003438 | 0.458181 | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 1T | C vs A | A/B/C | final | 36 | 11/6/19 | 37806.5 / 37719.5 | -0.04926 / -0.003438 | 0.458181 | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 8T | C vs B | paired | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 8T | C vs B | A/B/C | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 8T | C vs B | paired | final | 36 | 11/12/13 | 37704 / 37704 | -0.007401 / 0 | 0.153551 | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 8T | C vs B | A/B/C | final | 36 | 11/12/13 | 37704 / 37704 | -0.007401 / 0 | 0.153551 | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 8T | C vs A | paired | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 8T | C vs A | A/B/C | first | 36 | 0/36/0 | 84881 / 84881 | 0 / 0 | — | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 8T | C vs A | paired | final | 36 | 12/14/10 | 37704 / 37704 | 0.0019 / 0 | 0.104527 | 0 / — / — | — |
| loose · cold · exact · 5000 ms · 8T | C vs A | A/B/C | final | 36 | 12/14/10 | 37704 / 37704 | 0.0019 / 0 | 0.104527 | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 1T | C vs B | paired | first | 103 | 14/89/0 | 86942 / 93929 | 4.556642 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 1T | C vs B | A/B/C | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 1T | C vs B | paired | final | 103 | 58/18/27 | 43586 / 43707 | 2.848902 / 0.03443 | 0.67729 | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 1T | C vs B | A/B/C | final | 89 | 45/18/26 | 43586 / 43707 | 0.239572 / 0.01139 | 0.67729 | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 1T | C vs A | paired | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 1T | C vs A | A/B/C | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 1T | C vs A | paired | final | 89 | 37/22/30 | 43586 / 43601 | 0.064656 / 0 | 0.758143 | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 1T | C vs A | A/B/C | final | 89 | 37/22/30 | 43586 / 43601 | 0.064656 / 0 | 0.758143 | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 8T | C vs B | paired | first | 111 | 17/92/2 | 84797 / 88023 | 4.91989 / 0 | 7.98986 | 0 / — / — | Review |
| tight · cold · at most · 1000 ms · 8T | C vs B | A/B/C | first | 96 | 2/92/2 | 90976 / 93929 | 0.364029 / 0 | 7.98986 | 0 / — / — | Review |
| tight · cold · at most · 1000 ms · 8T | C vs B | paired | final | 111 | 53/20/38 | 42322 / 43176 | 4.140896 / 0 | 4.49617 | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 8T | C vs B | A/B/C | final | 96 | 38/20/38 | 43180 / 43157.5 | 1.134736 / 0 | 4.49617 | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 8T | C vs A | paired | first | 96 | 1/94/1 | 90976 / 93929 | 0.178674 / 0 | 29.84602 | 0 / — / — | Review |
| tight · cold · at most · 1000 ms · 8T | C vs A | A/B/C | first | 96 | 1/94/1 | 90976 / 93929 | 0.178674 / 0 | 29.84602 | 0 / — / — | Review |
| tight · cold · at most · 1000 ms · 8T | C vs A | paired | final | 96 | 48/16/32 | 43180 / 43173 | 1.395618 / 0.001231 | 4.49617 | 0 / — / — | — |
| tight · cold · at most · 1000 ms · 8T | C vs A | A/B/C | final | 96 | 48/16/32 | 43180 / 43173 | 1.395618 / 0.001231 | 4.49617 | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 1T | C vs B | paired | first | 108 | 19/89/0 | 85869.5 / 90976 | 5.705543 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 1T | C vs B | A/B/C | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 1T | C vs B | paired | final | 108 | 42/11/55 | 42823.5 / 42834.5 | 1.547013 / -0.007273 | 2.356947 | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 1T | C vs B | A/B/C | final | 89 | 31/11/47 | 43167 / 43156 | -0.060635 / -0.007454 | 2.356947 | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 1T | C vs A | paired | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 1T | C vs A | A/B/C | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 1T | C vs A | paired | final | 89 | 30/12/47 | 43167 / 43098 | -0.15721 / -0.022366 | 2.356947 | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 1T | C vs A | A/B/C | final | 89 | 30/12/47 | 43167 / 43098 | -0.15721 / -0.022366 | 2.356947 | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 8T | C vs B | paired | first | 112 | 18/93/1 | 84797 / 88023 | 5.099526 / 0 | 5.230693 | 0 / — / — | Review |
| tight · cold · at most · 5000 ms · 8T | C vs B | A/B/C | first | 96 | 3/93/0 | 90976 / 93929 | 0.734683 / 0 | — | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 8T | C vs B | paired | final | 112 | 56/19/37 | 42303.5 / 42307.5 | 1.762767 / 0.001182 | 1.212954 | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 8T | C vs B | A/B/C | final | 96 | 40/19/37 | 43150.5 / 43133.5 | 0.926101 / 0 | 1.212954 | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 8T | C vs A | paired | first | 96 | 1/93/2 | 90976 / 93929 | 0.404004 / 0 | 7.915777 | 0 / — / — | Review |
| tight · cold · at most · 5000 ms · 8T | C vs A | A/B/C | first | 96 | 1/93/2 | 90976 / 93929 | 0.404004 / 0 | 7.915777 | 0 / — / — | Review |
| tight · cold · at most · 5000 ms · 8T | C vs A | paired | final | 96 | 39/16/41 | 43150.5 / 43134 | 0.957773 / 0 | 0.868339 | 0 / — / — | — |
| tight · cold · at most · 5000 ms · 8T | C vs A | A/B/C | final | 96 | 39/16/41 | 43150.5 / 43134 | 0.957773 / 0 | 0.868339 | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 1T | C vs B | paired | first | 102 | 13/89/0 | 86942 / 90976 | 4.237287 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 1T | C vs B | A/B/C | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 1T | C vs B | paired | final | 102 | 44/20/38 | 43750 / 43768 | 2.906287 / 0 | 1.097002 | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 1T | C vs B | A/B/C | final | 89 | 31/20/38 | 43848 / 43848 | -0.011413 / 0 | 1.097002 | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 1T | C vs A | paired | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 1T | C vs A | A/B/C | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 1T | C vs A | paired | final | 89 | 35/17/37 | 43848 / 43848 | 0.012395 / 0 | 1.422153 | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 1T | C vs A | A/B/C | final | 89 | 35/17/37 | 43848 / 43848 | 0.012395 / 0 | 1.422153 | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 8T | C vs B | paired | first | 111 | 16/93/2 | 86942 / 88023 | 4.437753 / 0 | 25.241165 | 0 / — / — | Review |
| tight · cold · exact · 1000 ms · 8T | C vs B | A/B/C | first | 96 | 1/93/2 | 93929 / 93929 | -0.249809 / 0 | 25.241165 | 0 / — / — | Review |
| tight · cold · exact · 1000 ms · 8T | C vs B | paired | final | 111 | 50/19/42 | 42320 / 43224 | 4.101421 / 0 | 0.559387 | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 8T | C vs B | A/B/C | final | 96 | 35/19/42 | 43198 / 43223.5 | 1.037375 / 0 | 0.559387 | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 8T | C vs A | paired | first | 96 | 2/92/2 | 93929 / 93929 | -0.057388 / 0 | 25.241165 | 0 / — / — | Review |
| tight · cold · exact · 1000 ms · 8T | C vs A | A/B/C | first | 96 | 2/92/2 | 93929 / 93929 | -0.057388 / 0 | 25.241165 | 0 / — / — | Review |
| tight · cold · exact · 1000 ms · 8T | C vs A | paired | final | 96 | 42/23/31 | 43198 / 43214.5 | 1.400812 / 0 | 0.766515 | 0 / — / — | — |
| tight · cold · exact · 1000 ms · 8T | C vs A | A/B/C | final | 96 | 42/23/31 | 43198 / 43214.5 | 1.400812 / 0 | 0.766515 | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 1T | C vs B | paired | first | 108 | 19/89/0 | 85869.5 / 90976 | 5.705543 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 1T | C vs B | A/B/C | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 1T | C vs B | paired | final | 108 | 54/13/41 | 42737 / 42734.5 | 2.144179 / 0.001075 | 2.851903 | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 1T | C vs B | A/B/C | final | 89 | 38/13/38 | 43138 / 43156 | -0.066624 / 0 | 1.992551 | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 1T | C vs A | paired | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 1T | C vs A | A/B/C | first | 89 | 0/89/0 | 93929 / 93929 | 0 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 1T | C vs A | paired | final | 89 | 36/17/36 | 43138 / 43159 | -0.047176 / 0 | 1.992551 | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 1T | C vs A | A/B/C | final | 89 | 36/17/36 | 43138 / 43159 | -0.047176 / 0 | 1.992551 | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 8T | C vs B | paired | first | 112 | 16/94/2 | 84797 / 88023 | 4.663212 / 0 | 25.241165 | 0 / — / — | Review |
| tight · cold · exact · 5000 ms · 8T | C vs B | A/B/C | first | 96 | 1/94/1 | 90976 / 93929 | 0.225649 / 0 | 25.241165 | 0 / — / — | Review |
| tight · cold · exact · 5000 ms · 8T | C vs B | paired | final | 112 | 55/24/33 | 42298.5 / 43100.5 | 2.188357 / 0 | 0.511545 | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 8T | C vs B | A/B/C | final | 96 | 41/23/32 | 43151 / 43100.5 | 0.812347 / 0 | 0.356541 | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 8T | C vs A | paired | first | 96 | 1/95/0 | 90976 / 93929 | 0.488578 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 8T | C vs A | A/B/C | first | 96 | 1/95/0 | 90976 / 93929 | 0.488578 / 0 | — | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 8T | C vs A | paired | final | 96 | 41/23/32 | 43151 / 43117.5 | 1.04932 / 0 | 0.48316 | 0 / — / — | — |
| tight · cold · exact · 5000 ms · 8T | C vs A | A/B/C | final | 96 | 41/23/32 | 43151 / 43117.5 | 1.04932 / 0 | 0.48316 | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 1T | C vs B | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 1T | C vs B | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 1T | C vs B | paired | final | 36 | 5/18/13 | 48831 / 48858.5 | -0.000786 / 0 | 0.199806 | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 1T | C vs B | A/B/C | final | 36 | 5/18/13 | 48831 / 48858.5 | -0.000786 / 0 | 0.199806 | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 1T | C vs A | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 1T | C vs A | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 1T | C vs A | paired | final | 36 | 7/19/10 | 48831 / 48832.5 | 0.001086 / 0 | 0.336199 | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 1T | C vs A | A/B/C | final | 36 | 7/19/10 | 48831 / 48832.5 | 0.001086 / 0 | 0.336199 | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 8T | C vs B | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 8T | C vs B | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 8T | C vs B | paired | final | 36 | 7/21/8 | 48758.5 / 48723 | 0.197824 / 0 | 0.314965 | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 8T | C vs B | A/B/C | final | 36 | 7/21/8 | 48758.5 / 48723 | 0.197824 / 0 | 0.314965 | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 8T | C vs A | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 8T | C vs A | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 8T | C vs A | paired | final | 36 | 6/20/10 | 48758.5 / 48688 | 0.196699 / 0 | 0.347245 | 0 / — / — | — |
| tight · warm · at most · 1000 ms · 8T | C vs A | A/B/C | final | 36 | 6/20/10 | 48758.5 / 48688 | 0.196699 / 0 | 0.347245 | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 1T | C vs B | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 1T | C vs B | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 1T | C vs B | paired | final | 36 | 10/18/8 | 48687.5 / 48645.5 | 0.167593 / 0 | 1.593186 | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 1T | C vs B | A/B/C | final | 36 | 10/18/8 | 48687.5 / 48645.5 | 0.167593 / 0 | 1.593186 | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 1T | C vs A | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 1T | C vs A | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 1T | C vs A | paired | final | 36 | 7/21/8 | 48687.5 / 48667.5 | 0.2075 / 0 | 0.761366 | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 1T | C vs A | A/B/C | final | 36 | 7/21/8 | 48687.5 / 48667.5 | 0.2075 / 0 | 0.761366 | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 8T | C vs B | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 8T | C vs B | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 8T | C vs B | paired | final | 36 | 6/20/10 | 48573 / 48567 | 0.078806 / 0 | 0.160031 | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 8T | C vs B | A/B/C | final | 36 | 6/20/10 | 48573 / 48567 | 0.078806 / 0 | 0.160031 | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 8T | C vs A | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 8T | C vs A | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 8T | C vs A | paired | final | 36 | 12/18/6 | 48573 / 48585.5 | 0.040995 / 0 | 0.109228 | 0 / — / — | — |
| tight · warm · at most · 5000 ms · 8T | C vs A | A/B/C | final | 36 | 12/18/6 | 48573 / 48585.5 | 0.040995 / 0 | 0.109228 | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 1T | C vs B | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 1T | C vs B | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 1T | C vs B | paired | final | 36 | 7/20/9 | 48851.5 / 48773 | -0.015091 / 0 | 0.365359 | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 1T | C vs B | A/B/C | final | 36 | 7/20/9 | 48851.5 / 48773 | -0.015091 / 0 | 0.365359 | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 1T | C vs A | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 1T | C vs A | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 1T | C vs A | paired | final | 36 | 8/19/9 | 48851.5 / 48733.5 | -0.028767 / 0 | 0.631466 | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 1T | C vs A | A/B/C | final | 36 | 8/19/9 | 48851.5 / 48733.5 | -0.028767 / 0 | 0.631466 | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 8T | C vs B | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 8T | C vs B | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 8T | C vs B | paired | final | 36 | 9/21/6 | 48689 / 48713.5 | 0.007771 / 0 | 0.210376 | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 8T | C vs B | A/B/C | final | 36 | 9/21/6 | 48689 / 48713.5 | 0.007771 / 0 | 0.210376 | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 8T | C vs A | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 8T | C vs A | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 8T | C vs A | paired | final | 36 | 7/21/8 | 48689 / 48680.5 | -0.001092 / 0 | 0.075447 | 0 / — / — | — |
| tight · warm · exact · 1000 ms · 8T | C vs A | A/B/C | final | 36 | 7/21/8 | 48689 / 48680.5 | -0.001092 / 0 | 0.075447 | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 1T | C vs B | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 1T | C vs B | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 1T | C vs B | paired | final | 36 | 10/20/6 | 48637.5 / 48669 | 0.120828 / 0 | 0.270506 | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 1T | C vs B | A/B/C | final | 36 | 10/20/6 | 48637.5 / 48669 | 0.120828 / 0 | 0.270506 | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 1T | C vs A | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 1T | C vs A | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 1T | C vs A | paired | final | 36 | 8/20/8 | 48637.5 / 48691.5 | -0.013981 / 0 | 0.821803 | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 1T | C vs A | A/B/C | final | 36 | 8/20/8 | 48637.5 / 48691.5 | -0.013981 / 0 | 0.821803 | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 8T | C vs B | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 8T | C vs B | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 8T | C vs B | paired | final | 36 | 9/22/5 | 48561 / 48576 | 0.057087 / 0 | 0.153647 | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 8T | C vs B | A/B/C | final | 36 | 9/22/5 | 48561 / 48576 | 0.057087 / 0 | 0.153647 | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 8T | C vs A | paired | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 8T | C vs A | A/B/C | first | 36 | 0/36/0 | 135256.5 / 135256.5 | 0 / 0 | — | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 8T | C vs A | paired | final | 36 | 8/22/6 | 48561 / 48577 | 0.019551 / 0 | 0.151404 | 0 / — / — | — |
| tight · warm · exact · 5000 ms · 8T | C vs A | A/B/C | final | 36 | 8/22/6 | 48561 / 48577 | 0.019551 / 0 | 0.151404 | 0 / — / — | — |

## Resource use

| Stratum | Arm | Trials with packing | Packing passes p50 | Peak RSS p50 (KiB) | CPU p50 (s) | Elapsed p50 (ms) |
| --- | --- | --- | --- | --- | --- | --- |
| impossible · cold · at most · 1000 ms · 1T | A | 0/12 (0%) | 0 | 47462 | 0.002134 | 4.086861 |
| impossible · cold · at most · 1000 ms · 1T | B | 0/12 (0%) | 0 | 47462 | 0.497542 | 499.544061 |
| impossible · cold · at most · 1000 ms · 1T | C | 6/12 (50%) | 1 | 47462 | 0.002757 | 4.396819 |
| impossible · cold · at most · 1000 ms · 8T | A | 0/12 (0%) | 0 | 48494 | 0.004263 | 6.305912 |
| impossible · cold · at most · 1000 ms · 8T | B | 0/12 (0%) | 0 | 48494 | 3.752465 | 501.313644 |
| impossible · cold · at most · 1000 ms · 8T | C | 6/12 (50%) | 8 | 48494 | 0.004046 | 5.081917 |
| impossible · cold · at most · 5000 ms · 1T | A | 0/12 (0%) | 0 | 45632 | 0.002241 | 4.070906 |
| impossible · cold · at most · 5000 ms · 1T | B | 0/12 (0%) | 0 | 45632 | 0.611002 | 612.737681 |
| impossible · cold · at most · 5000 ms · 1T | C | 6/12 (50%) | 1 | 45632 | 0.002446 | 4.296307 |
| impossible · cold · at most · 5000 ms · 8T | A | 0/12 (0%) | 0 | 46408 | 0.003725 | 5.080017 |
| impossible · cold · at most · 5000 ms · 8T | B | 0/12 (0%) | 0 | 46408 | 5.157511 | 898.948374 |
| impossible · cold · at most · 5000 ms · 8T | C | 6/12 (50%) | 8 | 46408 | 0.004056 | 5.68527 |
| impossible · cold · exact · 1000 ms · 1T | A | 0/12 (0%) | 0 | 43966 | 0.002331 | 4.140541 |
| impossible · cold · exact · 1000 ms · 1T | B | 0/12 (0%) | 0 | 43966 | 0.497617 | 499.737649 |
| impossible · cold · exact · 1000 ms · 1T | C | 6/12 (50%) | 1 | 43966 | 0.002325 | 4.005338 |
| impossible · cold · exact · 1000 ms · 8T | A | 0/12 (0%) | 0 | 43338 | 0.00367 | 5.611954 |
| impossible · cold · exact · 1000 ms · 8T | B | 0/12 (0%) | 0 | 43338 | 3.755 | 500.531735 |
| impossible · cold · exact · 1000 ms · 8T | C | 6/12 (50%) | 8 | 43338 | 0.004257 | 5.773314 |
| impossible · cold · exact · 5000 ms · 1T | A | 0/12 (0%) | 0 | 43762 | 0.0025 | 3.934749 |
| impossible · cold · exact · 5000 ms · 1T | B | 0/12 (0%) | 0 | 43762 | 0.610255 | 612.180499 |
| impossible · cold · exact · 5000 ms · 1T | C | 6/12 (50%) | 1 | 43762 | 0.002117 | 3.603869 |
| impossible · cold · exact · 5000 ms · 8T | A | 0/12 (0%) | 0 | 44756 | 0.004167 | 5.906851 |
| impossible · cold · exact · 5000 ms · 8T | B | 0/12 (0%) | 0 | 44756 | 4.969214 | 887.390584 |
| impossible · cold · exact · 5000 ms · 8T | C | 6/12 (50%) | 8 | 44756 | 0.0041 | 6.041574 |
| loose · cold · at most · 1000 ms · 1T | A | 0/36 (0%) | 0 | 47832 | 0.992271 | 995.144986 |
| loose · cold · at most · 1000 ms · 1T | B | 0/36 (0%) | 0 | 47832 | 0.992008 | 995.086151 |
| loose · cold · at most · 1000 ms · 1T | C | 0/36 (0%) | 0 | 47832 | 0.992956 | 995.230655 |
| loose · cold · at most · 1000 ms · 8T | A | 0/36 (0%) | 0 | 45384 | 7.846242 | 996.490856 |
| loose · cold · at most · 1000 ms · 8T | B | 0/36 (0%) | 0 | 45384 | 7.861923 | 996.258791 |
| loose · cold · at most · 1000 ms · 8T | C | 0/36 (0%) | 0 | 45384 | 7.813952 | 996.364922 |
| loose · cold · at most · 5000 ms · 1T | A | 0/36 (0%) | 0 | 45762 | 4.980865 | 4995.308899 |
| loose · cold · at most · 5000 ms · 1T | B | 0/36 (0%) | 0 | 45762 | 4.981639 | 4995.377856 |
| loose · cold · at most · 5000 ms · 1T | C | 0/36 (0%) | 0 | 45762 | 4.980792 | 4995.154822 |
| loose · cold · at most · 5000 ms · 8T | A | 0/36 (0%) | 0 | 43858 | 39.771724 | 4996.250528 |
| loose · cold · at most · 5000 ms · 8T | B | 0/36 (0%) | 0 | 43858 | 39.76856 | 4996.456884 |
| loose · cold · at most · 5000 ms · 8T | C | 0/36 (0%) | 0 | 43858 | 39.754478 | 4996.13845 |
| loose · cold · exact · 1000 ms · 1T | A | 0/36 (0%) | 0 | 47534 | 0.992734 | 995.124491 |
| loose · cold · exact · 1000 ms · 1T | B | 0/36 (0%) | 0 | 47534 | 0.992589 | 995.09568 |
| loose · cold · exact · 1000 ms · 1T | C | 0/36 (0%) | 0 | 47534 | 0.992535 | 995.399162 |
| loose · cold · exact · 1000 ms · 8T | A | 0/36 (0%) | 0 | 47662 | 7.828293 | 996.42057 |
| loose · cold · exact · 1000 ms · 8T | B | 0/36 (0%) | 0 | 47662 | 7.846531 | 996.426335 |
| loose · cold · exact · 1000 ms · 8T | C | 0/36 (0%) | 0 | 47662 | 7.860757 | 996.321228 |
| loose · cold · exact · 5000 ms · 1T | A | 0/36 (0%) | 0 | 47702 | 4.980013 | 4995.516873 |
| loose · cold · exact · 5000 ms · 1T | B | 0/36 (0%) | 0 | 47702 | 4.979975 | 4995.410188 |
| loose · cold · exact · 5000 ms · 1T | C | 0/36 (0%) | 0 | 47702 | 4.978994 | 4995.431104 |
| loose · cold · exact · 5000 ms · 8T | A | 0/36 (0%) | 0 | 48520 | 39.739258 | 4996.928403 |
| loose · cold · exact · 5000 ms · 8T | B | 0/36 (0%) | 0 | 48520 | 39.786253 | 4996.372537 |
| loose · cold · exact · 5000 ms · 8T | C | 0/36 (0%) | 0 | 48520 | 39.734285 | 4996.19797 |
| tight · cold · at most · 1000 ms · 1T | A | 0/144 (0%) | 0 | 47466 | 0.983294 | 994.097415 |
| tight · cold · at most · 1000 ms · 1T | B | 0/144 (0%) | 0 | 47466 | 0.992556 | 995.155267 |
| tight · cold · at most · 1000 ms · 1T | C | 55/144 (38.194444%) | 0 | 47466 | 0.992347 | 995.292639 |
| tight · cold · at most · 1000 ms · 8T | A | 0/144 (0%) | 0 | 47534 | 7.757151 | 995.631169 |
| tight · cold · at most · 1000 ms · 8T | B | 0/144 (0%) | 0 | 47534 | 7.846456 | 996.342962 |
| tight · cold · at most · 1000 ms · 8T | C | 57/144 (39.583333%) | 0 | 47534 | 7.862639 | 996.697434 |
| tight · cold · at most · 5000 ms · 1T | A | 0/144 (0%) | 0 | 46638 | 4.971166 | 4994.590054 |
| tight · cold · at most · 5000 ms · 1T | B | 0/144 (0%) | 0 | 46638 | 4.979186 | 4995.460409 |
| tight · cold · at most · 5000 ms · 1T | C | 55/144 (38.194444%) | 0 | 46638 | 4.979935 | 4995.294321 |
| tight · cold · at most · 5000 ms · 8T | A | 0/144 (0%) | 0 | 47492 | 39.496158 | 4995.89823 |
| tight · cold · at most · 5000 ms · 8T | B | 0/144 (0%) | 0 | 47492 | 39.771186 | 4996.369925 |
| tight · cold · at most · 5000 ms · 8T | C | 57/144 (39.583333%) | 0 | 47492 | 39.732302 | 4996.448043 |
| tight · cold · exact · 1000 ms · 1T | A | 0/144 (0%) | 0 | 47492 | 0.982365 | 994.259251 |
| tight · cold · exact · 1000 ms · 1T | B | 0/144 (0%) | 0 | 47492 | 0.992404 | 995.191134 |
| tight · cold · exact · 1000 ms · 1T | C | 55/144 (38.194444%) | 0 | 47492 | 0.992531 | 995.146506 |
| tight · cold · exact · 1000 ms · 8T | A | 0/144 (0%) | 0 | 46502 | 7.628884 | 995.579883 |
| tight · cold · exact · 1000 ms · 8T | B | 0/144 (0%) | 0 | 46502 | 7.831265 | 996.346649 |
| tight · cold · exact · 1000 ms · 8T | C | 57/144 (39.583333%) | 0 | 46502 | 7.827127 | 996.321921 |
| tight · cold · exact · 5000 ms · 1T | A | 0/144 (0%) | 0 | 46502 | 4.971992 | 4994.642186 |
| tight · cold · exact · 5000 ms · 1T | B | 0/144 (0%) | 0 | 46502 | 4.978772 | 4995.187483 |
| tight · cold · exact · 5000 ms · 1T | C | 55/144 (38.194444%) | 0 | 46502 | 4.978886 | 4995.514492 |
| tight · cold · exact · 5000 ms · 8T | A | 0/144 (0%) | 0 | 46408 | 39.609729 | 4995.845567 |
| tight · cold · exact · 5000 ms · 8T | B | 0/144 (0%) | 0 | 46408 | 39.751127 | 4996.333754 |
| tight · cold · exact · 5000 ms · 8T | C | 57/144 (39.583333%) | 0 | 46408 | 39.734569 | 4996.404828 |
| tight · warm · at most · 1000 ms · 1T | A | 0/36 (0%) | 0 | 47526 | 0.992146 | 995.043629 |
| tight · warm · at most · 1000 ms · 1T | B | 0/36 (0%) | 0 | 47526 | 0.992704 | 995.398357 |
| tight · warm · at most · 1000 ms · 1T | C | 0/36 (0%) | 0 | 47526 | 0.992409 | 995.15214 |
| tight · warm · at most · 1000 ms · 8T | A | 0/36 (0%) | 0 | 48168 | 7.820626 | 996.719809 |
| tight · warm · at most · 1000 ms · 8T | B | 0/36 (0%) | 0 | 48168 | 7.850097 | 996.796989 |
| tight · warm · at most · 1000 ms · 8T | C | 0/36 (0%) | 0 | 48168 | 7.816078 | 996.43259 |
| tight · warm · at most · 5000 ms · 1T | A | 0/36 (0%) | 0 | 44822 | 4.980321 | 4994.972913 |
| tight · warm · at most · 5000 ms · 1T | B | 0/36 (0%) | 0 | 44822 | 4.980048 | 4995.183121 |
| tight · warm · at most · 5000 ms · 1T | C | 0/36 (0%) | 0 | 44822 | 4.980017 | 4995.132911 |
| tight · warm · at most · 5000 ms · 8T | A | 0/36 (0%) | 0 | 47090 | 39.784782 | 4996.734237 |
| tight · warm · at most · 5000 ms · 8T | B | 0/36 (0%) | 0 | 47090 | 39.773546 | 4996.361065 |
| tight · warm · at most · 5000 ms · 8T | C | 0/36 (0%) | 0 | 47466 | 39.747616 | 4996.4815 |
| tight · warm · exact · 1000 ms · 1T | A | 0/36 (0%) | 0 | 46740 | 0.99266 | 995.017523 |
| tight · warm · exact · 1000 ms · 1T | B | 0/36 (0%) | 0 | 46740 | 0.992746 | 995.270871 |
| tight · warm · exact · 1000 ms · 1T | C | 0/36 (0%) | 0 | 46740 | 0.992419 | 995.144278 |
| tight · warm · exact · 1000 ms · 8T | A | 0/36 (0%) | 0 | 47508 | 7.84356 | 996.504115 |
| tight · warm · exact · 1000 ms · 8T | B | 0/36 (0%) | 0 | 47508 | 7.870683 | 996.25153 |
| tight · warm · exact · 1000 ms · 8T | C | 0/36 (0%) | 0 | 47508 | 7.818734 | 996.857209 |
| tight · warm · exact · 5000 ms · 1T | A | 0/36 (0%) | 0 | 47662 | 4.98026 | 4995.472785 |
| tight · warm · exact · 5000 ms · 1T | B | 0/36 (0%) | 0 | 47662 | 4.98111 | 4995.533862 |
| tight · warm · exact · 5000 ms · 1T | C | 0/36 (0%) | 0 | 47662 | 4.979515 | 4995.263107 |
| tight · warm · exact · 5000 ms · 8T | A | 0/36 (0%) | 0 | 47560 | 39.760682 | 4996.98518 |
| tight · warm · exact · 5000 ms · 8T | B | 0/36 (0%) | 0 | 47560 | 39.790397 | 4996.9072 |
| tight · warm · exact · 5000 ms · 8T | C | 0/36 (0%) | 0 | 47560 | 39.738202 | 4996.541012 |
