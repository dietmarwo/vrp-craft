#!/usr/bin/env bash
# One-off correctness suite for a new eight-worker build. No timed campaigns.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_NET_OFFLINE=true PYTHONDONTWRITEBYTECODE=1 RUST_TEST_THREADS=1
py=${PYTHON:-python3}
reference=${1:?Usage: scripts/qualify-parallel8.sh PATH-TO-PINNED-SOLVER [OUTPUT-JSON]}
replay_args=()
if [[ -n ${2:-} ]]; then replay_args=(--out "$2"); fi
bash scripts/qualify.sh
cargo test --locked --all-features --all-targets -- --test-threads=1
for name in designed tuned; do
    target/release/ails-rust candidate-check "$name"
done
PARALLEL8_TEST_CHECKER="$reference" "$py" -m unittest discover -s benchmarks/parallel8 -p 'test_*.py'
"$py" benchmarks/parallel8/replay.py --reference "$reference" \
   --candidate target/release/ails-rust "${replay_args[@]}"
