#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
validation="$root/validation/java"
source="$root/vendor/ails-java/src"
build="$root/target/java"
javac="${JAVAC:-javac}"
jar="${JAR:-jar}"

mkdir -p "$build"
work=$(mktemp -d "$build/.build.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/pristine" "$work/seeded" "$work/source"
cp -R "$source/." "$work/source/"
patch --quiet --forward -d "$work/source" -p1 < "$validation/patches/seeded-trace.patch"

mapfile -d '' -t pristine_sources < <(find "$source" "$validation/src" -name '*.java' -print0 | sort -z)
mapfile -d '' -t seeded_sources < <(find "$work/source" "$validation/src" "$validation/seeded" -name '*.java' -print0 | sort -z)

"$javac" -encoding UTF-8 -d "$work/pristine" "${pristine_sources[@]}"
"$javac" -encoding UTF-8 -d "$work/seeded" "${seeded_sources[@]}"
"$jar" --create --file "$work/pristine.jar" --main-class Validation.Baseline -C "$work/pristine" .
"$jar" --create --file "$work/seeded.jar" --main-class Validation.Baseline -C "$work/seeded" .
for artifact in pristine seeded pristine.jar seeded.jar; do
    rm -rf -- "$build/$artifact"
    mv -- "$work/$artifact" "$build/$artifact"
done
