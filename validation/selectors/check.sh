#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
outputs=$(mktemp -d)
trap 'rm -rf -- "$outputs"' EXIT
"$root/replay.sh" > "$outputs/first.jsonl"
"$root/replay.sh" > "$outputs/second.jsonl"
diff -u "$root/fixtures/expected.jsonl" "$outputs/first.jsonl"
diff -u "$outputs/first.jsonl" "$outputs/second.jsonl"
"$root/bridge.sh" > "$outputs/bridge-first.jsonl"
"$root/bridge.sh" > "$outputs/bridge-second.jsonl"
diff -u "$root/fixtures/bridge-expected.jsonl" "$outputs/bridge-first.jsonl"
diff -u "$outputs/bridge-first.jsonl" "$outputs/bridge-second.jsonl"
echo "Selector fixtures and upstream solution bridge match across clean builds."
