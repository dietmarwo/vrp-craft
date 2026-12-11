#!/usr/bin/env bash
# Verify the cumulative port and recheck archived evidence without running time-budgeted campaigns.
set -euo pipefail
cd "$(dirname "$0")/.."
py=${PYTHON:-python3}
export CARGO_NET_OFFLINE=true PYTHONDONTWRITEBYTECODE=1
bash scripts/qualify.sh
cargo test --locked --offline --all-features --all-targets
for selector in designed tuned; do
    target/release/ails-rust candidate-check "$selector"
    target/release/ails-rust candidate-info "$selector"
done
"$py" evolution/test_campaign.py
"$py" evolution/compare_replays.py evolution/evidence/operational-resume evolution/evidence/operational-fresh
"$py" scripts/audit-evolution.py
for arm in published-static parameter-only; do
    "$py" evolution/tuning/verify.py --train evidence/operational/inputs/train/manifest.json \
      --selection evidence/operational/inputs/selection/manifest.json --arm "evolution/tuning/evidence/$arm"
done
"$py" benchmarks/operational/test_report.py
"$py" benchmarks/operational/test_import_days.py
"$py" benchmarks/operational/test_adapters.py
"$py" - <<'PY'
from pathlib import Path
import sys
sys.path.insert(0,"benchmarks/operational")
from workload import validate_freeze
f=validate_freeze(Path("evidence/operational/freeze.json"))
print("Verified held-out freeze",f["sha256"])
PY
"$py" benchmarks/operational/audit.py evidence/operational/primary evidence/operational/long evidence/operational/public100 evidence/operational/public100-k26
echo "Stages 0–7 qualification passed."
