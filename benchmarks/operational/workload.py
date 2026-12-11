#!/usr/bin/env python3
"""Generate one frozen split of recurring synthetic days or import a public dispatch case."""

import argparse
import csv
from datetime import date, timedelta
from hashlib import sha256
import json
from pathlib import Path
import random
import re
import shutil

from problem import load


PROJECT = Path(__file__).resolve().parents[2]
SPLIT = PROJECT / "benchmarks/synthetic-split.csv"
CENTERS = {
    "grid-A": ((28, 27), (81, 31), (39, 78), (70, 76)),
    "grid-B": ((35, 29), (78, 42), (22, 79), (68, 87)),
    "grid-C": ((23, 39), (81, 19), (36, 73), (73, 83)),
}
SERIES_COUNT = 4
STRATA = ("history", "recurring", "unchanged", "recurring", "stress", "recurring", "infeasible")
CHANGES = (
    "initial history", "correlated quantity changes", "identical instance bytes",
    "correlated quantity and travel changes; inactive stops and new orders",
    "near-capacity rush orders and correlated travel changes",
    "correlated quantity changes, with prior stress orders removed",
    "small infeasible packing with each positive demand above half capacity",
)


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def write_json(path, data):
    path.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n")


def validate_freeze(path):
    if path is None:
        raise ValueError("held-out evaluation requires --freeze with the preregistered artifact hashes")
    path = path.resolve(strict=True)
    freeze = json.loads(path.read_text())
    if not isinstance(freeze.get("protocol"), dict) or not freeze.get("files"):
        raise ValueError("freeze must contain a protocol object and a nonempty files mapping")
    for name, expected in freeze["files"].items():
        target = PROJECT / name
        if digest(target) != expected:
            raise ValueError(f"frozen artifact hash mismatch: {target}")
    return {"file": str(path), "sha256": digest(path)}


def vroom_text(name, depot, points, demands, capacity):
    lines = [f"NAME : {name}", "COMMENT : Synthetic recurring dispatch engineering case",
             "TYPE : CVRP", f"DIMENSION : {len(points)}", "EDGE_WEIGHT_TYPE : EUC_2D",
             f"CAPACITY : {capacity}", "NODE_COORD_SECTION"]
    lines.extend(f"{node} {x} {y}" for node, (x, y) in sorted(points.items()))
    lines.append("DEMAND_SECTION")
    lines.extend(f"{node} {demand}" for node, demand in sorted(demands.items()))
    lines.extend(("DEPOT_SECTION", str(depot), "-1", "EOF"))
    return "\n".join(lines) + "\n"


def distribute(weights, total):
    """Integer apportionment of vehicle capacity, with stable tie ordering."""
    denom = sum(weights)
    quantity = [total * weight // denom for weight in weights]
    order = sorted(range(len(weights)), key=lambda i: (-(total * weights[i] % denom), i))
    for i in order[: total - sum(quantity)]:
        quantity[i] += 1
    return quantity


def historical_order(problem, route):
    remaining = set(route)
    ordered = []
    last = 0
    while remaining:
        last = min(remaining, key=lambda node: (problem.matrix[last][node], node))
        remaining.remove(last)
        ordered.append(last)
    for _ in range(len(ordered)):
        before = problem.cost([ordered])
        candidates = [ordered[:a] + ordered[a:b][::-1] + ordered[b:]
                      for a in range(len(ordered)) for b in range(a + 2, len(ordered) + 1)]
        if not candidates or problem.cost([best := min(candidates, key=lambda p: (problem.cost([p]), p))]) >= before:
            break
        ordered = best
    return ordered


def make_series(output, split, index):
    family = split["template_family"]
    partition = split["partition"]
    series = f"{family}-{index + 1:02d}"
    namespace = int(split["seed_namespace"])
    series_seed = namespace + 100 * (index + 1)
    rng = random.Random(series_seed)
    k = (3, 3, 4, 4)[index]
    capacity = (44, 49, 48, 52)[index]
    recurring_stops = (5, 6, 5, 6)[index]
    exact = index % 2 == 0
    depot = 1001
    points = {depot: (53, 51)}
    groups, weights = [], {}
    for region, (cx, cy) in enumerate(CENTERS[family][:k]):
        members = []
        for stop in range(recurring_stops + 2):
            node = 1013 + 100 * region + 3 * stop
            points[node] = (cx + rng.randint(-24, 24), cy + rng.randint(-24, 24))
            weights[node] = rng.randrange(3, 13)
            members.append(node)
        groups.append(members)
    previous, base_day = None, None
    rows, history = [], []
    first_day = date.fromisoformat(split["synthetic_first_day"])
    if date.fromisoformat(split["synthetic_last_day"]) - first_day != timedelta(days=len(STRATA) - 1):
        raise ValueError("synthetic split does not match the preregistered seven-day protocol")
    for offset, stratum in enumerate(STRATA):
        day = first_day + timedelta(days=offset)
        case_id = f"{series}-{day}"
        as_of = f"{day}T08:00:00Z"
        day_seed = series_seed + offset
        day_rng = random.Random(day_seed)
        instance = Path("instances") / f"{case_id}.vrp"
        witness = None
        proof = None
        if stratum == "unchanged":
            shutil.copyfile(output / rows[-1]["instance"], output / instance)
            witness = rows[-1]["witness"]
        else:
            base_day = case_id
            surge = day_rng.randint(-3, 3)
            demands = {depot: 0}
            active = {depot: points[depot]}
            region_routes = []
            if stratum == "infeasible":
                nodes = [group[0] for group in groups] + [groups[-1][1]]
                for node in nodes:
                    active[node] = points[node]
                    demands[node] = capacity // 2 + 1
                assert sum(demands.values()) <= k * capacity
                proof = {"kind": "more_than_half_capacity", "required_vehicles": len(nodes),
                         "available_vehicles": k, "per_stop_demand": capacity // 2 + 1}
            else:
                for region, group in enumerate(groups):
                    selected = group[:recurring_stops]
                    if offset == 3 and (region + index) % 2 == 0:
                        selected = selected[1:] + group[recurring_stops:recurring_stops + 1]
                    if stratum == "stress" and (index % 2 == 1 or region == index // 2):
                        selected = selected[1:] + group[recurring_stops:]
                    if offset == 5 and region == index % k:
                        selected = selected[:-1]
                    if stratum == "stress":
                        total = capacity - day_rng.choice((0, 0, 1, 2))
                    else:
                        regional = day_rng.randint(-3, 3)
                        total = (70 + 7 * ((region + index) % 3)) * capacity // 100 + surge + regional
                    quantities = distribute([weights[node] + day_rng.randint(0, 3) for node in selected], total)
                    if offset in (3, 5) and region == 0:
                        quantities[-1], quantities[0] = 0, quantities[0] + quantities[-1]
                    shift = 7 if offset in (3, 4) else 0
                    dx, dy = day_rng.randint(-shift, shift), day_rng.randint(-shift, shift)
                    for node, demand in zip(selected, quantities):
                        x, y = points[node]
                        active[node] = (x + dx, y + dy)
                        demands[node] = demand
                    region_routes.append(selected)
            (output / instance).write_text(vroom_text(series, depot, active, demands, capacity))
            if region_routes:
                problem = load(output / instance, k, exact)
                routes = [historical_order(problem, route) for route in problem.internal(region_routes)]
                cost = problem.check(routes)
                witness = f"history/{case_id}.routes"
                (output / witness).write_text(problem.route_text(routes, cost))
        problem = load(output / instance, k, exact)
        previous_path = previous["routes"] if previous else None
        row = {"case_id": case_id, "date": str(day), "partition": partition, "family": family,
               "series": series, "base_day": base_day, "stratum": stratum, "changes": CHANGES[offset],
               "fleet_policy": "exactly" if exact else "at-most", "fleet": k, "capacity": capacity,
               "customers": len(problem.ids) - 1, "depot": depot, "demand": sum(problem.demands),
               "utilization": sum(problem.demands) / (k * capacity), "instance": instance.as_posix(),
               "instance_sha256": digest(output / instance), "previous": previous_path,
               "previous_sha256": previous["sha256"] if previous else None,
               "previous_case_id": previous["case_id"] if previous else None,
               "previous_available_at": previous["available_at"] if previous else None,
               "witness": witness, "witness_sha256": digest(output / witness) if witness else None,
               "proof": proof, "input_as_of": as_of, "dispatch_cutoff": as_of, "timezone": "UTC",
               "instance_seed": day_seed}
        if offset:
            rows.append(row)
        if witness:
            previous = {"case_id": case_id, "date": str(day), "routes": witness, "instance": str(instance),
                        "instance_sha256": row["instance_sha256"], "fleet": k, "fleet_policy": row["fleet_policy"],
                        "sha256": row["witness_sha256"], "available_at": f"{day}T16:00:00Z"}
            history.append(previous)
        else:
            previous = None
    return rows, history


def import_public(output, paths, k, exact):
    manifest_path = PROJECT / "benchmarks/public/manifest.csv"
    with manifest_path.open(newline="") as manifest:
        known = {row["instance"]: row for row in csv.DictReader(manifest)}
    days = []
    for name in paths:
        original = Path(name)
        source = known.get(original.stem)
        if not original.exists() and source:
            original = manifest_path.parent / source["file"]
        original = original.resolve(strict=True)
        content_hash = digest(original)
        if source and source["sha256"] != content_hash:
            raise ValueError(f"public manifest hash mismatch for {original}")
        hint = re.search(r"-k(\d+)$", original.stem)
        fleet = k if k is not None else (int(hint.group(1)) if hint else None)
        if fleet is None:
            raise ValueError(f"{original.name} requires --public-fleet")
        problem = load(original, fleet, exact)
        instance = Path("instances") / original.name
        shutil.copyfile(original, output / instance)
        days.append({"case_id": original.stem, "date": None, "partition": "public", "family": "CVRPLIB",
                     "series": original.stem, "base_day": original.stem, "stratum": "public",
                     "changes": "public static instance", "fleet_policy": "exactly" if exact else "at-most",
                     "fleet": fleet, "capacity": problem.capacity, "customers": len(problem.ids) - 1,
                     "demand": sum(problem.demands), "utilization": sum(problem.demands) / (fleet * problem.capacity),
                     "depot": problem.depot, "instance": str(instance), "instance_sha256": content_hash,
                     "previous": None, "witness": None, "proof": None, "source": str(original),
                     "public_metadata": source, "public_fleet_source": "override" if k is not None else "instance name"})
    return days


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--partition", choices=("train", "selection", "held-out"))
    source.add_argument("--public", metavar="INSTANCE", nargs="+")
    parser.add_argument("--public-fleet", type=int)
    parser.add_argument("--public-exact", action="store_true")
    parser.add_argument("--freeze", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    freeze = validate_freeze(args.freeze) if args.partition == "held-out" else None
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    (output / "instances").mkdir()
    (output / "history").mkdir()
    history = []
    if args.partition:
        with SPLIT.open(newline="") as source_file:
            split, = [row for row in csv.DictReader(source_file) if row["partition"] == args.partition]
        days = []
        for index in range(SERIES_COUNT):
            cases, source_plans = make_series(output, split, index)
            days.extend(cases)
            history.extend(source_plans)
        days.sort(key=lambda row: (row["date"], row["series"]))
    else:
        split = None
        days = import_public(output, args.public, args.public_fleet, args.public_exact)
    write_json(output / "manifest.json", {"schema": 1, "split": split, "split_sha256": digest(SPLIT),
                                           "profile": "engineering-v1" if split else "public-import",
                                           "workload_source_sha256": digest(Path(__file__)),
                                           "problem_source_sha256": digest(Path(__file__).with_name("problem.py")),
                                           "synthetic": bool(split), "freeze": freeze, "history": history, "days": days})


if __name__ == "__main__":
    main()
