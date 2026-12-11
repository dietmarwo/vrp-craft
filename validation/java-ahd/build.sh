#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
validation="$root/validation"
build="$root/target/java"
mkdir -p "$build"
work=$(mktemp -d "$build/.ahd.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/source" "$work/classes"
cp -R "$root/vendor/ails-java/src/." "$work/source/"
cp -R "$validation/java/src/." "$work/source/"
cp -R "$validation/java/seeded/." "$work/source/"
cp -R "$validation/java-ahd/src/." "$work/source/"
{
    printf 'package AHD;\n\n'
    cat "$validation/selectors/src/AppendixSelectors.java"
} > "$work/source/AHD/AppendixSelectors.java"
patch --quiet --forward -d "$work/source" -p1 < "$validation/java/patches/seeded-trace.patch"
patch --quiet --forward -d "$work/source" -p1 < "$validation/java-ahd/patches/integration.patch"

mapfile -d '' -t sources < <(find "$work/source" -name '*.java' -print0 | sort -z)
"${JAVAC:-javac}" -encoding UTF-8 -d "$work/classes" "${sources[@]}"
"${JAR:-jar}" --create --file "$work/ahd.jar" --main-class AHD.Main -C "$work/classes" .
mv -f -- "$work/ahd.jar" "$build/ahd.jar"
