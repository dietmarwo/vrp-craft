#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
upstream="$root/../../vendor/ails-java"
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
mapfile -d '' -t upstream_sources < <(find "$upstream/src" -name '*.java' -print0 | sort -z)
"${JAVAC:-javac}" -encoding UTF-8 -d "$build" "${upstream_sources[@]}" "$root"/src/*.java "$root"/bridge/BridgeSmoke.java
java -cp "$build" BridgeSmoke "$upstream/data/E-n22-k4.vrp" "$root/fixtures/e-n22-routes.txt" "$@"
