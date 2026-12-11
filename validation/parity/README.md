# Java/Rust AILS-II differential checks

Run `validation/parity/check.py` from the Rust project root with Cargo,
a JDK and Python 3. It builds both references, verifies the saved Java
iteration, reruns each seeded Java case for determinism and compares it
to the Rust `replay` binary. `--java-only` skips Rust. `--case N` runs one
of the cases below. `--sweep N` extends the check with N additional seeds
per instance, each with a six-iteration budget. `--rust-binary PATH` uses
an existing replay binary. Build that binary with Cargo feature
`move-replay` for the default comparison. `--phase-only` skips move and
route-open events.

| Case | Instance | Seed | Iterations | Varphi | Gamma | Coverage |
|---:|---|---:|---:|---:|---:|---|
| 0 | X-n10 | 0 | 1 | 9 | 30 | Single route, Concentric |
| 1 | X-n10 | 4096 | 12 | 9 | 3 | Both operators, adaptive updates |
| 2 | E-n22-k4 | 0 | 1 | 20 | 30 | Explicit matrix, saved full Java replay |
| 3 | E-n22-k4 | 4096 | 12 | 20 | 3 | Both operators and inter-route moves |
| 4 | X-n101-k25 | 7 | 12 | 40 | 3 | Repair opens a 26th route during initialization |

Each output uses tab-separated fields. Route lists use semicolon-separated
routes and comma-separated internal IDs including both depot endpoints.
The checker recomputes phase costs and customer coverage. Starting with
each repair result, it also checks capacity and nonempty routes.

| Event | Fields after event name |
|---|---|
| `rng` | iteration, draw site, upper bound, returned index |
| `state` | iteration, phase, objective, ordered routes |
| `removed` | iteration, customer IDs in collection order |
| `ordered` | iteration, customer IDs after shuffle |
| `adapt` | iteration, edge distance, ideal distance, selected operator's omega for its next use, eta, integer acceptance threshold, acceptance flag |
| `result` | iterations, final best objective, ordered routes |

Phase order at iteration 0 is construct, repair, local, reference, best.
Subsequent iterations include perturb, repair, local, acceptance update,
reference and best, with draws and removed and ordered sequences logged
in their original positions. Only adaptive float fields allow numerical
tolerance, 1e-12 absolute/relative. Objective, routes and acceptance match
exactly.

Optional Java diagnostic events include `open` (iteration, phase, new active
route count) and `move` (iteration, phase, inter/intra, type, route slots A/B,
endpoints a/b/prevA/prevB, cost delta, evaluation cost, gain, old paths A/B,
new paths A/B, load deltas A/B). These events are saved in the Java replay
fixture and appear with the first differing phase/event. An unset predecessor
is `-`. Both route columns refer to the same route during intra-route
operations. The default differential check compares those records in event order.
Only the move evaluation ratio permits the same float tolerance as the
adaptive state.

Run `python3 validation/parity/accepted_moves.py` from the project root to
recheck the frozen move coverage in [accepted_moves.csv](accepted_moves.csv).
For both solvers it reconstructs the arc sum, load change, and repair excess
from the four route snapshots on each accepted move. The five fixed cases
exercise all six move types across 1,207 accepted moves and one route opening.
Both E-n22-k4 seed 4096 and X-n101-k25 seed 7 exercise all six.
