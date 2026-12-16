"""Two-CPU development comparisons. Run from the repo with python -m benchmarks.cooperative."""

import argparse
import json
import os
import random
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

from vrp_craft import darp, vrpddp

from benchmarks.darp.generator import FAMILIES, generate
from benchmarks.darp.oracle import solve_exact
from benchmarks.darp.validator import validate
from benchmarks.vrpddp.bands import instance
from benchmarks.vrpddp.verify import measure

BANDS = (
    ("low", 0.01, 0.15),
    ("moderate", 0.04, 0.60),
    ("high", 0.20, 0.97),
    ("independent", 0.015, 0.575),
)


@dataclass(frozen=True)
class Case:
    kind: str
    index: int
    seed: int
    seconds: float


def check_tiny(count):
    for i in range(count):
        data, _ = generate(1 + i % 3, 810211 + i, FAMILIES[i % 4])
        exact = solve_exact(data)
        candidate = darp.solve(data, seed=i, iterations=5, time_limit=None)
        a, b = validate(data, exact), validate(data, candidate)
        if abs(a - b) > 1e-7:
            raise ValueError(f"tiny case {i} expected {a}, observed {b}")


def compare(case):
    i = case.index
    if case.kind == "passengers":
        family = FAMILIES[i % 4]
        data, warm = generate((16, 28, 40)[(i // 4) % 3], case.seed, family)
        baseline = validate(data, warm)
        methods = ["cold", "warm", "warm_master"]
    else:
        family, lo, hi = BANDS[i % 4]
        data = instance((60, 100, 140)[(i // 4) % 3], 200, lo, hi, bool((i // 4) % 2), case.seed)
        methods = ["dual", "dual_elite", "cooperative"]
        baseline = None
    random.Random(case.seed).shuffle(methods)
    result = {
        "kind": case.kind,
        "index": i,
        "seed": case.seed,
        "family": family,
        "seconds": case.seconds,
        "cpus": sorted(os.sched_getaffinity(0)),
        "warm": baseline,
        "methods": {},
    }
    for method in methods:
        stats = {}
        args = {"seed": 530, "workers": 2, "time_limit": case.seconds, "stats": stats}
        start = time.monotonic()
        if case.kind == "passengers":
            answer = darp.solve(
                data,
                warm_start=warm if method != "cold" else None,
                master=method == "warm_master",
                **args,
            )
        elif method == "cooperative":
            answer = vrpddp.solve_cooperative(data, **args)
        else:
            answer = vrpddp.solve(data, strategy=method, **args)
        elapsed = time.monotonic() - start
        if answer is None:
            if method != "cold":
                raise ValueError(f"missing answer {case} {method}")
            cost = None
        else:
            cost = (
                validate(data, answer)
                if case.kind == "passengers"
                else measure(data, answer)["cost"]
            )
            if method.startswith("warm") and cost > baseline + 1e-7:
                raise ValueError("lost a warm incumbent")
        result["methods"][method] = {
            "cost": cost,
            "elapsed": elapsed,
            "status": stats.get("master_status"),
            "columns": stats.get("pool_size"),
            "priced": stats.get("priced_epochs", stats.get("dual_rows", 0)),
            "repairs": stats.get("repairs"),
            "generated": stats.get("generated_columns"),
            "elite_adoptions": stats.get(
                "native_elite_adoptions",
                sum(s.get("elite_adoptions", 0) for s in stats.get("ils_workers", [])),
            ),
            "master_calls": stats.get("master_calls"),
            "master_improvements": stats.get("master_improvements"),
            "pricing_status": stats.get("pricing_status"),
            "generation_improvements": stats.get("generation_improvements"),
            "native_warm_starts": stats.get("native_warm_starts"),
            "master_seconds": stats.get("master_elapsed_seconds"),
            "repair_seconds": stats.get("repair_elapsed_seconds"),
            "iterations": stats.get(
                "iterations",
                sum(stats.get("worker_iterations", {}).values())
                + sum(s["iterations"] for s in stats.get("worker_stats", [])),
            ),
        }
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--case")
    p.add_argument("--seconds", type=float, default=4)
    p.add_argument("--cases", type=int, default=12, help="per problem")
    p.add_argument("--jobs", type=int, choices=range(1, 5), default=4)
    p.add_argument("--tiny", type=int, default=48)
    p.add_argument("--seed", type=int, default=711032)
    p.add_argument("--output", type=Path, default=Path("cooperative.jsonl"))
    a = p.parse_args()
    if a.case:
        print(json.dumps(compare(Case(**json.loads(a.case))), allow_nan=False))
        return
    check_tiny(a.tiny)
    print(f"{a.tiny} / {a.tiny} tiny exact comparisons passed", flush=True)
    cpus = sorted(os.sched_getaffinity(0))
    if len(cpus) < 2 * a.jobs:
        p.error("two logical CPUs required per job")
    cases = [
        Case(kind, i, a.seed + i, a.seconds)
        for i in range(a.cases)
        for kind in ["passengers", "deliveries"]
    ]

    def lane(slot):
        pair = ",".join(map(str, cpus[slot * 2 : slot * 2 + 2]))
        for case in cases[slot :: a.jobs]:
            cmd = [
                "taskset",
                "-c",
                pair,
                sys.executable,
                "-B",
                "-m",
                "benchmarks.cooperative",
                "--case",
                json.dumps(vars(case)),
            ]
            line = subprocess.check_output(cmd, timeout=3 * a.seconds + 15, text=True)
            row = json.loads(line)
            with lock:
                output.write(line)
                output.flush()
                print(
                    row["kind"],
                    row["index"],
                    {k: v["cost"] for k, v in row["methods"].items()},
                    flush=True,
                )

    import threading

    lock = threading.Lock()
    with a.output.open("x") as output, ThreadPoolExecutor(max_workers=a.jobs) as pool:
        list(pool.map(lane, range(a.jobs)))


if __name__ == "__main__":
    main()
