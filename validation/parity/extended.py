#!/usr/bin/env python3
"""Exercise the same frozen inputs with varied RNG streams and both distance modes."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import itertools
import math
import struct
from pathlib import Path
import subprocess

from check import ROOT, Case, comparable, records

MODES = {"rng", "removed", "ordered", "state", "adapt", "result"}


def geometry(case, rounded):
    text = (ROOT / case.file).read_text()
    coords = [tuple(map(float, s.split()[1:])) for s in
              text.split("NODE_COORD_SECTION")[1].split("DEMAND_SECTION")[0].strip().splitlines()]
    demands = [int(s.split()[1]) for s in
               text.split("DEMAND_SECTION")[1].split("DEPOT_SECTION")[0].strip().splitlines()]
    cap = int(next(s.split(":")[1] for s in text.splitlines() if s.startswith("CAPACITY")))
    def cost(a, b):
        distance = math.dist(a, b)
        if rounded:
            return math.floor(distance + .5)
        return struct.unpack("f", struct.pack("f", distance))[0]
    return [[cost(a, b) for b in coords] for a in coords], demands, cap


def check_state(event, matrix, demands, cap, rounded):
    phase, reported, lines = event[-3:] if event[0] == "state" else ("result", *event[-2:])
    seen = []
    cost = 0
    for route in lines.split(";"):
        ids = list(map(int, route.split(",")))
        if len(ids) < 2 or ids[0] or ids[-1] or any(x <= 0 or x >= len(demands) for x in ids[1:-1]):
            raise ValueError(f"invalid route in {event}")
        if phase in ("best", "reference", "repair", "local", "result") and sum(demands[x] for x in ids) > cap:
            raise ValueError(f"capacity violation in {event}")
        seen.extend(ids[1:-1])
        cost += sum(matrix[a][b] for a, b in zip(ids, ids[1:]))
    if sorted(seen) != list(range(1, len(demands))):
        raise ValueError(f"invalid coverage in {event}")
    if not math.isclose(cost, float(reported), rel_tol=0.0, abs_tol=0.0 if rounded else 1e-8):
        raise ValueError(f"recomputed {cost}, got {event}")


def run_case(inputs):
    binary, name, seed, rounded, count = inputs
    varphi = {"X-n10": 9, "E-n22-k4": 20, "X-n101-k25": 40}[name]
    case = Case(name, seed, count, varphi, 5)
    mode = str(rounded).lower()
    java = [s for s in case.java_command() if s != "-Dreplay.moves=true"]
    java[java.index("-rounded") + 1] = mode
    rust = case.rust_command(binary) + [mode]
    def run(cmd):
        result = subprocess.run(cmd, check=True, cwd=ROOT, capture_output=True, text=True, timeout=90)
        return [r for r in records(result.stdout) if r[0] in MODES]
    reference, port = run(java), run(rust)
    if not reference or reference[-1][0] != "result":
        raise ValueError("missing final result")
    matrix, demands, cap = geometry(case, rounded)
    for index, (a, b) in enumerate(itertools.zip_longest(reference, port)):
        same = comparable(a, b) if a is not None and b is not None else False
        if a and b and a[0] == b[0] and a[0] in ("state", "result"):
            # Route IDs, orientation and ordering are always exact.
            same = a[:-2] == b[:-2] and a[-1] == b[-1] and math.isclose(
                float(a[-2]), float(b[-2]), rel_tol=0, abs_tol=0 if rounded else 1e-8)
            check_state(b, matrix, demands, cap, rounded)
        if not same:
            raise ValueError(f"{name}, seed={seed}, rounded={rounded}, event={index}\nJava {a}\nRust {b}")
    return len(reference)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/replay")
    parser.add_argument("--seeds", type=int, default=4)
    parser.add_argument("--iterations", type=int, default=30)
    args = parser.parse_args()
    jobs = list(itertools.product([args.binary.resolve()], ("X-n10", "E-n22-k4", "X-n101-k25"),
                                  range(37, 37 + args.seeds), (True, False), [args.iterations]))
    with ThreadPoolExecutor(max_workers=4) as pool:
        counts = list(pool.map(run_case, jobs))
    print(f"{len(jobs)} Java/Rust runs, {args.iterations} iterations per run, "
          f"{sum(counts)} matching RNG, selection, state, adaptation and result records.")
    print("Rounded costs exact. Unrounded objective absolute tolerance 1e-8. Routes and RNG draws exact.")


if __name__ == "__main__":
    main()
