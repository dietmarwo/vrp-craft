#!/usr/bin/env bash
# Run on exactly eight allowed CPUs, for example taskset -c 0-7 bash ...
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$(realpath "$1")
manifest=$(realpath "$2")
export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 MKL_NUM_THREADS=1
export PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
unset REPAIR_MASK
tools=benchmarks/repair8
mkdir -p "$out/logs"
baseline="$out/freeze/bin/baseline"
candidate="$out/freeze/bin/candidate"
python3 "$tools/fixed.py" run --baseline "$baseline" --candidate "$candidate" \
  --counts "$out/calibration/counts.json" --output "$out/fixed" | tee "$out/logs/fixed"
python3 "$tools/audit.py" --fixed "$out/fixed" | tee "$out/logs/fixed-audit"
resume=()
if [[ -e "$out/deadlines/settings.json" ]]; then resume+=(--resume); fi
python3 "$tools/deadlines.py" run --manifest "$manifest" --output "$out/deadlines" \
  --baseline "$baseline" --candidate "$candidate" --build-info "$out/freeze/build.json" \
  --cpus "$(python3 -c 'import os; print(",".join(map(str,sorted(os.sched_getaffinity(0)))))')" \
  "${resume[@]}" | tee "$out/logs/deadlines"
python3 "$tools/audit.py" "$out/deadlines" --fixed "$out/fixed" | tee "$out/logs/audit"
python3 "$tools/report.py" "$out/deadlines" --fixed "$out/fixed" --out "$out/report" "${@:3}"
