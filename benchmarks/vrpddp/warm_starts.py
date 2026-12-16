"""Verify warm-start VRPDDP profiles and optionally repeat at twice the budget."""

import argparse
import json
import math
import time
from pathlib import Path

from vrp_craft import vrpddp

from .bands import instance
from .verify import measure


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inputs", type=Path, nargs="+")
    parser.add_argument("--seconds", type=float, default=2.5)
    parser.add_argument("--double", action="store_true")
    parser.add_argument("--seed", type=int, default=530)
    names = ["dual", "dual_elite"] + [s for s in vrpddp.STRATEGIES if s.startswith("warm_")]
    parser.add_argument("--strategies", nargs="+", choices=names, default=names)
    args = parser.parse_args()
    if not math.isfinite(args.seconds) or args.seconds <= 0:
        parser.error("--seconds must be finite and positive")
    if args.inputs:
        cases = ((f.stem, json.loads(f.read_text(encoding="utf-8"))) for f in args.inputs)
    else:
        cases = (
            (f"case-{i}", instance(100, 200, 0.01, high, i % 2 == 1, args.seed + i))
            for i, high in enumerate((0.15, 0.15, 0.60, 0.60))
        )
    for case_id, (key, data) in enumerate(cases):
        offset = case_id % len(args.strategies)
        for factor in (1, 2) if args.double else (1,):
            for name in args.strategies[offset:] + args.strategies[:offset]:
                stats = {}
                limit = factor * args.seconds
                start = time.monotonic()
                answer = vrpddp.solve(
                    data, workers=2, seed=args.seed, strategy=name, time_limit=limit, stats=stats
                )
                elapsed = time.monotonic() - start
                print(
                    json.dumps(
                        dict(
                            case=key,
                            strategy=name,
                            seed=args.seed,
                            budget=limit,
                            seconds=elapsed,
                            status=stats["rust_status"],
                            workers=[
                                {
                                    k: w[k]
                                    for k in (
                                        "mode",
                                        "cost",
                                        "iterations",
                                        "warm_started",
                                        "warm",
                                        "restarts",
                                    )
                                    if k in w
                                }
                                for w in stats.get("ils_workers", [])
                            ],
                            **measure(data, answer),
                        )
                    ),
                    flush=True,
                )


if __name__ == "__main__":
    main()
