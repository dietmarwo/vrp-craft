# Public benchmark pilot results

Every reported objective in these three campaigns was independently recomputed
from the saved customer routes and the frozen rounded Euclidean input. All
400 solver outputs passed customer coverage and capacity checks. Each
directory holds raw CSV, paired CSV, summary CSV, the measured host and CPU,
and an archive of original commands, stdout, stderr, route lists and records.

| Campaign | Instances | Arms | Seeds | Budgets | Checked runs |
|---|---:|---:|---:|---|---:|
| [Routine](routine/summary.csv) | Eight X | Seven | 0–2 | 25 iterations and 1,000 ms | 336 |
| [Precise RSS](rss/summary.csv) | Eight X | Seven | 0 | 25 iterations | 56 |
| [AGS pilot](ags-pilot/summary.csv) | Antwerp1, Leuven1 | Four | 0 | 10 seconds | 8 |

## Routine slice

All 24 native/Java AILS-II pairs at 25 iterations returned the same checked
cost. Java's measured setup plus search averaged 4.03× native wall time over
those pairs. HGS's 25 offspring cycles averaged 4.14× native wall time and
won 8 of 24 comparisons. AILS outer iterations and HGS offspring cycles
have different work per iteration.

The table reports each arm against native AILS-II at a one-second
setup-inclusive budget. The six independent X instances and two paper
design instances are grouped separately in the CSV. The independent
confidence intervals resample instances with their three paired seeds.

| Solver | Wins / ties / losses across all eight X | Independent X gap difference in percentage points | Independent 95% interval |
|---|---:|---:|---:|
| Native seed | 13 / 0 / 11 | −0.021 | [−0.379, 0.225] |
| Native PFD | 16 / 0 / 8 | −0.057 | [−0.208, 0.090] |
| Native DDD | 14 / 0 / 10 | −0.074 | [−0.204, 0.035] |
| Native EN | 9 / 2 / 13 | −0.104 | [−0.415, 0.102] |
| Java AILS-II | 5 / 1 / 18 | +1.386 | [0.265, 3.106] |
| HGS | 2 / 1 / 21 | +0.833 | [0.277, 1.403] |

The independent one-second intervals for all four selectors span zero.
These small trials do not establish which selector gives the best routes
under the paper's longer budgets. At 25 iterations, EN's independent gap
difference was +0.159 points [0.021, 0.312], and seed's was −0.147 points
[−0.395, 0.150].

Java warmed up for 15 iterations outside the routine timed clock.
HGS discarded candidates that reached its population after the deadline.
The largest observed overrun was 100.0 ms for HGS, 36.7 ms for Java,
and 1.3 ms across native arms. Raw records distinguish measured solver
time from process wall time, which also includes startup and warmup.

## Memory and AGS

The small-launcher rerun measured median peak RSS of 7,472 KiB for
native AILS-II, 9,344 KiB for HGS and 60,728 KiB for Java AILS-II over
the eight X instances. Native selector medians ranged from 7,440 to
7,472 KiB. Earlier raw campaigns include the original launcher's
approximately 13 MiB RSS floor, so their memory ratios are suppressed.

| Instance | Native AILS-II | Native EN | Java AILS-II | HGS |
|---|---:|---:|---:|---:|
| Antwerp1 | 495,600 | 497,941 | 494,329 | 503,714 |
| Leuven1 | 195,756 | 195,712 | 194,563 | 203,268 |

The AGS pilot used one Java warmup iteration outside the 10-second budget.
Antwerp1 peak RSS was 17,776 KiB for native AILS-II, 316,980 KiB for Java
and 467,540 KiB for HGS. At this budget EN improved on native AILS-II by
44 cost units on Leuven1 and cost 2,341 more on Antwerp1. These two runs
are separate from the paper-duration profiles and the broad corpus
coverage. Neither Flanders instance is represented in this multi-arm
timed pilot.

Run commands and benchmark definitions are in
[the benchmark README](../../benchmarks/public/README.md). Compiler and
runtime work for paper-scale reruns is separate from executing the
profiles. The raw rows pin the exact tested binaries by SHA-256.
