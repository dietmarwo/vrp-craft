#!/usr/bin/env python3
"""Run equal-allowance and fixed-placement tests from immutable checked covers."""

import argparse
from collections import defaultdict
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import resource
import statistics
import subprocess
import sys
import time

from vrp_craft import vrpddp


ARMS = ("E0", "E1", "E2", "E3", "ER0", "ER1", "ER")
BUDGETS = (50, 200, 500)
PLACEMENTS = 20_000
RESERVE_MS = 17
SEED = 530


def sha(data):
    return hashlib.sha256(data).hexdigest()


def canonical(data):
    return json.dumps(data, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def load(path):
    raw = path.read_bytes()
    return json.loads(raw), sha(raw)


def module(path):
    spec = importlib.util.spec_from_file_location("archived_nagy_checker", path)
    checker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(checker)
    return checker


def model_fields(instance):
    n = instance["num_customers"]
    customers = sorted(instance["customers"], key=lambda row: row["id"])
    if [customer["id"] for customer in customers] != list(range(1, n + 1)):
        raise ValueError("customer IDs must be 1 through n")
    return (
        n,
        instance["vehicle_capacity"],
        [customer["delivery_demand"] for customer in customers],
        [customer["pickup_demand"] for customer in customers],
    )


def direct_check(instance, solution):
    n, capacity, delivery, pickup = model_fields(instance)
    distance = instance["distance_matrix"]
    visited, detailed, cost = set(), [], 0
    for route in solution["routes"]:
        if len(route) < 3 or route[0] != 0 or route[-1] != 0:
            raise ValueError("bad route endpoints")
        active = route[1:-1]
        if any(type(service) is not int or not 1 <= service <= 2 * n for service in active):
            raise ValueError("bad service ID")
        load = sum(delivery[service - 1] for service in active if service <= n)
        if not 0 <= load <= capacity:
            raise ValueError("invalid initial load")
        stops = [{"node_id": 0, "role": "depot", "customer_id": 0, "delivery": 0, "pickup": 0}]
        previous = 0
        for service in active:
            if service in visited:
                raise ValueError("duplicate service")
            if previous > n and previous - n == service:
                raise ValueError("pickup precedes its own delivery")
            visited.add(service)
            site = service - n if service > n else service
            previous_site = previous - n if previous > n else previous
            unload = delivery[site - 1] if service <= n else 0
            collect = pickup[site - 1] if service > n else 0
            load = load - unload + collect
            if not 0 <= load <= capacity:
                raise ValueError("invalid prefix load")
            cost += distance[previous_site][site]
            stops.append({"node_id": service, "role": "backhaul" if service > n else "linehaul", "customer_id": site, "delivery": unload, "pickup": collect})
            previous = service
        cost += distance[previous - n if previous > n else previous][0]
        stops.append({"node_id": 0, "role": "depot", "customer_id": 0, "delivery": 0, "pickup": 0})
        detailed.append(stops)
    if len(visited) != 2 * n or cost != solution["objective_value"]:
        raise ValueError("raw coverage or recomputed cost disagrees")
    return {**solution, "routes_detailed": detailed}


def checked_cover(instance, cover):
    checked = direct_check(instance, cover)
    if vrpddp.validate_solution(instance, checked) != checked["objective_value"]:
        raise ValueError("vrpddp.validate_solution disagrees with independent walk")
    if "routes_detailed" in cover and cover["routes_detailed"] != checked["routes_detailed"]:
        raise ValueError("saved details disagree with raw service sequences")
    return checked


def audit(checker, cache, instance, case_digest, cover):
    route_digest = sha(canonical(cover["routes"]))
    key = case_digest, route_digest
    if key not in cache:
        result = checker.check_feasibility(instance, cover)
        if not result["feasible"] or result["computed_objective_value"] != cover["objective_value"]:
            raise ValueError(f"archived Nagy checker disagrees: {result}")
        cache[key] = {"feasible": True, "computed_objective_value": result["computed_objective_value"]}
    return route_digest, cache[key]


def request(instance, baseline):
    n, capacity, delivery, pickup = model_fields(instance)
    lines = [
        [n, capacity, baseline["objective_value"], len(baseline["routes"])],
        delivery,
        pickup,
        *instance["distance_matrix"],
        *[[len(route) - 2, *route[1:-1]] for route in baseline["routes"]],
    ]
    return "\n".join(" ".join(map(str, row)) for row in lines).encode()


def measure(binary, instance, baseline, arm, budget):
    # The source incumbent is already parsed and audited. Per-call copying,
    # serialization, subprocess launch, result decoding and verification are charged.
    fixed = budget is None
    wall_start = time.monotonic_ns()
    start_ns = time.time_ns()
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    parent_before = time.process_time_ns()
    payload = request(instance, baseline)
    elapsed_us = (time.monotonic_ns() - wall_start) // 1_000
    duration_us = 0 if fixed else max(1, (budget - RESERVE_MS) * 1_000 - elapsed_us)
    polish_us = 0 if fixed else min(budget * 250, 20_000, duration_us)
    work = PLACEMENTS if fixed else 2**64 - 1
    remaining = 10 if fixed else max(0, budget / 1_000 - elapsed_us / 1e6)
    checked = baseline
    diagnostic = None
    closure = None
    failure = ""
    try:
        process = subprocess.run(
            (binary, arm, str(duration_us), str(polish_us), str(work), str(SEED)),
            input=payload,
            capture_output=True,
            timeout=remaining,
            check=False,
        )
        if process.returncode:
            raise ValueError(process.stderr.decode().strip())
        diagnostic = json.loads(process.stdout)
        proposal = diagnostic["solution"]
        if (proposal["objective_value"], proposal["routes"]) != (baseline["objective_value"], baseline["routes"]):
            checked = checked_cover(instance, proposal)
        closure = diagnostic["search"] and diagnostic["search"]["best_closure"]
        if closure is not None:
            if len(closure["routes"]) != len(baseline["routes"]) - 1:
                raise ValueError("best closure does not eliminate exactly one route")
        if checked["objective_value"] > baseline["objective_value"]:
            raise ValueError("treatment worsened its starting incumbent")
        if diagnostic["search"] and diagnostic["search"]["truncated"] == "deadline":
            failure = "operator_deadline"
    except subprocess.TimeoutExpired:
        failure = "subprocess_deadline"
    wall_ns = time.monotonic_ns() - wall_start
    parent_ns = time.process_time_ns() - parent_before
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    if not fixed and wall_ns > budget * 1_000_000 and failure != "subprocess_deadline":
        failure = "verification_deadline"
    if failure:
        checked = baseline
    return checked, closure, {
        "started_unix_ns": start_ns,
        "ended_unix_ns": time.time_ns(),
        "charged_wall_ns": wall_ns,
        "child_cpu_s": after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime,
        "parent_cpu_ns": parent_ns,
        # subprocess.run reaps the single Rust process even on timeout.
        "active_children_after": 0,
        "work_cap": work,
        "rust_budget_us": duration_us,
        "polish_budget_us": polish_us,
        "validation_reserve_ms": 0 if fixed else RESERVE_MS,
        "failure": failure,
        "diagnostic": diagnostic,
    }


def gain(control, cost):
    return 100 * (control - cost) / control if control else 0.0


def summarize(gains):
    return {
        "count": len(gains),
        "mean_pct": statistics.mean(gains),
        "median_pct": statistics.median(gains),
        "wins": sum(value > 0 for value in gains),
        "ties": sum(value == 0 for value in gains),
        "losses": sum(value < 0 for value in gains),
        "worst_pct": min(gains),
        "mean_without_best_pct": statistics.mean(sorted(gains)[:-1]) if len(gains) > 1 else None,
    }


def panel_summary(records):
    groups = defaultdict(list)
    for line in records:
        groups[line["block"], line["budget_ms"], line["arm"]].append(line)
    table = []
    for (block, budget, arm), group in groups.items():
        result = {
            "block": block, "budget_ms": budget, "arm": arm,
            **summarize([row["gain_pct"] for row in group]),
            "mean_short_loss_pct": statistics.mean(row["short_loss_pct"] for row in group),
            "failures": sum(bool(row["failure"]) for row in group),
            "elapsed_median_ms": statistics.median(row["charged_wall_ns"] / 1e6 for row in group),
            "layout_wins": {str(cluster): sum(
                row["gain_pct"] > 0 and row["clustered"] == cluster for row in group
            ) for cluster in (True, False)},
        }
        for key in ("clustered", "size", "load"):
            result[key] = {
                str(value): summarize([row["gain_pct"] for row in group if row[key] == value])
                for value in sorted({row[key] for row in group})
            }
        eligible = [row["diagnostic"]["search"] for row in group
                    if row["diagnostic"] and row["diagnostic"]["search"]]
        result["excluded"] = sum(row["eligibility"] != "eligible" for row in eligible)
        result["donors_attempted"] = sum(len(row["donors"]) for row in eligible)
        result["truncated"] = {kind: sum(row["truncated"] == kind for row in eligible)
                               for kind in ("work", "deadline")}
        result["any_feasible_closures"] = sum(row["best_closure"] is not None for row in eligible)
        result["any_profitable_closures"] = sum(row["best_donor"] is not None for row in eligible)
        result["chain_used_for_best"] = sum(row["best_depth"] > 0 for row in eligible)
        result["placements_total"] = sum(row["placements"] for row in eligible)
        result["raw_mean_pct"] = statistics.mean(
            gain(row["start_cost"], row["diagnostic"]["raw_cost"])
            if row["diagnostic"] and not row["failure"] else 0 for row in group
        )
        table.append(result)
    return table


def rotated(values, offset):
    start = offset % len(values)
    return values[start:] + values[:start]


def run(args):
    checker = module(args.checker)
    cache = {}
    rows = []
    cpu = sorted(os.sched_getaffinity(0))
    if len(cpu) != 1:
        raise ValueError("benchmark requires exactly one pinned CPU")
    args.output.mkdir(parents=True, exist_ok=True)
    source = Path(__file__).parent
    native = source.parents[2] / "src" / "vrpddp"
    dependencies = sorted(source.glob("*.rs")) + sorted(native.rglob("*.rs")) + [Path(__file__)]
    source_digest = sha(b"".join(path.read_bytes() for path in dependencies))
    binary_digest = sha(args.binary.read_bytes())
    checker_digest = sha(args.checker.read_bytes())
    if args.panel:
        cases = [directory.name for directory in sorted(args.panel.iterdir())
                 if (directory / "input.json").is_file()]
    else:
        cases = [path.stem for path in sorted(args.old_inputs.glob("*.json"))
                 if path.stem.endswith(("100", "199")) and (args.old_routes / path.name).is_file()]
    if args.cases:
        cases = [case for case in cases if case in args.cases]
    if not cases:
        raise ValueError("no cases found")
    if not args.cases and len(cases) != args.expected_cases:
        raise ValueError(f"expected {args.expected_cases} panel inputs, found {len(cases)}")
    with (args.output / "runs.jsonl").open("x", buffering=1) as log:
        for index, case in enumerate(cases):
            if args.panel:
                root = args.panel / case
                instance, input_digest = load(root / "input.json")
                full, full_digest = load(root / "full.json")
                short_paths = {budget: root / f"short{budget}.json" for budget in args.budgets}
            else:
                instance, input_digest = load(args.old_inputs / f"{case}.json")
                wrapper, full_digest = load(args.old_routes / f"{case}.json")
                if wrapper["case_sha256"] != input_digest:
                    raise ValueError(f"{case} cached witness input digest mismatch")
                full = wrapper["solution"]
                short_paths = {}
            full = checked_cover(instance, full)
            full_routes, _ = audit(checker, cache, instance, input_digest, full)
            shorts = {}
            for budget, path in short_paths.items():
                if "net" not in args.blocks:
                    continue
                short, digest = load(path)
                short = checked_cover(instance, short)
                audit(checker, cache, instance, input_digest, short)
                shorts[budget] = short, digest
            plans = []
            if "work" in args.blocks:
                plans.append(("work", None, full, full_digest))
            for budget in rotated(args.budgets, index):
                if "gross" in args.blocks:
                    plans.append(("gross", budget, full, full_digest))
                if "net" in args.blocks:
                    plans.append(("net", budget, *shorts[budget]))
            for offset, (block, budget, baseline, baseline_digest) in enumerate(rotated(plans, index)):
                for arm in rotated(args.arms, index + offset):
                    try:
                        checked, closure, timing = measure(args.binary, instance, baseline, arm, budget)
                        audit_start = time.monotonic_ns()
                        route_digest, verdict = audit(checker, cache, instance, input_digest, checked)
                        closure_digest, closure_verdict = (None, None)
                        if closure is not None:
                            if (closure["objective_value"], closure["routes"]) == (checked["objective_value"], checked["routes"]):
                                closure = checked
                            else:
                                closure = checked_cover(instance, closure)
                            closure_digest, closure_verdict = audit(checker, cache, instance, input_digest, closure)
                        audit_ns = time.monotonic_ns() - audit_start
                    except Exception as error:
                        log.write(json.dumps({"case": case, "arm": arm, "block": block,
                                              "budget_ms": budget, "invalid": str(error)}) + "\n")
                        raise
                    record = {
                        "case": case, "input_sha256": input_digest, "full_sha256": full_digest,
                        "start_sha256": baseline_digest, "full_routes_sha256": full_routes,
                        "start_routes_sha256": sha(canonical(baseline["routes"])),
                        "witness_routes_sha256": route_digest, "raw_closure_sha256": closure_digest,
                        "source_sha256": source_digest, "binary_sha256": binary_digest,
                        "checker_sha256": checker_digest, "python": sys.version, "arm": arm,
                        "budget_ms": budget, "seed": SEED, "block": block, "cpu": cpu,
                        "start_cost": baseline["objective_value"], "full_cost": full["objective_value"],
                        "short_loss_pct": -gain(full["objective_value"], shorts.get(budget, (full,))[0]["objective_value"]),
                        "gain_pct": gain(full["objective_value"], checked["objective_value"]),
                        "operator_gain_pct": gain(
                            baseline["objective_value"], timing["diagnostic"]["raw_cost"],
                        ) if arm != "E0" and not timing["failure"] else 0.0,
                        "solution": checked, "archived_audit_ns": audit_ns, "archived_verdict": verdict,
                        "raw_archived_verdict": closure_verdict, "workers": 1,
                        "clustered": instance.get("clustered", "-C" in case),
                        "size": instance["num_customers"],
                        "load": case[1] if len(case) > 2 and case[1] in "LM" else "campaign",
                        "branch": "separate", **timing,
                    }
                    log.write(json.dumps(record, separators=(",", ":")) + "\n")
                    rows.append(record)
            print(f"{case} {len(rows)}", flush=True)
    (args.output / "summary.json").write_text(json.dumps(panel_summary(rows), indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--checker", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    panel = parser.add_mutually_exclusive_group(required=True)
    panel.add_argument("--panel", type=Path)
    panel.add_argument("--old-inputs", type=Path)
    parser.add_argument("--old-routes", type=Path)
    parser.add_argument("--cases", nargs="+")
    parser.add_argument("--expected-cases", type=int, default=32)
    parser.add_argument("--arms", nargs="+", choices=ARMS, default=ARMS)
    parser.add_argument("--budgets", nargs="+", type=int, choices=BUDGETS, default=BUDGETS)
    parser.add_argument("--blocks", nargs="+", choices=("gross", "net", "work"))
    args = parser.parse_args()
    args.binary = args.binary.resolve()
    if args.blocks is None:
        args.blocks = ("gross", "net", "work") if args.panel else ("gross", "work")
    if args.old_inputs and (not args.old_routes or "net" in args.blocks):
        parser.error("archived cases require --old-routes and support gross and work blocks")
    run(args)


if __name__ == "__main__":
    main()
