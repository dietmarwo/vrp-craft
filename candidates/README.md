# Native candidate source

The version 1 format describes a removal selector for AILS-II. Cargo validates the source and lowers each designed score to a native Rust function. The solver links that function with the selected search strategy. An 8,192-byte source limit and a 96-token expression limit bound the generated function. Candidate declarations cannot introduce imports, system calls, recursion, loops, allocations, or writes to route state.

## Designed selector

```text
AILS-CANDIDATE 1
kind=designed
strategy=rank
anchor=random
score=saving 0.1 * anchor 1 + log1p - noise 0.5 * +
```

The header occupies the first line. Blank lines and lines beginning with `#` after the header are allowed. Each declaration appears once. The score uses whitespace-separated reverse Polish notation. Numeric literals and arithmetic results must be finite. Operators are `+`, `-`, `*`, `/`, `min`, `max`, `abs`, `log1p` and `sqrt`. Subtraction and division use the earlier stack operand on the left. One finite score remains at the end.

| Declaration | Values |
|---|---|
| `strategy` | `rank` scores the eligible customers once. `greedy` scores the remaining eligible customers after every selection. |
| `anchor` | `depot` uses internal ID 0. `random` draws a uniform anchor from initially eligible customers in ascending ID order. `demand` takes the initially eligible customer with highest demand, breaking ties by lowest ID. |

| Score input | Value for the eligible customer being scored |
|---|---|
| `demand` | Customer demand |
| `depot` | Distance to the depot |
| `anchor` | Distance to the initial anchor |
| `last` | Distance to the most recently selected customer, or to the anchor at the start |
| `saving` | Cost of the two arcs incident to the customer minus the replacement arc cost |
| `successor` | Distance to the true route successor, including the depot |
| `same_route` | 1 when the customer and initial anchor share a route, or 0 otherwise |
| `step` | Customers selected in this call so far, always 0 with `rank` |
| `noise` | A fresh seeded uniform double in `[0, 1)` per scored customer, reused for any repeated reference in the same expression |

Each pass scores customers in ascending ID order and selects the highest scores with ties broken by lowest ID. The selector emits the requested quota of distinct eligible customer IDs and clears only those IDs in its temporary mask. The route engine owns unlinking and reinsertion. A designed selector's raw output is validated before any route mutation. Nonfinite computations, output abnormalities and exhausted selector work return a typed failure. A normal solver deadline can interrupt a candidate pass.

## Parameter-only selector

```text
AILS-CANDIDATE 1
kind=tuned
base=seed
walk_threshold=0.25
```

Each base keeps its published algorithm, random draw sites, and fallback policy. Omitted constants retain their published values. For a tuning run, pass the same assignments as a comma-separated `--selector-params` value with `--selector seed|pfd|ddd|en`.

| Base | Constants and published defaults |
|---|---|
| `seed` | `walk_threshold=0.5` |
| `pfd` | `walk_threshold=0.8`, `initial_frequency=0.5`, `rank_decay=1`, `frequency_decay=0.95` |
| `ddd` | `shell_step=1`, `shell_decay=0.9`, `demand_weight=1`, `noise_weight=1`, `distance_offset=1` |
| `en` | `shell_step=2` |

The walk threshold is in `[0,1]`, the PFD frequency and decay constants in `(0,16]`, the shell step a power of two from 0.5 to 64, the shell decay in `(0,1]`, the DDD weights in `[0,64]` and the distance offset in `(0,64]`. With the published PFD eligibility rules, a frequency reduction happens after its customer has already been excluded from the remainder of that call.

## Build, inspect and verify

Place frozen sources at `candidates/frozen-designed.ails` and `candidates/frozen-tuned.ails` to include both selectors in a standard build. `AILS_CANDIDATE_FILE` overrides the slot for the supplied source's kind. `AILS_TUNED_FILE` can also supply the tuned slot. The build hashes the exact source bytes using `sha256sum`. The resulting executable can run without the source files, Cargo or model access.

```sh
AILS_CANDIDATE_FILE="$PWD/path/to/proposal.ails" cargo build --offline --release --bin ails-rust
target/release/ails-rust candidate-info designed
target/release/ails-rust candidate-source designed
target/release/ails-rust candidate-check designed
target/release/ails-rust solve fixtures/duplicate-and-tie.vrp --selector designed --iterations 25 --max-routes 5 > routes.txt
target/release/ails-rust check fixtures/duplicate-and-tie.vrp routes.txt --max-routes 5
```

`candidate-info` prints the SHA-256, `candidate-source` prints the exact Rust lowering, and `candidate-check` checks the linked selector on a fixed feasible multi-route state with full and sparse eligibility masks over 32 seeds. Designed qualification checks raw order and mask writes. Tuned qualification checks equivalence to the parameterized published selector. A designed failure exits with status 5 and a `selector_failure` code. A normally completed solve reports selector calls, published fallbacks, and the compiled source hash where applicable.
