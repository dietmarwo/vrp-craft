#!/usr/bin/env bash
# Regenerate the root SHA256SUMS over every tracked or new file except itself.
# Run after any change, then verify with: sha256sum --quiet -c SHA256SUMS
set -euo pipefail
cd "$(dirname "$0")/.."
git ls-files -z --cached --others --exclude-standard \
    | grep -zvx 'SHA256SUMS' \
    | LC_ALL=C sort -z \
    | xargs -0 sha256sum > SHA256SUMS
echo "SHA256SUMS covers $(wc -l < SHA256SUMS) files."
