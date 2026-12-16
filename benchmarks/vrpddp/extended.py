"""Short two-CPU experiments isolating additions to the extended search profile.

Run from the checkout with python -m benchmarks.vrpddp.extended --lanes 4.
Patches apply only in an individual experiment process. Removing a step leaves
the remainder of its time slice available to subsequent work in that epoch.
"""

import argparse
import json
import os
import random
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from unittest.mock import patch

from vrp_craft import vrpddp, vrpddp_coop

from .bands import instance
from .verify import measure

BANDS = [
    ("low", 0.01, 0.15),
    ("moderate", 0.04, 0.60),
    ("high", 0.20, 0.97),
    ("independent", 0.015, 0.575),
]


def small_repair(data, incumbent, pool, duals, rng, size, deadline, report):
    return vrpddp_coop._repair(data, incumbent, pool, duals, rng, 6, deadline, report)


def no_dense(data, pool, deadline, report):
    report.update(status="disabled")


def no_pricing(data, pool, duals, incumbent, deadline, report):
    return incumbent


def run_case(index, limit):
    family, low, high = BANDS[index % 4]
    seed = 614040 + index
    n = 80 if index < 8 else 140
    clustered = (index // 4) % 2 == 1
    case = instance(n, 200, low, high, clustered, seed)
    methods = ["standard", "extended", "small_repair", "no_complements"]
    if family == "high":
        methods.append("no_dense")
    random.Random(seed).shuffle(methods)
    for mode in methods:
        with ExitStack() as context:
            if mode == "small_repair":
                context.enter_context(
                    patch("vrp_craft.vrpddp_neighborhood.repair_large", small_repair)
                )
            if mode == "no_dense":
                context.enter_context(patch("vrp_craft.vrpddp_dense.add_dense", no_dense))
            if mode == "no_complements":
                context.enter_context(patch("vrp_craft.vrpddp_pricing.add_priced", no_pricing))
            stats = {}
            started = time.monotonic()
            answer = vrpddp.solve_cooperative(
                case,
                profile="standard" if mode == "standard" else "extended",
                workers=2,
                time_limit=limit,
                seed=530,
                stats=stats,
            )
            elapsed = time.monotonic() - started
            row = {
                "index": index,
                "seed": seed,
                "family": family,
                "n": n,
                "clustered": clustered,
                "method": mode,
                "seconds": elapsed,
                "limit": limit,
                "metrics": measure(case, answer),
                "cpus": sorted(os.sched_getaffinity(0)),
                "stats": stats,
            }
            print(json.dumps(row, allow_nan=False), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seconds", type=float, default=4)
    parser.add_argument("--lanes", type=int, default=1)
    parser.add_argument("--case", type=int, choices=range(16))
    args = parser.parse_args()
    if args.case is not None:
        run_case(args.case, args.seconds)
        return
    cpus = sorted(os.sched_getaffinity(0))
    if not 1 <= args.lanes <= min(4, len(cpus) // 2):
        parser.error("one to four disjoint pairs of CPUs required")

    def lane(worker):
        affinity = ",".join(map(str, cpus[worker * 2 : worker * 2 + 2]))
        for i in range(worker, 16, args.lanes):
            subprocess.run(
                [
                    "taskset",
                    "-c",
                    affinity,
                    sys.executable,
                    "-B",
                    "-m",
                    "benchmarks.vrpddp.extended",
                    "--case",
                    str(i),
                    "--seconds",
                    str(args.seconds),
                ],
                check=True,
                env=dict(os.environ, OMP_NUM_THREADS="1", OPENBLAS_NUM_THREADS="1"),
            )

    with ThreadPoolExecutor(args.lanes) as executor:
        list(executor.map(lane, range(args.lanes)))


if __name__ == "__main__":
    main()
