# Cooperative routing and dial-a-ride

These APIs are opt-in additions to the source tree. Use a disposable environment and build this checkout. A wheel for release 0.5.0 lacks the new functions, even though this development branch retains that version number.

```sh
python -m venv .venv
. .venv/bin/activate
python -m pip install '.[master]'
```

Use `python -m pip install .` for a build without HiGHS. Run the examples from the checkout so the benchmark generators are available. They are test tools and are separate from the installed package.

## Divisible deliveries and pickups

```python
from benchmarks.vrpddp.bands import instance
from vrp_craft import vrpddp

data = instance(60, 200, .04, .60, False, 711033)
a = vrpddp.solve(data, strategy="dual_elite", workers=2,
                  iterations=1000, time_limit=None, seed=530)
stats = {}
b = vrpddp.solve_cooperative(data, warm_start=a, workers=2,
                             time_limit=6, seed=530, stats=stats)
assert vrpddp.validate_solution(data, b) <= vrpddp.validate_solution(data, a)
print(stats["worker_iterations"], stats["dual_rows"], stats["repairs"])
```

`strategy="dual_elite"` pairs a joint worker and a separate worker. It is also available through the Python `vrpddp` command and Rust `Strategy::DualElite`. A checked cover enters a joint worker only when every delivery is immediately followed by its own pickup and the cover fits the model. A split visit stays eligible in the separate representation. Fixed work exchanges at matching iterations. Wall-clock work uses a bounded, nonblocking mailbox. The original `dual` and `classic` searches retain their behavior.

`solve_cooperative` requires a finite time limit. Two workers share one budget. Within each epoch the dual search and classic search take turns using the two CPUs. Classic receives the best checked plan. The coordinator adjusts the shares according to the recent improvement rate and stalling. With one worker the search uses classic only. For a short budget the coordinator may skip one or more phases. Inspect `stats["events"]` for the actual handoffs and `stats["native_elite_adoptions"]` for accepted exchanges.

Prices from the restricted LP guide further route construction. The short-route pricing routine has a node and time cap. Feasible insertion with a reduced-cost test covers other cases. An unsupported native pricing status can coexist with generated columns from insertion. Restricted repair frees three to six related incumbent routes, freezes the others and recombines admissible columns. The final answer must still pass the complete load, order, coverage and objective checks.

### Comparing cooperative search profiles

The Python coordinator accepts four values of `profile`. All profiles use checked handoffs. The names are separate from the native `strategy` choices on `vrpddp.solve`.

| Profile | Native search | Pool operations |
|---|---|---|
| `standard` (default) | Original epoch lengths and progress weighting | Scheduled master, pricing and related-route repair |
| `extended` | Standard schedule with time reserved for extra routes | Short high-demand routes, dual-guided complements and larger repairs |
| `adaptive` | Longer calls, a prior based on average demand, and measured relative gains per second after construction | Waits for a mature pool and slower search. Requires fresh columns after failed attempts. Only uses newly returned prices for generation. |
| `search` | Same allocation policy as adaptive | No master, pricing, native alternative-route archive or related-route repair |

Set `restricted_repair=False` to give the time for the separate repair pass back to search. The global optimizer still has its own small partition search. `profile="search"` always disables the separate repair. Use the same data, time and seed when measuring these effects.

```python
for profile in ("standard", "extended", "search", "adaptive"):
    report = {}
    answer = vrpddp.solve_cooperative(data, profile=profile, time_limit=4,
                                      workers=2, seed=530, stats=report)
    print(profile, vrpddp.validate_solution(data, answer),
          report["worker_elapsed_seconds"], report["master_calls"],
          report["master_improvements"], report["repairs"])
```

A skipped master is a normal outcome. Inspect the work counters before drawing conclusions from a time-based comparison. A result from the first epoch may include the gain from replacing a trivial fallback. The new time-share calculation excludes this gain.

### Extended profile

Try this profile when capacity limits the number of services per vehicle or when the route pool contains many promising overlaps. Build with the optional `master` dependencies for HiGHS. Set a hard process deadline separately if a time overrun would invalidate the answer.

- **Short routes.** When every quantity is at least one eighth of capacity, the first eligible master reserves up to 0.60 seconds for extra routes. Each location connects to its eight nearest neighbors for up to 100 customers, or six above 100. Edges are undirected. The enumerator visits cliques in that graph and orders at most eight services per route. A label is dominated when the same set and final service have already been reached at no higher cost and no higher peak load. At most 3,000 columns are offered. The master always receives the incumbent separately.
- **Complementary routes.** The extended search shares the generation slice between the usual pricer and an insertion beam. The beam uses LP service credits to expand singletons and modifications of incumbent routes. For a negative reduced-cost route touching up to four original routes, the remaining services can form complementary columns. A complete, cheaper exchange can update the answer immediately. Every admitted route is checked against the original integer data.
- **Restricted repair.** With eight or more incumbent routes, the search rotates through targets of 8, 12, 16, 20 and 24 routes. The actual size is limited by the current cover. Shared services between pooled and incumbent routes guide selection. Outside routes stay fixed. The optimizer keeps all eligible checked columns from the current pool for this subproblem. Smaller covers retain the original restricted repair. Set `restricted_repair=False` to disable both sizes.

Inspect `stats["dense"]` for traversal, quota and admission counts. `complete` applies to the local graph and route length limit. `services_covered` counts services in admitted columns, so duplicates of native columns can leave it at zero. `priced_negative_columns` and `priced_complement_columns` count successful pool insertions. `priced_route_uses` counts occurrences of those new columns in later improving global master covers. This count alone cannot attribute the gain to a column. `priced_cover_improvements` counts improved complete candidates during pricing. Some counters appear only when pricing runs. `large_repairs` counts large repair attempts and `large_improvements` counts accepted results. A restricted optimum applies only to the retained columns. This profile gives no global optimality certificate.

To reproduce the development comparison, run the following from the checkout with the installed wheel. One lane needs two logical CPUs. Four lanes use eight.

```sh
python -m benchmarks.vrpddp.extended --lanes 4 --seconds 4 > extended.jsonl
```

Each case gets standard and extended search plus controlled replacements of individual components. The high-demand sample also skips dense generation in one run. An omitted component can change the time left for later phases. The small-repair control always requests six routes. The variant name identifies this replacement even though the coordinator records its call under the extended profile. Compare verified costs on the same seed and inspect the time spent in each phase.

## Dial-a-ride

```python
from benchmarks.darp.generator import generate
from benchmarks.darp.validator import validate
from vrp_craft import darp

data, warm = generate(28, 711038, "overlap")
stats = {}
answer = darp.solve(data, workers=2, time_limit=4, warm_start=warm,
                    master=True, stats=stats)
assert validate(data, answer) <= validate(data, warm) + 1e-7
print(darp.validate_solution(data, answer), stats["master_status"])
recomputed = darp.evaluate(data, answer["routes"])
```

The Python model is homogeneous and Euclidean. Give `num_users`, `num_vehicles`, `vehicle_capacity`, `maximum_ride_time`, `maximum_route_duration` and a list of `nodes`. Each node needs `node_id`, `x`, `y`, `service_duration`, `earliest_time`, `latest_time` and signed integer `load`. For n users the co-located depots are 0 and 2n+1. Pickup i carries a positive load and its delivery i+n removes it. Depot loads are zero. The Rust model in `ails_rust::darp` accepts a travel matrix and individual ride limits. Its route lists omit both depots.

For Python, each vehicle has a string key starting at "0" and a path including the depots. Idle vehicles use a direct path. The answer includes `objective_value`, `routes`, `service_times` and `ride_times`. A full warm answer must have correct clocks. To reschedule paths, pass the vehicle dictionary alone. The homogeneous fleet permits vehicle renumbering. An unsuccessful cold search returns `None` and does not establish infeasibility. Start with a checked feasible solution for highly overlapping windows and tight fleets.

Cached prefix loads and time bounds screen insertion positions. For a candidate route, continuous difference constraints propagate service, travel, direct ride, maximum ride and duration limits. A later departure or pickup can make a route feasible. Search includes paired relocations, exchanges with new insertion positions, ejection, adaptive destruction and reinsertion. Enumeration is capped at five requests and 90,000 nodes per call, subject to the wall deadline. It supplies candidate plans without a global optimality claim.

Use `time_limit=None, iterations=1000, master=False` for repeatable work per worker. With a wall limit and `master=True`, workers return feasible alternatives. In a long enough run the coordinator can pass the best routes and the sum of pickup and delivery prices to a second epoch. The Rust searches release the GIL. Inspect `worker_stats`, `priced_epochs`, `pool_size` and `master_improvements`.

### Cold construction with overlapping rides

```python
from benchmarks.darp.generator import generate
from benchmarks.darp.validator import validate
from vrp_craft import darp

problem, _ = generate(300, 518200, "overlap")
trace = {}
plan = darp.solve(problem, workers=2, time_limit=2, iterations=300,
                  construction="fragments", stats=trace)
if plan is not None:
    print(validate(problem, plan))
print(trace["status"], trace["worker_stats"])
```

- `insertion` keeps the original cold-start order and is the default.
- `fragments` uses the Rust `solve_with_fragments` entry point. It first attempts to group requests with nearby endpoints and compatible windows. A group starts and ends empty. It contains at most four requests and visits pickups before drops, testing permutations of both. An alternative attempt uses single-request groups.
- `portfolio` requires two workers. One uses fragments and the other starts with ordinary paired insertion. The lower-cost checked plan wins. This preserves an independent construction path when grouping is a poor fit.

The constructor sorts groups by pickup time, then matches compatible links in this acyclic order. Pairwise compatibility cannot certify a full route. The search schedules each path against all continuous constraints, removes links from failed paths and retries. It checks every service before accepting a complete incumbent. This is a heuristic and the first feasible route cover can have higher travel cost than insertion. Use the independent validator when comparing objectives.

Cold fragment construction runs only above five requests. It is limited to 24 attempts and, when timed, the smaller of 350 ms and one third of the remaining native call budget. The normal insertion routine handles a failed attempt sequence. A supplied warm solution bypasses grouping. `fragment_attempts`, `fragment_merges` and `fragment_links` are cumulative work counters, including retries. They are not the number of groups or links in the published plan.

## Shared optimizer

`vrp_craft.route_pool.RoutePool` accepts (cost, ordered service IDs) pairs. Callers establish single-route feasibility. IDs are positive, distinct within a route and exclude depots. The incumbent defines the services to cover exactly once. An optional `max_routes` bounds nonempty vehicles. Deduplication by service set assumes additive costs and interchangeable vehicles. Do not use this representation for vehicle-specific costs or other coupling between routes.

The coordinator retains incumbent coverage and uses a bounded local search. Where available, a single-threaded HiGHS subprocess solves the restricted LP and a seeded integer model. A completed LP snapshot survives an integer timeout. The integer model can restrict columns further for large pools. Only a completed solve over all admitted columns can report restricted optimality. Neither the restricted LP bound nor that status certifies the full routing problem. Both integrations recompute the final plan.

Limits are cooperative. Allow additional time for starting Python, serialization, validation and process cleanup when running under a hard external deadline. Time-based runs can vary even with fixed seeds.

## Reproduce the checks

```sh
cargo test --locked --all-features
cargo build --locked --release --bin ails-rust
python -m unittest discover -s python/tests -v
python -m unittest benchmarks.darp.test_tools -v
python -m benchmarks.cooperative --tiny 96 --jobs 4 --cases 12 --seconds 4 --output dev.jsonl
```

The comparison uses Linux CPU affinity and `taskset`. Use one job per two available CPUs up to four jobs and a fresh output path. Methods run in shuffled order on the same generated case. Compare delivery variants to `dual` and warm DARP with the master to warm DARP alone. Cold feasibility and improvement over a supplied seed answer are separate measurements.

### Follow-up experiments

Run the following from the checkout with the local wheel installed. Use fresh output names. These tests record per-method costs, times and work counts. The large instances and four-second development instances are different. They cannot be used to infer a scaling law.

```sh
python -m benchmarks.routing_followup replay
python -m benchmarks.routing_followup tiny
python -m benchmarks.routing_followup delivery --file delivery.jsonl --jobs 2
python -m benchmarks.routing_followup large --file large.jsonl --jobs 2
python -m benchmarks.routing_followup ablation --file ablation.jsonl --jobs 2
python -m benchmarks.routing_followup darp --file darp.jsonl --jobs 1
python -m benchmarks.routing_followup summary --file darp.jsonl
```

The delivery experiments compare dual with the three cooperative profiles. The ablation uses fresh cases and changes only the separate repair switch. DARP rows 0–2 reproduce earlier failures, 3–11 use new overlap seeds, 12–15 have tight windows, 16–19 use spatial clusters and 20–23 vary simultaneous group sizes. The generator provides a witness only to the warm control. The cold methods receive only the instance, with node rows shuffled. Report missing plans separately and compare costs only on cases where both methods found a solution.
