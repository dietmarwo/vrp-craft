#!/usr/bin/env bash
# Build the Python package into a fresh virtual environment and run its checks.
# Unlike qualify.sh this needs network access: pip fetches maturin and Cargo fetches PyO3.
set -euo pipefail
cd "$(dirname "$0")/.."

(cd bindings/python && cargo fmt -- --check && cargo clippy --locked --release -- -D warnings)
# The parity tests compare the package with the command-line tool.
cargo build --locked --release --bin ails-rust

venv=$(mktemp -d)/venv
python3 -m venv "$venv"
"$venv/bin/python" -m pip install --quiet .
"$venv/bin/python" -m unittest discover -s python/tests -p 'test_*.py'
"$venv/bin/python" -O -m unittest discover -s python/tests -p 'test_*.py'
echo "Python package $("$venv/bin/python" -c 'import vrp_craft; print(vrp_craft.__version__)') verified."
