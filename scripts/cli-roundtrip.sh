#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
bin=target/release/ails-rust
model=vendor/ails-java/data/E-n22-k4.vrp
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
"$bin" solve "$model" --iterations 30 --seed 41 > "$work/routes"
grep -Fx 'cost 375' "$work/routes"
"$bin" check "$model" "$work/routes" --max-routes 4
"$bin" check "$model" "$work/routes" --exact-routes 4
"$bin" solve "$model" --iterations 0 --seed 0 --unrounded > "$work/floating"
"$bin" check "$model" "$work/floating" --unrounded
bad() {
    if "$bin" check "$model" "$@" > "$work/diagnostic" 2>&1; then
        echo 'unexpected acceptance' >&2
        exit 1
    fi
    cat "$work/diagnostic"
}
sed 's/^cost .*/cost 0/' "$work/routes" > "$work/wrong-cost"
bad "$work/wrong-cost"
sed 's/^route 2 /route 01 /' "$work/routes" > "$work/double-trip"
bad "$work/double-trip"
bad "$work/routes" --max-routes 3
