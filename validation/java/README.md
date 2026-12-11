# Java AILS-II reference

The upstream files in `vendor/ails-java` are from commit
`e631331c76f001e652af9895e27f0fd8da8698c0`. The two builds share the same
runner. The pristine build compiles the vendored sources directly. The seeded
build copies the upstream sources and applies `patches/seeded-trace.patch`
to that copy. The runner, patch and diagnostics are validation code.

Run from the Rust project root with a JDK, Bash, GNU core utilities and
`patch` available.

```sh
validation/java/build.sh
java -jar target/java/pristine.jar \
  -file vendor/ails-java/data/E-n22-k4.vrp -limit 1 \
  -stoppingCriterion Iteration -best -1 -varphi 20
java -Dreplay.seed=0 -Dreplay.moves=true -jar target/java/seeded.jar \
  -file vendor/ails-java/data/E-n22-k4.vrp -limit 1 \
  -stoppingCriterion Iteration -best -1 -varphi 20
validation/parity/check.py --java-only
```

The first command produces a new stochastic upstream result. The sample in
`fixtures/pristine-E-n22-k4.txt` records the instance hash, toolchain,
configuration, final cost and routes from one such run. The saved seeded run
is compared byte-for-byte at the event level. The runner reports internal IDs
with depot 0. For these fixtures, external CVRPLIB IDs are internal IDs plus 1.

Dump Java's stored single-precision distance matrix and ordered KNN rows
using the pristine build.

```sh
java -cp target/java/pristine Validation.InstanceDump \
  -file vendor/ails-java/data/X-n10.vrp -rounded true -varphi 9
```

Each row starts with `dist` or `knn`, then the internal row ID and a
comma-separated list. Distances use eight-digit hexadecimal raw float bits.

## Active random calls

A JVM process runs one replay. `-Dreplay.seed` is a signed 64-bit decimal
seed. Addition of the owner offset wraps as a Java long. Each owner uses
Java Random's bounded `nextInt` including its internal rejection loop.
The trace records one event per public draw, including bound-one calls.

| Owner | Seed offset | Named sites in call order |
|---|---:|---|
| AILSII | 0 | `search.operator` |
| ConstructSolution | 1 | `construct.seed`, `construct.insert` |
| Sequential | 2 | `sequential.insertion`, `sequential.anchor`, `sequential.retry`, `sequential.shuffle_a`, `sequential.shuffle_b` |
| Concentric | 3 | `concentric.insertion`, `concentric.anchor`, `concentric.shuffle_a`, `concentric.shuffle_b` |
| OmegaAdjustment | — | Declares a Random field and performs zero draws |

Construction samples from the uninserted array by swapping with its tail.
Sequential redraws while its anchor is currently removed. Both operators
shuffle with two independent draws per candidate and may draw the same index
twice. Concentric scans the anchor's first omega KNN positions, skipping
depot occurrences without substituting a later position.

## Observed Java behavior

- Configuration defaults include gamma 30, ideal distance 15–30, epsilon
  0.01, eta 0.01–1, insertion heuristics Distance then Cost, and
  perturbation operators Sequential then Concentric. Use varphi no larger
  than the available KNN width for tiny inputs. The validation runner also
  accepts `-knnLimit` for direct comparison with the Rust runner.
- KNN starts from increasing internal ID, excludes self, includes depot
  for customer rows and uses a stable sort by distance. EUC_2D sorting uses
  the pre-float distance. Stored distances are float, while move arithmetic
  and route totals use double. Rounded EUC_2D narrows Math.round through a
  signed short. Explicit distance entries also narrow through a signed short.
  The explicit Java reader expects each strict-lower matrix row on its own
  line. The bundled E-n13-k4 has folded rows.
- Construction and perturbation use strict cost comparisons. Perturbation
  chooses the previous insertion position on a tie. Local search candidate
  sorting is stable on equal evaluation cost and gain. Feasibility sorts by
  evaluation cost then descending gain. Routes and route orientations retain
  their live order in traces.
- Java stops at its target objective or the iteration/time limit. The parity
  fixtures choose iteration mode and an unreachable target of -1 for these
  positive-cost inputs. Wall-clock reads only affect metrics in those runs.
  Initial construction is repaired and locally improved before the search
  loop. Java clones that result into its best solution immediately but leaves
  the best-objective comparison sentinel at MAX until the first iteration.
- Feasibility may open another route when it cannot repair with the current
  active routes. The pristine Java runtime exercises the upstream flexible
  fleet policy.
