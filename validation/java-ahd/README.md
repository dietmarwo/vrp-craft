# Reconstructed Java AHD

`build.sh` compiles the vendored AILS-II checkout with the Stage 2 seeded
instrumentation and a separate AHD integration patch. The build reuses the
Java appendix implementations in `validation/selectors/src`. The upstream
source tree and Stage 2 binaries are left intact.

```sh
validation/java-ahd/build.sh
java -Dreplay.seed=4096 -Dreplay.trace=true -Dreplay.moves=true \
  -jar target/java/ahd.jar -file vendor/ails-java/data/E-n22-k4.vrp \
  -selector pfd -stoppingCriterion Iteration -limit 12 -best -1 -varphi 20 -gamma 3
validation/java-ahd/check.py --sweep 8
```

The seeded search retains the original operator and insertion heuristic
draws. It calls the selected appendix algorithm with `floor(omega)` and
applies the operator's original shuffle and reinsertion to the selected IDs.
The appendix sees a snapshot with depot 0, private route-depot links,
customer demands, the upstream stored float matrix, ordered upstream KNN
rows and fresh eligibility. It cannot change live route links or eligibility.
Its independent Java Random uses seed + 4. The work cap counts one unit
per public random draw and each loop step instrumented in the appendix
adapter. The limit is `max(1024, 64 * dimension + 4 * quota)`.

A raw sequence containing depot, repeated or otherwise ineligible IDs, or
an exception/work-cap result, triggers deterministic completion using the
first quota eligible customers in increasing ID order. The entire raw
sequence is replaced. Removal and reinsertion run only with a valid complete
selection. The search discards a candidate if repair exhausts the upstream
flexible fleet's allocated route slots and retains the existing reference
and incumbent. A Java route's internal name can survive compaction, so move
diagnostics identify routes by active array slot.

The harness compares all phase states, move and repair-opening diagnostics,
random draws, selector orders and adaptive acceptance state. Independently
recomputed route coverage, capacity and objective are checked. The curated
suite uses the five baseline cases from `validation/parity` plus a narrow-KNN
X-n101 case and a sparse synthetic route. The narrow KNN forces raw access
failure for seed/PFD. The sparse geometry forces DDD/EN to reach the work cap.
The suite records fallback counts and separates available raw anomaly types.

| Added trace record | Fields following the name |
|---|---|
| `selector_rng` | iteration, draw type (`index`, `float`, `double`), lower bound, upper bound, value |
| `selector` | iteration, selector name, quota, `ok` or `completed`, raw ordered IDs, applied ordered IDs |

Float and double draws record their raw hexadecimal bits. Their bound
fields are `-`. A failed selector call has an empty raw-order field. All
trace IDs are internal, with depot 0 and external CVRPLIB ID = internal ID + 1.

## Benchmark mode

Tracing is disabled by default. Choose `-selector baseline`, `seed`,
`pfd`, `ddd` or `en`. Use `-warmupIterations N` to run a separate unmeasured
search in the same JVM and create fresh RNGs for the measured search.
Iteration runs use `-stoppingCriterion Iteration -limit N -best -1`.
Time runs accept fractional seconds. Adding `-includeSetup true` to a
time run charges parser, distance/KNN construction and measured solver
setup to the budget. It excludes JVM startup and warmup. The wrapper checks
the monotonic deadline at phase boundaries and preserves the best feasible
plan available at its last successful check. An in-flight phase can finish
after the deadline. The timing record includes that elapsed time.

```sh
java -Dreplay.seed=4096 -jar target/java/ahd.jar \
  -file vendor/ails-java/data/E-n22-k4.vrp -selector en \
  -stoppingCriterion Time -limit 0.2 -includeSetup true -best -1 \
  -varphi 20 -warmupIterations 20
```

An incumbent is emitted as `result`, completed/entered iterations,
objective and ordered depot-terminated routes. The `metrics` line contains
setup ns, first feasible ns from search start, search ns including
initialization, selector ns, accepted move count, repair attempts and
selector fallback count. A deadline without a feasible result emits
`status<TAB>no_feasible_found<TAB>deadline` and exits with code 3.
The untraced benchmark incumbent preserves the initialized feasible plan.
Iteration replay follows the upstream best-objective sentinel behavior to
make the trace comparable. This adapter exercises the upstream flexible
fleet; the native dispatch release enforces its own fixed-fleet contract.
