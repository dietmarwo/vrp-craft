#!/usr/bin/env bash
# Pin this wrapper with taskset and use the frozen solver's Python environment.
set -euo pipefail

if (( $# != 4 )); then
    echo "Usage: $0 PANEL CHECKER BENCHMARK_BINARY OUTPUT_DIRECTORY" >&2
    echo "PANEL must contain case directories with input.json, full.json and short200.json." >&2
    exit 2
fi

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
panel=$1
checker=$2
binary=$3
output=$4
mkdir -p -- "$output"

python "$script_dir/screen.py" --panel "$panel" --binary "$binary" --method timed \
    --modes gross,net --budgets 200 --repeat 1 --counterbalance \
    --output "$output/timed200.jsonl"
python "$script_dir/review.py" summarize --ledger "$output/timed200.jsonl" \
    --output "$output/summary.json"
python "$script_dir/review.py" controls --panel "$panel" --output "$output/control-prefix.json"
python "$script_dir/review.py" audit --checker "$checker" --panel "$panel" \
    --ledger "$output/timed200.jsonl" --output "$output/nagy-audit.jsonl"
(
    cd -- "$output"
    sha256sum timed200.jsonl summary.json control-prefix.json nagy-audit.jsonl >SHA256SUMS
)
