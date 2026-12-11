#!/usr/bin/env python3
"""Synthetic exactly-K repeated-day smoke benchmark for native AILS variants."""

import argparse
import csv
from datetime import date, timedelta
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import platform
import random
import statistics
import subprocess


SELECTORS = ("baseline", "seed", "pfd", "ddd", "en")
SEEDS = (10001, 10002, 10003)
HISTORY_SEED = 10000
ITERATIONS = 80
CAPACITY = 75
FLEET = 6
CENTERS = ((23, 24), (45, 28), (68, 23), (25, 55), (47, 58), (69, 55))
DEMAND_PATTERN = (5, 6, 8, 8, 10, 7, 7, 6, 8, 7)
DAYS = (
    ("history", 0),
    ("perturbed", 1),
    ("unchanged", 1),
    ("perturbed", 2),
    ("perturbed", 3),
)
PROJECT = Path(__file__).resolve().parents[2]


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def generate():
    rng = random.Random(10000)
    base = [(46, 41)]
    demands = [0]
    for cx, cy in CENTERS:
        for demand in DEMAND_PATTERN:
            base.append((cx + rng.randint(-10, 10), cy + rng.randint(-10, 10)))
            demands.append(demand)
    coordinates = {0: base}
    for variant in (1, 2, 3):
        rng = random.Random(10010 + variant)
        # Keep the depot and exact same customer/demand mapping every day.
        coordinates[variant] = [base[0]] + [
            (x + rng.randint(-3, 3), y + rng.randint(-3, 3)) for x, y in base[1:]
        ]
    first_day = date(2025, 1, 6)
    return [
        (first_day + timedelta(days=index), profile, coordinates[variant], demands)
        for index, (profile, variant) in enumerate(DAYS)
    ]


def instance_text(coords, demands):
    lines = [
        "NAME : grid-A-recurring", "COMMENT : Synthetic Stage 4 engineering fixture",
        "TYPE : CVRP", f"DIMENSION : {len(coords)}", "EDGE_WEIGHT_TYPE : EUC_2D",
        f"CAPACITY : {CAPACITY}", "NODE_COORD_SECTION",
    ]
    lines.extend(f"{i} {x} {y}" for i, (x, y) in enumerate(coords, 1))
    lines.append("DEMAND_SECTION")
    lines.extend(f"{i} {demand}" for i, demand in enumerate(demands, 1))
    lines.extend(("DEPOT_SECTION", "1", "-1", "EOF"))
    return "\n".join(lines) + "\n"


def fields(line):
    return dict(item.split("=", 1) for item in line.split() if "=" in item)


def execute(binary, *args):
    return subprocess.run([binary, *map(str, args)], text=True, capture_output=True, check=False)


def check_plan(binary, instance, route_file):
    result = execute(binary, "check", instance, route_file, "--exact-routes", FLEET)
    if result.returncode:
        raise RuntimeError(f"Independent checker rejected {route_file}: {result.stderr.strip()}")
    report = fields(result.stdout)
    assert report["vehicles"] == str(FLEET), report
    return int(report["cost"])


def solve(binary, instance, route_file, selector, seed, previous=None):
    command = ["solve", instance, "--exact-routes", FLEET, "--seed", seed,
               "--iterations", ITERATIONS, "--selector", selector]
    if previous:
        command.extend(("--previous", previous))
    result = execute(binary, *command)
    status = fields(result.stderr.splitlines()[-1]) if result.stderr.splitlines() else {}
    if result.returncode == 0:
        route_file.write_text(result.stdout)
        cost = check_plan(binary, instance, route_file)
        if int(status["iterations"]) != ITERATIONS:
            raise RuntimeError(f"Expected {ITERATIONS} iterations for {route_file}, got {status}")
    elif result.returncode in (3, 4):
        cost = None
    else:
        raise RuntimeError(f"Solve failed on {instance} {selector} {seed}: {result.stderr.strip()}")
    return cost, result.returncode, status, result.stderr.strip().replace("\n", " | ")


def reuse_cost(binary, instance, previous, coords, route_file):
    # Previous routes are used verbatim on the new day. Their old objective
    # claim is replaced so the independent checker can validate today's cost.
    lines = previous.read_text().splitlines()
    cost = 0
    for line in lines[1:-1]:
        stops = [1] + list(map(int, line.split()[2:])) + [1]
        for a, b in zip(stops, stops[1:]):
            x, y = coords[a - 1]
            ox, oy = coords[b - 1]
            cost += math.floor(math.hypot(x - ox, y - oy) + 0.5)
    route_file.write_text("\n".join(lines[:-1] + [f"cost {cost}"]) + "\n")
    return check_plan(binary, instance, route_file)


def write_csv(path, rows):
    with path.open("w", newline="") as output:
        writer = csv.DictWriter(output, fieldnames=rows[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def run_trials(binary, output):
    instances = output / "instances"
    plans = output / "routes"
    instances.mkdir()
    plans.mkdir()
    previous = None
    trial_rows = []
    reused = []
    source_plans = []
    metadata = []
    generated = generate()
    for index, (day, profile, coords, demands) in enumerate(generated):
        instance = instances / f"{day}.vrp"
        instance.write_text(instance_text(coords, demands))
        metadata.append({"day": str(day), "profile": profile, "instance": f"instances/{instance.name}",
                         "sha256": digest(instance)})
        if previous is not None:
            reused_plan = plans / f"{day}-reuse.routes"
            direct_cost = reuse_cost(binary, instance, previous, coords, reused_plan)
            reused.append({"day": str(day), "profile": profile, "checked_cost": direct_cost,
                           "previous": f"routes/{previous.name}", "routes": f"routes/{reused_plan.name}",
                           "sha256": digest(reused_plan)})
            for seed in SEEDS:
                # Rotate variant ordering and alternate start ordering so timing
                # does not systematically put one method first.
                shift = (index + seed) % len(SELECTORS)
                methods = SELECTORS[shift:] + SELECTORS[:shift]
                for selector in methods:
                    modes = ("cold", "warm") if (index + seed) % 2 else ("warm", "cold")
                    for mode in modes:
                        plan = plans / f"{day}-{seed}-{selector}-{mode}.routes"
                        prior = previous if mode == "warm" else None
                        result, code, diagnostics, raw_diagnostics = solve(binary, instance, plan, selector, seed, prior)
                        trial_rows.append({
                            "day": str(day), "profile": profile, "seed": seed, "selector": selector, "start": mode,
                            "iteration_budget": ITERATIONS, "exit_code": code, "status": diagnostics["status"],
                            "warm_status": diagnostics["warm_start"], "verified_cost": result,
                            "direct_reuse_cost": direct_cost, "vehicles": diagnostics["vehicles"],
                            "first_feasible_ms": diagnostics["first_feasible_ms"],
                            "end_to_end_ms": diagnostics["end_to_end_ms"], "iterations": diagnostics["iterations"],
                            "selector_calls": diagnostics["selector_calls"],
                            "selector_fallbacks": diagnostics["selector_fallbacks"],
                            "instance": f"instances/{instance.name}", "previous": f"routes/{prior.name}" if prior else "",
                            "routes": f"routes/{plan.name}" if result is not None else "",
                            "routes_sha256": digest(plan) if result is not None else "",
                            "diagnostics": raw_diagnostics,
                        })
        if index < len(generated) - 1:
            previous = plans / f"{day}-history.routes"
            cost, code, diagnostics, raw_diagnostics = solve(binary, instance, previous, "baseline", HISTORY_SEED)
            if code != 0:
                raise RuntimeError(f"Previous-day history could not be generated for {day}: {raw_diagnostics}")
            source_plans.append({
                "day": str(day), "seed": HISTORY_SEED, "checked_cost": cost, "iterations": diagnostics["iterations"],
                "routes": f"routes/{previous.name}", "sha256": digest(previous), "diagnostics": raw_diagnostics,
            })
    write_csv(output / "trials.csv", trial_rows)
    write_csv(output / "direct-reuse.csv", reused)
    write_csv(output / "history.csv", source_plans)
    return trial_rows, reused, metadata


def summarize(output, trials, reused):
    totals = []
    differences = []
    for selector in SELECTORS:
        subset = [row for row in trials if row["selector"] == selector]
        for start in ("cold", "warm"):
            arm = [row for row in subset if row["start"] == start]
            feasible = [row for row in arm if row["verified_cost"] is not None]
            costs = [row["verified_cost"] for row in feasible]
            first = [float(row["first_feasible_ms"]) for row in feasible]
            totals.append({
                "selector": selector, "start": start, "trials": len(arm), "feasible": len(feasible),
                "mean_cost": f"{statistics.mean(costs):.3f}" if feasible else "",
                "median_first_feasible_ms": f"{statistics.median(first):.3f}" if feasible else "",
                "fallbacks": sum(int(row["selector_fallbacks"]) for row in arm),
            })
        paired = {}
        for row in subset:
            paired.setdefault((row["day"], row["seed"]), {})[row["start"]] = row["verified_cost"]
        good = [(costs["cold"], costs["warm"]) for costs in paired.values() if None not in costs.values()]
        delta = [warm - cold for cold, warm in good]
        differences.append({
            "selector": selector, "both_feasible": len(good),
            "cold_only": sum(costs["cold"] is not None and costs["warm"] is None for costs in paired.values()),
            "warm_only": sum(costs["warm"] is not None and costs["cold"] is None for costs in paired.values()),
            "warm_lower": sum(d < 0 for d in delta), "equal": delta.count(0), "warm_higher": sum(d > 0 for d in delta),
            "mean_warm_minus_cold": f"{statistics.mean(delta):.3f}" if delta else "",
        })
    write_csv(output / "summary.csv", totals)
    write_csv(output / "paired.csv", differences)
    print(f"Checked feasible solves: {sum(row['verified_cost'] is not None for row in trials)}/{len(trials)}")
    print(f"Checked previous-day reuse controls: {len(reused)}")
    print((output / "summary.csv").read_text(), end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=PROJECT / "target/release/ails-rust")
    parser.add_argument("--output", type=Path, required=True, help="new directory for trial data and checked plans")
    parser.add_argument("--cpu", type=int, help="pin the driver and child processes to this CPU on Linux")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    if args.cpu is not None:
        os.sched_setaffinity(0, {args.cpu})
    args.output.mkdir(parents=True, exist_ok=False)
    trials, reused, instances = run_trials(binary, args.output)
    summarize(args.output, trials, reused)
    manifest = {
        "profile": "synthetic Stage 4 training-window engineering smoke",
        "template_family": "grid-A", "cost": "rounded EUC_2D with both depot legs",
        "fleet": {"exactly": FLEET, "capacity": CAPACITY},
        "budget": {"iterations": ITERATIONS},
        "selectors": SELECTORS, "seeds": SEEDS, "history_seed": HISTORY_SEED,
        "affinity": sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None,
        "solver_sha256": digest(binary), "python": platform.python_version(),
        "machine": platform.machine(), "instances": instances,
    }
    (args.output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    main()
