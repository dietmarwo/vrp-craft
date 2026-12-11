# Appendix selector reference and Rust parity

This reference reconstructs Fig. 8 (seed), Figs. 10–11 (PFD), Figs. 12–13 (DDD)
and Fig. 14 (EN). The Java and native Rust replay tools exercise selection
against the same snapshot. The Rust engine applies selection before removal
and reinsertion. [arXiv:2602.23092v2](https://arxiv.org/abs/2602.23092v2)

From the project directory, with Java and `javac` from JDK 21 on `PATH`:

```sh
validation/selectors/replay.sh
validation/selectors/bridge.sh
validation/selectors/check.sh
python3 validation/selectors/differential.py
```

The check compiles both runners in fresh temporary directories twice and
compares both runs with the checked-in JSONL. The bridge compiles against the
pristine vendored AILS-II source. It builds a feasible four-route
`Solution` using the vendored `E-n22-k4.vrp` and the saved internal customer
lists in `fixtures/e-n22-routes.txt`. It checks that solution with upstream
validation, exports its feature view, runs all four selectors on fresh masks
and checks that the original snapshot is unchanged. The seeded AILS-II
iteration replay has its own runner under `validation/java`.

## Feature view and provenance

| Label | Source or decision | Interpretation |
|---|---|---|
| Upstream-observed | `Solution.Solution`, `Perturbation.Concentric` | `solution` is customer-only. With internal depot ID 0, customer ID `id` maps to `solution[id-1]`. The concentric removal loop skips KNN entries equal to 0 within its first `omega` slots and can return fewer than `omega` customers. |
| Upstream-observed | `Data.Instance.readCoord/readDistMatrix`, `Data.NodeKnn.compareTo` | Raw KNN excludes self and can include depot for customer rows. The depot's own row excludes itself. Distance ties retain ascending ID because the candidate objects are filled in that order and Java's object sort is stable. Width is `min(config.knnLimit, n-1)`, with default limit 100. EUC_2D sorts on the result of `distCalc` before storing matrix entries as floats. The explicit LOWER_ROW reader instead sorts on stored entries. |
| Upstream-observed | `Solution.Route`, `Solution.Solution.clone` | Every route has its own depot node named 0. Walking past that node returns to the first customer of that route. Customer records carry demand, membership and both route links. |
| Appendix-observed | Fig. 8 and Figs. 10–14 | The listed selector accesses IDs directly in the node array and assumes depot 0. Seed copies raw leading KNN entries in its KNN branch. PFD checks membership before each rank draw, has fresh frequency per call and marks accepted candidates. The seed and PFD walks skip a route depot and write membership regardless of the previous membership flag. DDD and EN explicitly exclude depot and seek an eligible anchor before checking whether the quota is zero. |
| Reconstructed | Fixture node adapter | The ID-indexed array has a separate depot entry. Route-local sentinels form doubly linked cycles with their customers. A fresh mask starts true everywhere, including the global depot, unless the fixture marks entries ineligible. A selector write affects only the fixture copy. The `average_nodes` argument is unused in all four listings and is omitted. |
| Reconstructed | KNN input | Explicit rows keep their supplied order, including short or intentionally invalid rows. The bridge copies upstream raw rows without filtering. Synthetic `auto` excludes self, includes depot among possible customer neighbors, applies the upstream comparison to the fixture's float distances, breaks ties via ascending ID and truncates to 100. It cannot recover ordering lost by float conversion from upstream's pre-conversion distances. |
| Reconstructed | Work cap | One unit is charged before each outer selector pass and each top-level random draw, including anchor retries. A zero quota preserves any pre-loop draws in the listing. The cap bounds nontermination and retains the observed draw and mask-write prefix. |
| Production adaptation | Perturbation contract | Require exactly the quota of distinct eligible customer IDs before editing any route. When raw selection is unusable, the integrated engine counts the rejected selection and fills the quota with the lowest customer IDs. A zero quota returns with no draws. |

Numeric behavior follows the Java listings. The PFD threshold comparison uses
the double literal `0.8` with a float draw and the score uses double
`Math.exp`. DDD casts `Math.pow(0.9, radius)` to float before multiplying by
demand and adding float jitter. The queue key then widens to double. Ties use
Java `PriorityQueue` behavior with no secondary key. EN works in node-array
order within each shell. Its exact threshold is inclusive and its radius grows
by two units. Use matrix values in the units under test.

## Fixture format

`validation/selectors/replay.sh path.tsv` reads one case per row under this
tab-separated header:

```text
case	selector	quota	work_limit	random	distances	knn	routes	demands	ineligible
```

- `case` is a lowercase ASCII name with digits, underscores or hyphens.
  `selector` is `seed`, `pfd`, `ddd` or `en`.
- `distances` contains semicolon-delimited matrix rows, each with
  comma-delimited decimal float values (or `Infinity` for the diagnostic unreachable-distance case). `demands` contains one float per ID.
  Both include depot 0. An explicit `knn` lists semicolon-delimited rows in
  the same ID space, while `auto` derives rows from the supplied matrix.
- `routes` contains semicolon-delimited customer ID lists. Every customer
  must appear once. Sentinel links are derived from that ordering.
  `ineligible` lists the initially unavailable IDs. Use `-` for an empty
  integer list or empty route.
- `random` is either `seed:<signed-64-bit integer>` for Java `Random`
  or `draws:<tokens>`. For scripts, use comma-separated `i:value`,
  `f:value` and `d:value` tokens. An empty script is `draws:`.
  Draw type, bounds and full script consumption are checked.
- The output has status `sequence`, `invalid_output`, `exception` or
  `work_limit`. It includes the raw returned order (or null),
  membership masks before and after, every mask write in order (including
  repeated writes), consumed draws, work count, anomalies and exception class.
  Integer draw records include their origin and exclusive bound. Float and
  double results are exact hexadecimal literals. A failing integer draw
  records its invalid range with `error` in the value position.

The saved cases cover depot wraparound, nearest-neighbor depot entries, a
copied ineligible ID, an invalid neighbor index, exhausted anchors, PFD's
above-one rank threshold and duplicate walk, DDD jitter and heap ties, EN
array order versus distance order, zero distances, sparse shells, unit scaling
and a radius case stopped at the work limit. A selector exception or work limit
can follow successful mask writes. The differential runner compares those prefixes, returned orders, eligibility
masks, random draws by exact bits, work counts and outcome classifications.

## Rust replay and qualification

EN and DDD group available customers by the first shell that admits them.
The first shell is the positive ceiling of the distance divided by the radius
increment, bounded below by one. Both increments are powers of two, so the
float radius stops increasing after shell 2²⁴. Distances beyond that
radius never qualify. The implementation charges skipped empty shells to
the work count and scans admitted customers in ascending ID order. DDD
draws jitter for the entire shell and preserves Java heap ordering for ties,
including when the quota is met partway through draining the queue.

The native selector has its own Java-compatible RNG, seeded with the base
solve seed plus four. Its integer method matches Java `nextInt(origin, bound)`,
including the low-bit path for power-of-two widths. The production work cap is
`max(1024, 64 * n + 4 * quota)`, where `n` includes the depot. A cap failure can
occur when anchors are exhausted, PFD makes no progress, or admissible distances
require too many radius steps. Raw replay takes its work cap from each fixture.

The default differential run compares 33 frozen examples, four traces from
the native Java `Solution` snapshot, and 1,600 generated snapshots per
selector. It requires at least 1,000 successful sequence comparisons per
selector and records expected invalid outputs, exceptions and capped runs
alongside them. The generated inputs vary orders, route counts, masks, quotas,
demands, distance scales, KNN policies and RNG seeds. The saved results are
in `evidence/selector-differential.txt`.
