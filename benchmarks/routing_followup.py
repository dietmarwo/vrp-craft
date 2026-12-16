"""Reproducible two-CPU cooperative delivery and DARP cold-start comparisons."""

import argparse
import hashlib
import json
import os
import random
import statistics
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from vrp_craft import darp, vrpddp

from benchmarks.cooperative import BANDS
from benchmarks.darp.generator import FAMILIES, generate
from benchmarks.darp.oracle import solve_exact
from benchmarks.darp.validator import validate
from benchmarks.vrpddp.bands import instance
from benchmarks.vrpddp.verify import measure

PROFILES = ("dual", "standard", "search", "adaptive")


def digest(answer):
    return hashlib.sha256(json.dumps(answer, sort_keys=True).encode()).hexdigest()


def replay():
    """Compare this output with the prior wheel for fixed-work regressions."""
    for i in range(12):
        data, _ = generate((6, 18, 30)[i // 4], 943800 + i, FAMILIES[i % 4])
        answer = darp.solve(data, workers=1 + i % 2, iterations=60, time_limit=None, seed=530)
        if answer is not None:
            validate(data, answer)
        print("darp", i, digest(answer))
        _, lo, hi = BANDS[i % 4]
        delivery = instance(40, 200, lo, hi, bool(i % 2), 943820 + i)
        for method in ("dual", "dual_elite"):
            plan = vrpddp.solve(
                delivery, strategy=method, workers=2, iterations=80, time_limit=None, seed=530
            )
            measure(delivery, plan)
            print(method, i, digest(plan))


def tiny():
    for i in range(96):
        data, _ = generate(1 + i % 3, 810211 + i, FAMILIES[i % 4])
        expected = validate(data, solve_exact(data))
        for mode in ("fragments", "insertion"):
            ans = darp.solve(data, construction=mode, seed=i, time_limit=None, iterations=5)
            if abs(validate(data, ans) - expected) > 1e-7:
                raise AssertionError((i, mode))
    print("96 tiny cases passed for each of two constructors")


def delivery(i, seconds, large, ablation=False):
    family, lo, hi = BANDS[i % 4]
    n = 180 if large else (80, 140)[(i // 8) % 2]
    seed = (944700 if ablation else 943200 if large else 942100) + i
    clustered = bool((i // 4) % 2)
    data = instance(n, 200, lo, hi, clustered, seed)
    result = {
        "index": i,
        "family": family,
        "size": n,
        "clustered": clustered,
        "seed": seed,
        "limit": seconds,
        "methods": {},
    }
    order = ["standard", "no_repair"] if ablation else list(PROFILES)
    random.Random(seed).shuffle(order)
    for name in order:
        stats = {}
        options = {"workers": 2, "time_limit": seconds, "seed": 530, "stats": stats}
        start = time.monotonic()
        if name == "dual":
            ans = vrpddp.solve(data, strategy="dual", **options)
        elif name == "no_repair":
            ans = vrpddp.solve_cooperative(data, restricted_repair=False, **options)
            if stats["repairs"]["calls"]:
                raise AssertionError("restricted repair still active")
        else:
            ans = vrpddp.solve_cooperative(data, profile=name, **options)
        elapsed = time.monotonic() - start
        cost = measure(data, ans)["cost"]
        if name == "search" and (
            stats["master_calls"] or stats["repairs"]["calls"] or stats["generated_columns"]
        ):
            raise AssertionError("search-only arm used the master")
        fields = (
            "epochs",
            "worker_iterations",
            "worker_elapsed_seconds",
            "worker_gain",
            "native_pool_admissions",
            "master_lp_bound",
            "master_calls",
            "master_improvements",
            "master_elapsed_seconds",
            "repair_elapsed_seconds",
            "generation_elapsed_seconds",
            "repairs",
            "dual_rows",
            "pricing_status",
            "native_elite_adoptions",
            "generated_columns",
            "generation_improvements",
            "pool_size",
            "iterations",
            "master_status",
            "native_warm_starts",
            "profile",
        )
        result["methods"][name] = {
            "cost": cost,
            "seconds": elapsed,
            **{key: stats[key] for key in fields if key in stats},
        }
    return result


def passengers(i, seconds):
    family = "overlap" if i < 12 else "tight" if i < 16 else "clustered"
    seed = 518200 + i if i < 3 else 942500 + i - 3
    n = 300 if i < 16 or i >= 20 else 200
    if i >= 20:
        family = "mixed"
        data, witness = generate(n, seed, "overlap", variable_groups=True)
    else:
        data, witness = generate(n, seed, family)
    rng = random.Random(seed)
    rng.shuffle(data["nodes"])
    result = {
        "index": i,
        "family": family,
        "seed": seed,
        "size": n,
        "limit": seconds,
        "warm_cost": validate(data, witness),
        "methods": {},
    }
    methods = ["insertion", "fragments", "portfolio", "warm"]
    rng.shuffle(methods)
    for name in methods:
        stats = {}
        start = time.monotonic()
        ans = darp.solve(
            data,
            time_limit=seconds,
            seed=530,
            workers=2,
            iterations=300,
            construction="fragments" if name == "warm" else name,
            warm_start=witness if name == "warm" else None,
            stats=stats,
        )
        elapsed = time.monotonic() - start
        cost = validate(data, ans) if ans else None
        if name == "warm" and (cost is None or cost > result["warm_cost"] + 1e-7):
            raise AssertionError("lost warm DARP incumbent")
        counters = {
            k: sum(w[k] for w in stats["worker_stats"])
            for k in [
                "iterations",
                "fragment_attempts",
                "fragment_merges",
                "fragment_links",
                "route_checks",
            ]
        }
        result["methods"][name] = {"cost": cost, "seconds": elapsed, **counters}
    return result


def summarize(rows):
    rows = sorted(rows, key=lambda x: x["index"])
    if not rows:
        raise ValueError("empty file")
    for name in sorted(rows[0]["methods"]):
        answers = [r["methods"][name] for r in rows]
        print(
            name,
            "valid",
            sum(a["cost"] is not None for a in answers),
            "/",
            len(rows),
            "mean/max seconds",
            round(statistics.mean(a["seconds"] for a in answers), 4),
            round(max(a["seconds"] for a in answers), 4),
        )
        if name in ("standard", "search", "adaptive", "no_repair"):
            print(
                "  calls, direct improvements, time",
                sum(a["master_calls"] for a in answers),
                sum(a["master_improvements"] for a in answers),
                round(sum(a["master_elapsed_seconds"] for a in answers), 3),
            )
            for ref in ("dual", "standard"):
                if name == ref or ref not in rows[0]["methods"]:
                    continue
                savings = [
                    100 * (1 - r["methods"][name]["cost"] / r["methods"][ref]["cost"]) for r in rows
                ]
                wins = sum(s > 0 for s in savings)
                losses = sum(s < 0 for s in savings)
                print(
                    "  vs",
                    ref,
                    "W/T/L",
                    wins,
                    len(rows) - wins - losses,
                    losses,
                    "mean, median, mean w/o best (%)",
                    round(statistics.mean(savings), 4),
                    round(statistics.median(savings), 4),
                    round(statistics.mean(sorted(savings)[:-1]), 4) if len(rows) > 1 else None,
                )
                print(
                    "  by family",
                    {
                        f: round(
                            statistics.mean(
                                s for s, r in zip(savings, rows, strict=True) if r["family"] == f
                            ),
                            4,
                        )
                        for f in sorted({r["family"] for r in rows})
                    },
                )
        if name in ("insertion", "fragments", "portfolio", "warm"):
            for a, b in ((0, 3), (3, 12), (12, 16), (16, 20), (20, 24)):
                group = [r for r in rows if a <= r["index"] < b]
                if group:
                    print(
                        "  rows",
                        a,
                        b - 1,
                        sum(r["methods"][name]["cost"] is not None for r in group),
                        "/",
                        len(group),
                    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "mode", choices=("delivery", "large", "ablation", "darp", "replay", "tiny", "summary")
    )
    parser.add_argument("--seconds", type=float)
    parser.add_argument("--jobs", type=int, choices=range(1, 5), default=4)
    parser.add_argument("--file", type=Path)
    parser.add_argument("--index", type=int)
    args = parser.parse_args()
    if args.mode == "replay":
        return replay()
    if args.mode == "tiny":
        return tiny()
    if args.file is None and args.index is None:
        parser.error("supply --file")
    if args.mode == "summary":
        return summarize([json.loads(line) for line in args.file.read_text().splitlines()])
    seconds = (
        args.seconds
        if args.seconds is not None
        else {"darp": 2, "large": 15, "delivery": 4, "ablation": 4}[args.mode]
    )
    if args.index is not None:
        row = (
            passengers(args.index, seconds)
            if args.mode == "darp"
            else delivery(args.index, seconds, args.mode == "large", args.mode == "ablation")
        )
        row["cpus"] = sorted(os.sched_getaffinity(0))
        print(json.dumps(row, allow_nan=False))
        return
    cpus = sorted(os.sched_getaffinity(0))
    if len(cpus) < 2 * args.jobs:
        parser.error("need two logical CPUs per job")
    count = {"darp": 24, "large": 4, "delivery": 16, "ablation": 16}[args.mode]

    def run(index):
        slot = index % args.jobs
        pair = ",".join(map(str, cpus[2 * slot : 2 * slot + 2]))
        cmd = [
            "taskset",
            "-c",
            pair,
            sys.executable,
            "-B",
            "-m",
            "benchmarks.routing_followup",
            args.mode,
            "--seconds",
            str(seconds),
            "--index",
            str(index),
        ]
        raw = subprocess.check_output(cmd, timeout=4 * seconds + 20, text=True)
        return json.loads(raw)

    rows = []
    with args.file.open("x") as out, ThreadPoolExecutor(max_workers=args.jobs) as workers:
        for batch in range(0, count, args.jobs):
            for row in workers.map(run, range(batch, min(count, batch + args.jobs))):
                print(json.dumps(row, allow_nan=False), file=out, flush=True)
                rows.append(row)
                print(row["index"], {k: v["cost"] for k, v in row["methods"].items()}, flush=True)
    summarize(rows)


if __name__ == "__main__":
    main()
