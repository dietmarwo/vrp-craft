# Recheck of the two flagged public cases

13 December 2026 · source revision [`b5b5db4`](https://github.com/dietmarwo/vrp-craft/commit/b5b5db405044f9739d36575dedb87888c612a9cb) · `repair-candidate` build

The [comparison](README.md) names two public cases for follow-up. Both were rerun with vrp-craft alone when the comparison was added to the repository.

- **X-n101-k25** behaves as reported at one second. At five seconds one seed improved further here than in the comparison.
- **X-n573-k30** at one second does not behave as reported. Here the serial solver finishes its first round of local search well inside the deadline and ends near 51,500. The comparison reports 77,915.

## Setup

- **Host:** two virtual CPUs, Intel Xeon at 2.30 GHz, Linux. The comparison used an AMD EPYC 9V74 and gave the solvers up to eight CPUs.
- **Build:** Rust 1.97.0, `cargo build --release --locked --features repair-candidate --bin ails-rust`. The comparison used Rust 1.90.0.
- **Not rerun:** OR-Tools, HiGHS, every other case, and eight-thread timing on eight CPUs.

## X-n101-k25

```sh
model=benchmarks/public/data/X-n101-k25.vrp
ails-rust solve "$model" --selector en --max-routes 25 --restarts 8 --seed SEED --time-ms 5000
ails-rust solve "$model" --threads 8 --strategy independent --selector en \
  --max-routes 25 --restarts 8 --seed SEED --time-ms 990
```

| Seed | One thread | Eight threads, 990 ms | Eight threads, 4,990 ms |
|---:|---|---:|---:|
| 31001 | No plan, exit 3, `restarts=8` | No plan, exit 3 | Not run |
| 31002 | No plan, exit 3, `restarts=8` | 44,472 | 32,581 |
| 31003 | No plan, exit 3, `restarts=8` | 44,633 | 44,633 |

- **Reproduced.** The serial solver exhausts its eight restarts on all three seeds and returns after 6 to 168 ms. Eight workers find a plan on seeds 31002 and 31003 and none on 31001. The one-second costs equal those in the comparison.
- **Different at five seconds.** Seed 31002 reached 32,581 in three of three runs here. The comparison reports 44,472 at both budgets. Three workers found a start for this seed; one of them improved its plan after several hundred of its own iterations, and the worker that holds 44,472 never improved.

## X-n573-k30 at one second

```sh
model=benchmarks/public/data/X-n573-k30.vrp
taskset -c 0 ails-rust solve "$model" --selector en --max-routes 30 --restarts 8 \
  --seed SEED --time-ms 990 --incumbents events.txt > routes.txt
ails-rust check "$model" routes.txt --max-routes 30
```

The budget of 990 ms is the one-second deadline minus the 10 ms that the comparison reserved. "Round ends" is the time of the second incumbent. It still belongs to iteration 0 and marks the end of the first round of local search.

| Seed | Run | First plan | First plan ms | Round ends ms | Final cost | Completed iterations |
|---:|---:|---:|---:|---:|---:|---:|
| 31001 | 1 | 77,915 | 21.0 | 334.6 | 51,273 | 245 |
| 31001 | 2 | 77,915 | 23.1 | 476.9 | 51,560 | 54 |
| 31001 | 3 | 77,915 | 17.5 | 329.5 | 51,423 | 207 |
| 31002 | 1 | 77,915 | 17.4 | 330.0 | 51,289 | 157 |
| 31002 | 2 | 77,915 | 28.6 | 618.3 | 51,731 | 37 |
| 31002 | 3 | 77,915 | 18.9 | 395.6 | 51,588 | 60 |
| 31003 | 1 | 77,915 | 28.8 | 602.8 | 51,851 | 21 |
| 31003 | 2 | 77,915 | 20.7 | 363.5 | 51,523 | 125 |
| 31003 | 3 | 77,915 | 19.0 | 337.3 | 51,543 | 238 |

- **Agreement.** The first plan costs 77,915 in every run, as in the comparison. Instance, fleet limit and construction are therefore the same.
- **Difference.** The comparison reports zero completed iterations and a scored cost of 77,915 for all one-second runs. Here the first round ends after 330 to 620 ms, and the final cost is 51,273 to 51,851. That is 1.2% to 2.3% above the reference of 50,673, and below the 55,789 that the comparison reports for single-thread OR-Tools.
- **Eight threads at five seconds, seed 31002.** The comparison reports 77,915. Here, with eight threads on two CPUs, the first round ended after 1.49 s and the run finished at 51,216. With eight threads on two CPUs a one-second run cannot finish the first round, so that setting was not compared.

## What this means for the comparison

The cause of the difference is not established. On the comparison host the first round of local search on X-n573-k30 needed more than 980 ms. Here it needed a third to two thirds of that. Until the campaign is repeated for this case, read these figures of the comparison with that in mind:

- the X-n573-k30 rows, including the 60,074.7 mean for eight threads at five seconds;
- the mean and worst gaps to the reference for vrp-craft on the six X cases;
- the three losses and the mean saving of −10.059% against single-thread OR-Tools on the X cases at one second, and the one loss at eight threads and five seconds;
- the second of the "two cases worth investigating".

The larger recurring days were not rerun. Two of their eight-thread trials also show a first plan that was never improved, so they deserve the same check on an eight-CPU host.

The coverage counts, the small-day results and the one-second X-n101-k25 finding are not affected by this recheck.
