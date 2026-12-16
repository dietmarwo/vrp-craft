# Population search for divisible deliveries and pickups

Use the opt-in population strategy to search over visits that may be joined at one stop, split within a route or assigned to different vehicles. It uses the in-process Rust extension. Build the wheel from this checkout before running the examples. The package default remains `classic`.

## Running it

With a matrix input loaded as described in [VRPDDP](vrpddp.md), use

```python
from vrp_craft import vrpddp

info = {}
result = vrpddp.solve(data, strategy="population", workers=2, seed=530,
                       time_limit=5.0, stats=info)
assert vrpddp.validate_solution(data, result) == result["objective_value"]
for worker in info.get("ils_workers", []):
    print(worker["mode"], worker["cost"], worker.get("population"))
```

The installed Python command also accepts the new strategies.

```sh
vrpddp --instance input.json --output answer.json --stats stats.json \
  --workers 2 --strategy population --seed 530 --time-limit 5
```

For Rust use `vrpddp::solve_traced` with `Strategy::Population` and two workers. The first worker starts with the joint model and can also descend in the separate model. Its trace carries `population` counters. The second is a separate-service ILS by default in this strategy. Select `population_joint` to protect joint-service ILS instead. This keeps a full joint trajectory on light-demand instances where split search can miss good solutions. It sends improvements without replacing its trajectory. Mailboxes use nonblocking transfers under a deadline and synchronized epochs for reproducible fixed work. Selecting this strategy enables the exchange. The classic cooperation flag is independent.

A validated warm start remains a safety bound and enters the population. Capacity penalties can be used during local search. Only checked feasible covers enter the population or the route pool. A zero budget can return a valid incumbent without worker traces.

## Operators

1. Keep up to twelve distinct covers. Use directed predecessor and successor IDs and the three customer split states for diversity. Changing the order of whole routes does not create a new member. Protect the cheapest member. For the rest, combine cost rank and nearest-neighbor diversity rank with twice the weight on cost.
2. Copy nearby routes from a parent and remove the corresponding services from the other. Compare inserting services together and independently, including bounded displacement. Vary split decisions. A giant-tour mutation can lock some adjacent pairs, move service blocks and compute the cheapest depot boundaries for that order by dynamic programming.
3. Relink in both directions. Use guide edges, depot starts and split states to propose moves. Each step decreases disagreement with the guide. The path may include more expensive covers. Save a distinct feasible intermediate for subsequent descent.
4. Repair the incumbent near a disagreement with a guide. Free up to ten services in whole routes or up to two gaps with fixed prefixes and suffixes. Keep nondominated cost and peak-load labels per subset and last service. Combine the feasible orderings with subset partitioning. Only a completed solve establishes a local optimum for this region. The timed strategy caps each attempt at 8 ms within the search deadline. Fixed-work mode runs the bounded repair to completion.
5. Polish with the native route operators. Keep the global incumbent through rejected children and interrupted search. The optional final route master uses the same interface as other strategies.

## Comparing stages

| Python | Rust | Population worker |
|---|---|---|
| `population_inherit` | `PopulationInherit` | Inheritance, split mutations, Bellman decoding and local descent |
| `population_relink` | `PopulationRelink` | Also follows paths between parents |
| `population` | `Population` | Also runs exact local repair |
| `population_joint` | `PopulationJoint` | Same full solver with a joint-service peer |

Run from the checkout with the installed wheel. Append JSON instance paths for a supplied data set. Without paths the comparison uses four generated inputs.

```sh
python -m benchmarks.vrpddp.population --iterations 120
python -m benchmarks.vrpddp.population --seconds 5
```

An iteration means one generation for the population and one iteration for the ILS. They have different costs. Use timed runs to choose a deployment strategy. The benchmark independently checks the distances, coverage, loads, detailed output and split counts of each result.

The first worker’s `population` map counts seeds, inheritances, decodes, relink directions, accepted guide steps, repair calls, completed local proofs and raw repair gains. Counters for unobserved events may be absent. Keys ending in `_bests` attribute improvements of this worker’s incumbent to the source of a candidate including its polishing step. They do not measure a causal contribution. `paired`, `same_route_apart` and `cross_route` describe that worker’s best cover. The peer or the optional final master may return a better one.

The design draws on [Nagy et al.](https://doi.org/10.1287/trsc.2013.0501) for selective service splitting and [Hof and Schneider](https://doi.org/10.1002/net.21879) for path relinking. The repair uses an independent subset dynamic program. No external solver dependency is needed for the population worker.
