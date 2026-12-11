# Large coordinate instances

Coordinate instances with more than 2,048 nodes use on-demand arc costs by default. Explicit matrices retain their serialized weights. Distance ranks use the same f64 Euclidean expression as the dense path. Rounded mode ranks by the rounded value and gives equal distances ascending internal IDs. Unrounded mode ranks with f64 and narrows each returned arc to the same f32 that the dense reference stores. The polar formula and validation also match the dense Rust path. The scaled path does not change the requested KNN limit or the selector traversal order.

Preprocessing evaluates each coordinate row and selects and orders its exact KNN prefix. It uses O(n²) distance evaluations and O(nk + n) memory for k neighbors per node. The same loop verifies the rounded range and obtains exact extrema. Search computes individual arc costs on demand. Its initial insertion scan caches current outgoing route links and reuses an evaluated arc between consecutive candidates while preserving candidate order, arithmetic grouping, and the original tie decision.

## One-worker measurements

Release build with rustc 1.85.1 on AMD EPYC 9V45. Inputs are unchanged AGS files at the pinned upstream commit `e631331c76f001e652af9895e27f0fd8da8698c0`. The scale test uses rounded Euclidean distance and 100 neighbors. Each measurement was one process and one sample. Max RSS is Linux child process `ru_maxrss`. Load time includes parsing, distances and KNN. Solver wall time includes loading and writing routes.

| Instance | Nodes including depot | Storage | Load seconds | Peak RSS KiB | Ordered KNN fingerprint | All-arc fingerprint |
|---|---:|---|---:|---:|---|---|
| Leuven1 | 3,001 | Dense | 0.517 | 154,812 | `63001447a72f76f0` | `6a391968cec1b91f` |
| Leuven1 | 3,001 | On demand | 0.065 | 8,576 | `63001447a72f76f0` | `6a391968cec1b91f` |
| Flanders2 | 30,001 | On demand | 5.859 | 33,344 | `4b3cce33cb6137ba` | — |

The Leuven1 comparison covers 9,006,001 directed arc positions and 300,100 ordered neighbor entries. Automated tests also compare every distance bit, each exact integer arc, the extrema, and each ordered KNN row across controlled dense and on-demand fixtures. The full AILS-II replay after caching construction links matched 3,132 events, including 1,207 applied moves, over five Java/Rust cases.

| Instance | Baseline iterations, seed 0 | Solver wall seconds | First feasible seconds | Peak RSS KiB | Independently checked cost | Vehicles |
|---|---:|---:|---:|---:|---:|---:|
| Leuven1 | 5 | 1.271 | 0.807 | 9,216 | 209,690 | 203 |
| Flanders2 | 1 | 58.944 | 47.226 | 36,248 | 5,067,519 | 256 |

These rows measure initialization and short runs. They use the flexible reference fleet and do not estimate BKS-quality gaps at the paper's time budgets.

## Reproduction

From the crate root with an upstream checkout at the pinned revision:

```bash
ref=/path/to/AILS-CVRP/data
validation/instances/profile.sh "$ref/Leuven1.vrp" dense --all-arcs
validation/instances/profile.sh "$ref/Leuven1.vrp" on-demand --all-arcs
validation/instances/profile.sh "$ref/Flanders2.vrp" auto
validation/instances/check.sh
python3 validation/parity/check.py
cargo build --release --bin ails-rust
target/release/ails-rust solve "$ref/Leuven1.vrp" --selector baseline --iterations 5 --seed 0 > /tmp/Leuven1.routes
target/release/ails-rust check "$ref/Leuven1.vrp" /tmp/Leuven1.routes
target/release/ails-rust solve "$ref/Flanders2.vrp" --selector baseline --iterations 1 --seed 0 > /tmp/Flanders2.routes
target/release/ails-rust check "$ref/Flanders2.vrp" /tmp/Flanders2.routes
```

| Input | SHA-256 |
|---|---|
| Leuven1.vrp | `5322c329ab2553dcf36d778e2b87de0601a2ed5a2f68d8fb65cebd500c35d06c33` |
| Flanders2.vrp | `6aeab42997d8c7fdacd96016ea1931e5a4631c7a1e0d5c5c9f9365cddef679ee` |
