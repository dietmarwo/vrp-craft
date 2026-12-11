#!/usr/bin/env bash
# Run in a freshly unpacked source tree with Rust, a JDK and Python on PATH.
set -euo pipefail
cd "$(dirname "$0")/.."
export PYTHONDONTWRITEBYTECODE=1
export CARGO_NET_OFFLINE=true
(cd vendor/ails-java && sha256sum --quiet -c SHA256SUMS)
(cd reference-binaries && sha256sum --quiet -c SHA256SUMS)
cargo test --locked --all-targets
cargo build --locked --release --bins
scripts/cli-roundtrip.sh
scripts/dispatch-roundtrip.sh
validation/selectors/check.sh
python3 validation/selectors/differential.py
validation/instances/check.sh
python3 validation/parity/check.py --sweep 20
python3 validation/parity/accepted_moves.py --rust-binary target/debug/replay
python3 validation/parity/extended.py
python3 validation/improvement/check.py --full
python3 validation/java-ahd/check.py --sweep 8
python3 benchmarks/public/test_bench.py
scripts/public-roundtrip.sh
python3 benchmarks/public/audit.py
