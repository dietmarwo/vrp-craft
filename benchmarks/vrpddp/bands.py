"""Create original VRPDDP instances whose demands lie in a band of the vehicle capacity.

Customers lie on a 100 x 100 square with the depot at its centre, spread
uniformly or around a few centres. Distances are Euclidean, rounded to the
nearest integer. Each delivery and each pickup is drawn uniformly from the
band [low * capacity, high * capacity]. With a band that starts at a fifth
of the capacity, a route holds at most eight services, the case for which
exact pricing in `vrp_craft.vrpddp` applies.
"""

import argparse
import json
import math
from pathlib import Path
import random


def instance(size, capacity, low, high, clustered, seed):
    if size < 1 or capacity < 1 or not 0 < low <= high <= 1:
        raise ValueError("need size >= 1, capacity >= 1 and 0 < low <= high <= 1")
    rng = random.Random(seed)
    centres = [(rng.uniform(10, 90), rng.uniform(10, 90)) for _ in range(max(2, size // 25))]
    points = []
    for _ in range(size):
        if clustered:
            x, y = rng.choice(centres)
            points.append((min(100, max(0, round(rng.gauss(x, 7)))), min(100, max(0, round(rng.gauss(y, 7))))))
        else:
            points.append((rng.randint(0, 100), rng.randint(0, 100)))
    coordinates = [(50, 50)] + points
    least, most = max(1, math.ceil(low * capacity)), math.floor(high * capacity)
    if least > most:
        raise ValueError("the band contains no integer quantity")
    customers = [
        {"id": i, "x": x, "y": y, "delivery_demand": rng.randint(least, most), "pickup_demand": rng.randint(least, most)}
        for i, (x, y) in enumerate(points, 1)
    ]
    return {
        "num_customers": size,
        "vehicle_capacity": capacity,
        "customers": customers,
        "distance_matrix": [[round(math.dist(a, b)) for b in coordinates] for a in coordinates],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--size", type=int, default=100)
    parser.add_argument("--capacity", type=int, default=200)
    parser.add_argument("--low", type=float, default=0.2, help="smallest quantity as a share of capacity")
    parser.add_argument("--high", type=float, default=0.97, help="largest quantity as a share of capacity")
    parser.add_argument("--clustered", action="store_true")
    parser.add_argument("--seed", type=int, default=501)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    data = instance(args.size, args.capacity, args.low, args.high, args.clustered, args.seed)
    args.output.write_text(json.dumps(data, sort_keys=True, separators=(",", ":")) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
