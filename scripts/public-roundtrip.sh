#!/usr/bin/env bash
# Run after building the release Rust binaries and the reconstructed Java JAR.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
bash benchmarks/public/hgs/build.sh
python3 benchmarks/public/bench.py --instance X-n101-k25 --mode iterations \
    --seed 17 --iterations 3 --solvers rust-baseline,rust-en,java-baseline,java-en,hgs \
    --out "$work"
python3 benchmarks/public/report.py "$work" --resamples 100
python3 - "$work" <<'PY'
import csv
from pathlib import Path
import sys

with (Path(sys.argv[1]) / "raw.csv").open(newline="") as stream:
    rows = list(csv.DictReader(stream))
expected = {"rust-baseline", "rust-en", "java-baseline", "java-en", "hgs"}
if len(rows) != len(expected) or {row["solver"] for row in rows} != expected:
    raise SystemExit("public runner did not report all smoke-test arms")
for row in rows:
    if row["status"] != "verified" or row["iterations"] != "3":
        raise SystemExit(f"public runner regression: {row}")
print("Public runner and report round trip passed for five solver arms.")
PY
