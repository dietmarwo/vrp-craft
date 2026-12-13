#!/usr/bin/env python3
"""Pair fixed work with and without phase timers. Only the eight-thread solver is timed."""
import argparse
import hashlib
import json
from pathlib import Path
import random
import re
from statistics import median
import subprocess
import tempfile
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[2]


def fixed_work(binary, temp, index, instance, iterations, seed, profile):
    k = int(re.search(r"-k([0-9]+)$", instance.stem)[1])
    stats = temp / f"{index}.json"
    cmd = [binary, "solve", instance, "--max-routes", str(k), "--seed", str(seed),
           "--iterations", str(iterations), "--threads", "8", "--strategy", "independent",
           "--parallel-stats", stats]
    if profile:
        cmd.append("--parallel-profile")
    start = perf_counter_ns()
    proc = subprocess.run(cmd, capture_output=True, timeout=120)
    elapsed = (perf_counter_ns() - start) / 1e6
    if proc.returncode not in (0, 3):
        raise ValueError(proc.stderr.decode())
    data = json.loads(stats.read_text())
    for worker in data["workers"]:
        total = worker["initial_repair_ms"] + worker["search_repair_ms"]
        if abs(total - worker["repair_ms"]) > 1e-5:
            raise ValueError("repair timing omits a phase")
        if not profile and total:
            raise ValueError("phase timers remain enabled")
    return {"instance": instance.stem, "seed": seed, "iterations": iterations, "profile": profile,
            "status": proc.returncode, "elapsed_ms": elapsed,
            "route_sha256": hashlib.sha256(proc.stdout).hexdigest(), "stats": data}


def identity(row):
    return (row["route_sha256"], row["status"],
            [[w[k] for k in ("worker_id", "seed", "iterations", "repairs", "best_cost",
                             "best_route_hash", "accepted_moves")] for w in row["stats"]["workers"]])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    opts = parser.parse_args()
    rng = random.Random(702403)
    rows, ratios = [], []
    with tempfile.TemporaryDirectory() as dirname:
        temp = Path(dirname)
        for name, count in [("X-n101-k25", 100), ("X-n251-k28", 30), ("X-n573-k30", 10)]:
            group = []
            for seed in range(41001, 41008):
                pair = {}
                for profile in rng.sample([False, True], 2):
                    row = fixed_work(opts.binary.resolve(), temp, len(rows),
                                     ROOT / "benchmarks/public/data" / (name + ".vrp"), count, seed, profile)
                    pair[profile] = row
                    rows.append(row)
                if identity(pair[False]) != identity(pair[True]):
                    raise ValueError(f"profile changed work on {name} seed {seed}")
                if pair[False]["status"] == 0:
                    group.append(pair[True]["elapsed_ms"] / pair[False]["elapsed_ms"])
            ratios.extend(group)
            print(name, "feasible pairs", len(group), "median ratio", median(group) if group else None)
    output = {"paired_feasible": len(ratios), "median_ratio": median(ratios) if ratios else None,
              "rows": rows}
    opts.out.write_text(json.dumps(output, indent=2) + "\n")


if __name__ == "__main__":
    main()
