# Synthetic fixed-fleet results

4,816 trial records cover 24 series-days, 6 calendar dates and 4 independently seeded series. Seed replicates share the same day. The primary table contains ordinary recurring days at one second, pooled over the two fleet rules. Costs and reliability are averaged within each series-day before comparison. Positive cost effects favor the frozen designed selector; reliability is a difference in percentage points.

| Start | Reference | Both / designed only / ref only / neither / unavailable | Matched days | Cost saving % [95% interval] | Day W/T/L | Feasible difference pp [95% interval] |
|---|---|---|---:|---:|---:|---:|
| cold | baseline | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| cold | ddd | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| cold | en | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| cold | gurobi | 120/0/0/0/0 | 12 | 4.07 [1.25, 7.11] | 11/1/0 | 0.00 [0.00, 0.00] |
| cold | ortools | 120/0/0/0/0 | 12 | -0.12 [-0.37, 0.00] | 0/11/1 | 0.00 [0.00, 0.00] |
| cold | pfd | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| cold | seed | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| cold | tuned | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| warm | baseline | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| warm | ddd | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| warm | en | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| warm | gurobi | 120/0/0/0/0 | 12 | 3.60 [0.78, 7.18] | 9/3/0 | 0.00 [0.00, 0.00] |
| warm | ortools | 120/0/0/0/0 | 12 | 0.45 [0.00, 1.35] | 1/11/0 | 0.00 [0.00, 0.00] |
| warm | pfd | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| warm | repair | 120/0/0/0/0 | 12 | 4.03 [1.12, 6.94] | 8/4/0 | 0.00 [0.00, 0.00] |
| warm | reuse | 40/80/0/0/0 | 4 | 3.11 [0.00, 6.22] | 2/2/0 | 66.67 [66.67, 66.67] |
| warm | seed | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |
| warm | tuned | 120/0/0/0/0 | 12 | 0.00 [0.00, 0.00] | 0/12/0 | 0.00 [0.00, 0.00] |

The 95% intervals resample complete independent series 10,000 times. Four synthetic series provide limited information about between-series variation. Cells with fewer than two contributing series have no interval. Detailed CSVs split fleet policies, unchanged controls, stress runs, infeasibility tests and longer deadlines. Latency percentiles in the solver summary describe observed events. The censored column counts eligible trials without a timely feasible plan. Unavailable comparator rows do not enter paired reliability or cost. No operator data, business threshold or approved deadline was supplied.
