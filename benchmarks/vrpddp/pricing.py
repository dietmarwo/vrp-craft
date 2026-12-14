"""Compare the route master with and without exact pricing on generated instances.

Each case is generated with `bands.py` or `generate.py`, solved by the
installed `vrp_craft` package with both masters at each budget, and checked
again from the matrix. One JSON line per run goes to the output file.
Run cases one after another on two otherwise idle CPUs.
"""

import argparse
import json
import os
from pathlib import Path
import platform
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bands  # noqa: E402
import generate  # noqa: E402

from vrp_craft import __version__, vrpddp  # noqa: E402

# Name: (generator, arguments). The band cases use the 'bands' generator,
# the others the original 'generate' regimes.
CASES = {
    "band20-u100": ("bands", dict(size=100, capacity=160, low=0.2, high=0.97, clustered=False, seed=503)),
    "band20-c100": ("bands", dict(size=100, capacity=160, low=0.2, high=0.97, clustered=True, seed=504)),
    "band20-u199": ("bands", dict(size=199, capacity=200, low=0.2, high=0.97, clustered=False, seed=501)),
    "band20-c199": ("bands", dict(size=199, capacity=200, low=0.2, high=0.97, clustered=True, seed=502)),
    "band10-u100": ("bands", dict(size=100, capacity=160, low=0.1, high=0.98, clustered=False, seed=505)),
    "band10-c199": ("bands", dict(size=199, capacity=200, low=0.1, high=0.98, clustered=True, seed=506)),
    "high-60": ("generate", dict(regime="high", count=60, seed=73501)),
    "mixed-64": ("generate", dict(regime="mixed", count=64, seed=73501)),
}


def make(name):
    kind, options = CASES[name]
    return bands.instance(**options) if kind == "bands" else generate.instance(**options)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--case", action="append", choices=CASES, help="default: all cases")
    parser.add_argument("--budget", action="append", type=float, help="seconds; default: 6.75 and 51.75")
    parser.add_argument("--seed", type=int, default=41)
    parser.add_argument("--workers", type=int, default=2)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    environment = dict(
        python=platform.python_version(), machine=platform.machine(), vrp_craft=__version__,
        cpus=len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count(),
    )
    with args.output.open("a", encoding="utf-8") as log:
        for name in args.case or list(CASES):
            data = make(name)
            for budget in args.budget or [6.75, 51.75]:
                for pricing in (False, True):
                    stats = {}
                    started = time.monotonic()
                    answer = vrpddp.solve(
                        data, time_limit=budget, workers=args.workers, seed=args.seed,
                        master=True, pricing=pricing, stats=stats,
                    )
                    wall = time.monotonic() - started
                    row = dict(
                        case=name, budget=budget, pricing=pricing, seed=args.seed,
                        cost=vrpddp.validate_solution(data, answer), wall_seconds=round(wall, 3),
                        search_cost=stats.get("rust_cost"), master_status=stats.get("master_status"),
                        pricing_status=stats.get("pricing_status"), lower_bound=stats.get("lower_bound"),
                        lp_value=stats.get("lp_value"), environment=environment,
                    )
                    log.write(json.dumps(row, sort_keys=True) + "\n")
                    log.flush()
                    print(name, budget, "pricing" if pricing else "plain", row["cost"], row["master_status"],
                          row["lower_bound"], row["wall_seconds"], flush=True)


if __name__ == "__main__":
    main()
