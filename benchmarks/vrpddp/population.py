"""Compare VRPDDP population stages on identical instances using two workers."""

import argparse
import json
import time
from pathlib import Path

from vrp_craft import vrpddp

from .bands import instance
from .verify import measure


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    budget = parser.add_mutually_exclusive_group()
    budget.add_argument("--seconds", type=float)
    budget.add_argument("--iterations", type=int)
    parser.add_argument("--seed", type=int, default=530)
    parser.add_argument("files", type=Path, nargs="*")
    args = parser.parse_args()
    cases = ((f.stem, json.loads(f.read_text(encoding="utf-8"))) for f in args.files)
    if not args.files:
        cases = (
            (
                f"case-{i}",
                instance(100, 200, 0.01, 0.15 if i < 2 else 0.60, bool(i % 2), args.seed + i),
            )
            for i in range(4)
        )
    work = args.iterations
    if work is None and args.seconds is None:
        work = 120
    for key, data in cases:
        for stage in ("dual", "population_inherit", "population_relink", "population"):
            stats = {}
            start = time.monotonic()
            result = vrpddp.solve(
                data,
                time_limit=args.seconds,
                iterations=work,
                workers=2,
                strategy=stage,
                seed=args.seed,
                stats=stats,
            )
            elapsed = time.monotonic() - start
            measured = measure(data, result)
            workers = stats["ils_workers"]
            print(
                json.dumps(
                    dict(
                        case=key,
                        stage=stage,
                        seed=args.seed,
                        seconds=elapsed,
                        workers=[w["iterations"] for w in workers],
                        costs=[w["cost"] for w in workers],
                        counters=workers[0].get("population", {}),
                        **measured,
                    )
                ),
                flush=True,
            )


if __name__ == "__main__":
    main()
