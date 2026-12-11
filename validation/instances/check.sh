#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
validation/java/build.sh
temp=$(mktemp)
trap 'rm -f -- "$temp"' EXIT

while read -r instance dump rounded; do
    "${JAVA:-java}" -cp target/java/pristine Validation.InstanceDump -file "$instance" -rounded "$rounded" |
        awk -F '\t' '$1 == "dist" || $1 == "knn"' > "$temp"
    diff -u "validation/instances/$dump.tsv" "$temp"
done <<'FIXTURES'
vendor/ails-java/data/E-n22-k4.vrp E-n22-k4-rounded true
vendor/ails-java/data/X-n10.vrp X-n10-rounded true
vendor/ails-java/data/X-n10.vrp X-n10-unrounded false
vendor/ails-java/data/X-n101-k25.vrp X-n101-k25-rounded true
fixtures/duplicate-and-tie.vrp duplicate-and-tie-rounded true
fixtures/duplicate-and-tie.vrp duplicate-and-tie-unrounded false
fixtures/lower-row.vrp lower-row-rounded true
fixtures/wide-euclidean.vrp wide-euclidean-rounded true
FIXTURES

"${CARGO:-cargo}" test --test instance_and_checker
