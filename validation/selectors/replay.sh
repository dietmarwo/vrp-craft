#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
"${JAVAC:-javac}" -encoding UTF-8 -d "$build" "$root"/src/*.java
java -cp "$build" SelectorReplay "${1:-$root/fixtures/selectors.tsv}"
