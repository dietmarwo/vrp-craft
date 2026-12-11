#!/usr/bin/env bash
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../.." && pwd)
out="$root/target/public-hgs"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$here"/upstream && sha256sum --quiet -c ../SHA256SUMS)
cp "$here"/upstream/Program/{*.cpp,*.h} "$work/"
(cd "$work" && patch --quiet -p1 < "$here/benchmark.patch")
mkdir -p "$out"
c++ -O3 -DNDEBUG -std=c++11 -I "$work" "$here/driver.cpp" \
    "$work"/{Genetic,Individual,LocalSearch,Params,Population,Split}.cpp -o "$work/hgs"
mv "$work/hgs" "$out/hgs"
echo "$out/hgs"
cc -O2 -Wall -Wextra "$here/../meter.c" -o "$work/meter"
mv "$work/meter" "$out/meter"
