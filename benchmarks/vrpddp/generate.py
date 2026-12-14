"""Create original, seeded matrix instances for the VRPDDP benchmarks."""

import argparse
import json
import math
from pathlib import Path
import random


DEFAULT_SIZES = {"low": 40, "mixed": 64, "high": 60}


def demands(regime, rng, count):
    if regime == "low":
        return [(rng.randint(1, 12), rng.randint(1, 12)) for _ in range(count)]
    if regime == "mixed":
        values = [(1, 12), (15, 42), (55, 86)]
        return [(rng.randint(*rng.choice(values)), rng.randint(*rng.choice(values)))
                for _ in range(count)]

    # Every group has a high/high customer and opposite high/low customers.
    # Their two-dimensional loads generally prevent whole pairs from sharing a
    # vehicle, even when individual loads can be grouped on each side.
    patterns = [((77, 83), (77, 83)), ((14, 19), (88, 94)), ((88, 94), (14, 19))]
    return [(rng.randint(*delivery), rng.randint(*pickup))
            for delivery, pickup in (patterns[i % 3] for i in range(count))]


def instance(regime, count, seed):
    if regime not in DEFAULT_SIZES:
        raise ValueError(f"unknown demand regime {regime!r}")
    if count < 1:
        raise ValueError("customer count must be positive")
    rng = random.Random(seed)
    customer_demands = demands(regime, rng, count)
    customers = [dict(id=i, delivery_demand=delivery, pickup_demand=pickup)
                 for i, (delivery, pickup) in enumerate(customer_demands, 1)]
    coordinates = [(0, 0)]
    centers = [(170, 155), (140, -165), (-145, 160), (-150, -145)]
    for i in range(count):
        if regime == "mixed":
            coordinates.append((rng.randint(-200, 200), rng.randint(-200, 200)))
        else:
            group = i // 3 if regime == "high" else i
            center_x, center_y = centers[group % len(centers)]
            coordinates.append((center_x + rng.randint(-25, 25), center_y + rng.randint(-25, 25)))

    def distance(first, second):
        squared = (first[0] - second[0]) ** 2 + (first[1] - second[1]) ** 2
        rounded_down = math.isqrt(squared)
        return rounded_down + int(squared > rounded_down * (rounded_down + 1))

    return {
        "num_customers": count,
        "vehicle_capacity": 100,
        "customers": customers,
        "distance_matrix": [[distance(first, second) for second in coordinates]
                            for first in coordinates],
    }


def encoded(data):
    return json.dumps(data, sort_keys=True, separators=(",", ":")) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("regime", choices=DEFAULT_SIZES)
    parser.add_argument("--size", type=int)
    parser.add_argument("--seed", type=int, default=9187)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    size = DEFAULT_SIZES[args.regime] if args.size is None else args.size
    args.output.write_text(encoded(instance(args.regime, size, args.seed)), encoding="utf-8")


if __name__ == "__main__":
    main()
