# Recurring fixed-fleet dispatch contract (protocol version 1)

## Question and scope

Steffen described a fleet of constant size and recurring demand patterns. The operational endpoint is the checked total route cost at the operator’s dispatch deadline, conditional on being able to dispatch a feasible plan. Record feasibility over *all* eligible days. If both solvers serve a day, pair their costs on that day. Report one-sided feasibility failures alongside the paired cost table. Establish a minimum practical saving and acceptable feasibility shortfall with the operator before unblinding.

## Required inputs per day

| Field | Contract |
|---|---|
| Identity and timing | Unique service date, time zone, base-day ID, demand-template family, dispatch cutoff, and latest time at which every input became known |
| Customers | Stable external customer IDs, nonnegative indivisible demand, mandatory one-time service per customer and current depot ID |
| Fleet | Positive integer K and capacity per vehicle. Base profile uses one homogeneous fleet, one depot, at most K nonempty routes, each vehicle making at most one round trip. Exactly K nonempty routes is a distinct profile. |
| Costs | Immutable cost matrix or coordinates plus edge-weight convention, directionality, units and rounding. Total cost includes both depot legs, any fixed costs only if explicitly agreed. |
| Warm start | Actual previous-day routes with their availability time. Revalidate under current demand, stops and travel costs. Provide the same projected routes to each warm-start arm. |
| Unsupported variants | Record time windows, multiple trips, split delivery, vehicle-specific restrictions and costs. Qualify the required semantics before comparing on those days. |

No real dates, fleet size, templates, matrix, historical routes or deadline were supplied. The following fixture partition is frozen for engineering. It represents no historical business observations. A future real-data manifest must pin operator-supplied dates, cutoff, instance hashes, templates, K, capacity, objective and deadline before tuning. The Stage 2 solver uses the Java research fleet rule. The independent checker can already test a route file against either fixed-fleet rule.

## Frozen split

The adjacent CSV assigns three entire synthetic template families and separate calendar weeks to training, selection and held-out examples. Seed replicates and perturbations inherit the row’s partition. Generate additional days within a window only from its listed template and seed namespace. For real data, partition chronologically, group correlated days/perturbations, reserve template families for transfer tests, quarantine test results from tuning, and freeze exact dates and content hashes before evaluating finalists. Repeated unchanged days form a separate replay control.

## Budget and comparator contract

Day is the unit of comparison. Use the same hard fleet policy, matrix, customers, single-trip constraint and deadline for every competing solver. Record checked feasible incidence, objective at deadline, time to first feasible plan and peak memory. Include previous-day replay, repaired previous-day routes, static seed/PFD/DDD/EN, parameter tuning, code evolution, OR-Tools Routing and an independently validated Gurobi MIP when available. Run cold and previous-day starts separately. Distinguish eight independent campaign workers from eight cores per dispatch. No operational or solver-ranking claim follows from stages 0–2.
