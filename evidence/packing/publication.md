# Early publication · Evidence checkpoint

All 360 scored X-n573-k30 trials returned externally verified plans. We tested the four publication modes, one or eight workers, five deadlines and three seeds repeated three times. All 18,028 complete events passed offline replay. Three arrived too late for scoring. No coverage loss occurred.

| Deadline | Serial baseline median | Serial moves median | Eight-worker baseline median | Eight-worker moves median |
|---|---:|---:|---:|---:|
| 100 ms | 77,915 | 60,111 | 77,915 | 61,064 |
| 250 ms | 77,915 | 53,082 | 77,915 | 53,211 |
| 500 ms | 51,777 | 51,851 | 51,620 | 51,563 |
| 1 s | 51,177 | 51,169 | 51,141 | 51,130 |
| 5 s | 50,972 | 50,969 | 50,864 | 50,865 |

At one second the median time to first improvement moved from 256.60 to 20.13 ms serial and from 264.87 to 20.66 ms with eight workers. Use moves as an optional safeguard at short or variable deadlines. The one-second final cost difference is small and mixed. These timings come from one host.

The runs/archived folder uses the exact inputs for trials 1177 and 1279. The original starting costs reappeared. All three baseline repetitions of each case published improvements within 48 ms on this machine. The previous timing anomaly remains host-dependent. The runs/traces folder is for diagnostics only. All 48 recurring training examples returned valid plans with equal costs across arms.
