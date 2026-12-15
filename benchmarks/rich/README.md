# Rich routing qualification

Run with the built wheel installed in the active Python environment.

```sh
python benchmarks/rich/qualify.py > rich-qualification.json
```

The benchmark uses only the Python standard library and the public
`vrp_craft.rich` interface. It generates 128 original tiny instances, with
eight deterministic seeds for each of the 16 feature combinations. Each
combination has six instances with planted feasible plans and two deliberately
infeasible instances. The cases include asymmetric nonmetric costs and times,
unavailable links, waiting, closing and shift boundaries, vehicle eligibility,
fixed and variable costs, oriented service, Gamma zero and full protection,
and full-load scenarios.

For each tiny instance, the oracle tries every task permutation, every
contiguous split of that order across the indexed vehicles, and every service
mode product. Every plan appears in this enumeration by concatenating its
vehicle routes. The oracle caches repeated route calculations but obtains
their costs, loads, service times, and feasibility from the input fields.
The benchmark independently audits every solver witness and compares both the
total and the route-level details with the public checker.

The 24- and 36-task runs exercise all four features under two different load
models. Each instance uses three search seeds with separate cold and warm
runs. A planted warm plan gives a checked upper bound for each run. These
instances have no exhaustive reference optimum.

The command emits a JSON summary and per-run work, stop reasons, costs, and
local elapsed times. Exit status 1 indicates an invalid answer, a disagreement
with the exact oracle, or an inconsistency in the generated cases. Relative
heuristic gaps use `(incumbent - optimum) / max(1, abs(optimum))`. Positive
gaps and missing cold incumbents are reported separately. Use `--help` to
adjust the deterministic work limits.

For a separate stress test, run the following command.

```sh
python benchmarks/rich/qualify.py --stress --large-work 100000 > stress.json
```

Add `--until-limit` to either command to run the heuristic with
`until_limit=True`, which keeps searching until the work limit.

The stress sweep selects 40 additional combined instances, eight at each of
18, 30, 42, 54 and 72 tasks. Each uses three seeds and both cold and warm starts. Each
warm start certifies feasibility. A missing cold answer counts as a miss even
if the search terminates early. This sweep skips the tiny oracle suite.
