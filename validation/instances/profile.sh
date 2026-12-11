#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
"${RUSTC:-rustc}" --edition 2021 -O "$root/validation/instances/profile.rs" -o "$build/instance-profile"
printf 'instance\tnodes\tstorage\tload_seconds\tmin_distance\tmax_distance\tknn_fingerprint\tarc_fingerprint\n'
python3 - "$build/instance-profile" "$@" <<'PYTHON'
import resource
import subprocess
import sys
import time

start = time.monotonic()
run = subprocess.run(sys.argv[1:])
elapsed = time.monotonic() - start
peak_rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
print(f"elapsed_seconds={elapsed:.6f} peak_rss_kib={peak_rss} exit={run.returncode}", file=sys.stderr)
raise SystemExit(run.returncode)
PYTHON
