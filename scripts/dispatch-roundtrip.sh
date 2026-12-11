#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
bin=target/release/ails-rust
model=vendor/ails-java/data/E-n22-k4.vrp
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
"$bin" solve "$model" --max-routes 4 --selector seed --iterations 20 > "$dir/yesterday"
"$bin" check "$model" "$dir/yesterday" --max-routes 4
"$bin" solve "$model" --exact-routes 4 --selector pfd --previous "$dir/yesterday" --incumbents "$dir/anytime" --write-projection "$dir/start" --iterations 10 > "$dir/today" 2>"$dir/today.log"
grep -q 'warm_start=accepted' "$dir/today.log"
grep -q '^incumbent iteration=0' "$dir/anytime"
grep -x 'unassigned' "$dir/start"
"$bin" check "$model" "$dir/today" --exact-routes 4
for s in ddd en; do
    "$bin" solve "$model" --max-routes 4 --selector "$s" --previous "$dir/today" --time-ms 50 > "$dir/$s"
    "$bin" check "$model" "$dir/$s" --max-routes 4
done
status=0
"$bin" solve "$model" --max-routes 1 --iterations 10 > "$dir/none" 2>"$dir/proof" || status=$?
test "$status" = 4
grep -q 'status=proven_infeasible' "$dir/proof"
status=0
"$bin" solve "$model" --max-routes 4 --time-ms 0 > "$dir/none" 2>"$dir/deadline" || status=$?
test "$status" = 3
grep -q 'status=no_feasible_found' "$dir/deadline"
echo 'Fixed-fleet route round trips, projection, checked-incumbent stream and exit statuses passed.'
