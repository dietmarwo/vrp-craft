#!/usr/bin/env python3
"""Build and audit the deterministic eight-thread dispatch workload."""

import argparse
from collections import defaultdict
import csv
from datetime import date, datetime, timedelta
from functools import lru_cache
import json
from pathlib import Path
import random
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
OPERATIONAL = ROOT / "benchmarks/operational"
sys.path.insert(0, str(ROOT))
sys.path.append(str(OPERATIONAL))
from benchmarks.operational import workload as operational
from problem import load, route_file

PUBLIC = ROOT / "benchmarks/public/manifest.csv"
ARCHIVED = ROOT / "evidence/operational/inputs"
BANDS = ((100, 249), (250, 499), (500, 749), (750, 1000))
SIZES = (100, 250, 500, 1000)
SEEDS = {
    "development": (41001, 41002, 41003),
    "profile": (41001, 41002, 41003),
    "generator-check": (41001, 41002, 41003),
    "selection": tuple(range(42001, 42006)),
    "qualification": tuple(range(43001, 43006)),
}
SCHEDULE = {
    "development": {"public-x": (1000,), "synthetic": (250,)},
    "profile": {"public-x": (5000,)},
    "generator-check": {"larger-recurring": (1000,)},
    "selection": {"public-x": (1000, 5000), "synthetic": (250,)},
    "qualification": {
        "public-x": (1000, 5000), "public-x-k-plus-one": (1000,),
        "synthetic": (250, 1000), "larger-recurring": (1000,),
    },
}
TOTALS = {
    "development": (168, 60_000),
    "profile": (6, 30_000),
    "generator-check": (72, 72_000),
    "selection": (320, 300_000),
    "qualification": (1080, 1_380_000),
}
RECURRENCE_STRATA = ("history", "demand-coordinate-change", "customer-replacement", "capacity-repair")
digest = operational.digest
write_json = operational.write_json


def require(condition, message):
    if not condition:
        raise ValueError(message)


def checked_path(root, name, expected):
    relative = Path(name)
    require(relative.parts and not relative.is_absolute() and ".." not in relative.parts,
            f"path escapes workload: {name}")
    path = root / relative
    require(path.resolve(strict=True).is_relative_to(root.resolve()), f"path escapes workload: {name}")
    require(expected and digest(path) == expected, f"workload checksum mismatch: {name}")
    return path


def public_band(customers):
    lower, upper = next((lo, hi) for lo, hi in BANDS if lo <= customers <= hi)
    return f"{lower}-{upper}"


def public_lists():
    with PUBLIC.open(newline="") as source:
        rows = [row for row in csv.DictReader(source) if row["set"] == "X"]
    routine = [row for row in rows if row["routine"] == "1"]
    pool = [row for row in rows if row["split"] == "independent" and row["routine"] == "0"]
    selection, confirmation = [], []
    for lower, upper in BANDS:
        eligible = sorted((row for row in pool if lower <= int(row["customers"]) <= upper),
                          key=lambda row: row["sha256"])
        require(len(eligible) >= 8, f"insufficient X cases in band {lower}-{upper}")
        confirmation.extend((row, rank) for rank, row in enumerate(eligible[:6], 1))
        selection.extend((row, rank) for rank, row in enumerate(eligible[6:8], 7))
    require(len(routine) == 8, "expected eight routine X cases")
    profile = sorted(routine, key=lambda row: int(row["customers"]))[-2:]
    return {
        "development": [(row, None) for row in routine],
        "profile": [(row, None) for row in profile],
        "selection": selection,
        "qualification": confirmation,
    }


def import_public(root, selected, phase):
    imported = operational.import_public(root, [str(PUBLIC.parent / row["file"]) for row, _ in selected],
                                         None, False)
    for day, (row, rank) in zip(imported, selected, strict=True):
        name = day["case_id"]
        require(day["customers"] == int(row["customers"]), f"customer count differs for {name}")
        case = {
            "id": name, "day_id": name, "group": "public-x", "stratum": public_band(day["customers"]),
            "series": None, "start": "cold", "fleet": "at-most", "k": day["fleet"], "rounding": True,
            "instance": day["instance"], "instance_sha256": day["instance_sha256"],
            "customers": day["customers"], "demand": day["demand"], "capacity": day["capacity"],
            "previous": None, "previous_sha256": None, "date": None, "proof": None,
            "public_hash_rank": rank, "deadlines_ms": SCHEDULE[phase]["public-x"],
        }
        yield case
        if phase == "qualification":
            yield dict(case, id=f"{name}-k-plus-one", group="public-x-k-plus-one", k=case["k"] + 1,
                       deadlines_ms=SCHEDULE[phase]["public-x-k-plus-one"])


def fleet(row):
    return "exact" if row["fleet_policy"] == "exactly" else "at-most"


def starts(day, group, phase, **metadata):
    common = {
        "day_id": day["case_id"], "group": group, "stratum": day["stratum"], "series": day["series"],
        "fleet": fleet(day), "k": day["fleet"], "rounding": True,
        "deadlines_ms": SCHEDULE[phase][group],
        **{field: day[field] for field in ("instance", "instance_sha256", "capacity", "customers", "demand",
                                          "date", "input_as_of", "dispatch_cutoff", "witness", "witness_sha256",
                                          "proof")},
        **metadata,
    }
    for start in ("cold", "warm"):
        yield dict(common, id=f"{day['case_id']}-{start}", start=start, **{
            field: day[field] if start == "warm" else None
            for field in ("previous", "previous_sha256", "previous_case_id", "previous_available_at")
        })


def import_synthetic(root, partition, phase):
    source = ARCHIVED / partition
    archived = json.loads((source / "manifest.json").read_text())
    require(archived["split"]["partition"] == partition and archived["synthetic"],
            f"invalid archived synthetic split: {partition}")
    series_by_day = {day["case_id"]: day["series"] for day in archived["days"]}
    cases, history = [], []
    histories = {}
    for plan in archived["history"]:
        history_path = f"history/{plan['case_id']}.routes"
        row = dict(plan, k=plan["fleet"], fleet=fleet(plan), rounding=True,
                   series=series_by_day.get(plan["case_id"], plan["case_id"].rsplit("-", 3)[0]),
                   routes=history_path)
        history.append(row)
        histories[plan["case_id"]] = history_path
        for name_key, hash_key in (("instance", "instance_sha256"), ("routes", "sha256")):
            path = checked_path(source, plan[name_key], plan[hash_key])
            shutil.copyfile(path, root / row[name_key])
    for day in archived["days"]:
        path = checked_path(source, day["instance"], day["instance_sha256"])
        shutil.copyfile(path, root / day["instance"])
        day = dict(day, previous=histories[day["previous_case_id"]], witness=histories.get(day["case_id"]))
        cases.extend(starts(day, "synthetic", phase, source_partition=partition,
                            instance_seed=day["instance_seed"]))
    return cases, history


def initial_stops(customers, rng):
    depot = 1001
    points, demands = {depot: (100, 100)}, {depot: 0}
    nodes = list(range(1009, 1009 + 3 * customers, 3))
    rng.shuffle(nodes)
    routes = [nodes[first:first + 10] for first in range(0, customers, 10)]
    neighborhoods = ((60, 60), (140, 60), (60, 140), (140, 140))
    for index, route in enumerate(routes):
        cx, cy = neighborhoods[index % len(neighborhoods)]
        cx += rng.randint(-28, 28)
        cy += rng.randint(-28, 28)
        for node in route:
            points[node] = (cx + rng.randint(-44, 44), cy + rng.randint(-44, 44))
            demands[node] = rng.randint(4, 9)
    return depot, points, demands, routes


def move_point(point, rng):
    x, y = point
    return x + rng.choice((-8, -6, -4, -2, 2, 4, 6, 8)), y + rng.randint(-8, 8)


def change_demands_and_points(points, demands, routes, customers, rng):
    nodes = [node for route in routes for node in route]
    for node in nodes:
        demand = rng.randint(4, 9)
        demands[node] = demand if demands[node] != demand else demand + 1
    # Round 12.5 to 13 for the 250-stop series.
    for node in rng.sample(nodes, (customers + 10) // 20):
        points[node] = move_point(points[node], rng)


def replace_stops(points, demands, routes, customers, rng):
    for replacement, slot in enumerate(rng.sample(range(customers), customers // 10)):
        route, offset = divmod(slot, 10)
        retired = routes[route][offset]
        node = 1009 + 3 * (customers + replacement)
        points[node] = move_point(points.pop(retired), rng)
        demands.pop(retired)
        demands[node] = rng.randint(4, 9)
        routes[route][offset] = node


def overload_pairs(demands, routes):
    for route in routes:
        for node in route:
            demands[node] = 9
    # The last route in the 250-stop series has no partner and stays at load 90.
    for first, second in zip(routes[::2], routes[1::2]):
        for node in first[:2]:
            demands[node] = 18
        for node in second[:2]:
            demands[node] = 1
        first[0], second[0] = second[0], first[0]


def make_series(root, customers, seed, phase):
    series = f"recurring-{customers}-{seed}"
    k = customers // 10
    first_day = date(2026, 1, 1)
    rng = random.Random(seed)
    depot, points, demands, routes = initial_stops(customers, rng)
    previous = None
    cases, history = [], []
    for offset, stratum in enumerate(RECURRENCE_STRATA):
        day = first_day + timedelta(days=offset)
        name = f"{series}-day-{offset}"
        instance = f"instances/{name}.vrp"
        witness = f"history/{name}.routes"
        if offset == 1:
            change_demands_and_points(points, demands, routes, customers, rng)
        elif offset == 2:
            replace_stops(points, demands, routes, customers, rng)
        elif offset == 3:
            overload_pairs(demands, routes)
        (root / instance).write_text(operational.vroom_text(name, depot, points, demands, 100))
        problem = load(root / instance, k, True)
        internal = problem.internal(routes)
        if offset == 0:
            internal = [operational.historical_order(problem, route) for route in internal]
            routes = [[problem.ids[node] for node in route] for route in internal]
        (root / witness).write_text(problem.route_text(internal, problem.check(internal)))
        plan = {
            "case_id": name, "series": series, "date": str(day), "available_at": f"{day}T16:00:00Z",
            "instance": instance, "instance_sha256": digest(root / instance), "fleet": "exact", "k": k,
            "rounding": True, "routes": witness, "sha256": digest(root / witness),
        }
        if previous:
            cutoff = f"{day}T08:00:00Z"
            row = dict(plan, stratum=stratum, fleet_policy="exactly", fleet=k, capacity=100,
                       customers=customers, demand=sum(demands.values()), input_as_of=cutoff,
                       dispatch_cutoff=cutoff, witness=witness, witness_sha256=plan["sha256"], proof=None,
                       previous=previous["routes"], previous_sha256=previous["sha256"],
                       previous_case_id=previous["case_id"], previous_available_at=previous["available_at"])
            cases.extend(starts(row, "larger-recurring", phase, series_seed=seed, day_offset=offset))
        previous = plan
        history.append(plan)
    return cases, history


def dimensions(cases, seeds):
    return {
        "cases": len(cases),
        "trials_per_arm": len(seeds) * sum(len(case["deadlines_ms"]) for case in cases),
        "scheduled_ms_per_arm": len(seeds) * sum(sum(case["deadlines_ms"]) for case in cases),
    }


def build(output, checker=None):
    output.mkdir(parents=True, exist_ok=False)
    selected = public_lists()
    index = {}
    for phase, seeds in SEEDS.items():
        root = output / phase
        (root / "instances").mkdir(parents=True)
        (root / "history").mkdir()
        cases, history = [], []
        sources = {str(path.relative_to(ROOT)): digest(path) for path in
                   (Path(__file__).resolve(), OPERATIONAL / "workload.py", OPERATIONAL / "problem.py")}
        if phase in selected:
            cases.extend(import_public(root, selected[phase], phase))
            sources[str(PUBLIC.relative_to(ROOT))] = digest(PUBLIC)
        partitions = {"development": "train", "selection": "selection", "qualification": "held-out"}
        if partition := partitions.get(phase):
            rows, plans = import_synthetic(root, partition, phase)
            cases.extend(rows)
            history.extend(plans)
            source = ARCHIVED / partition / "manifest.json"
            sources[str(source.relative_to(ROOT))] = digest(source)
        if phase in ("generator-check", "qualification"):
            sizes = SIZES if phase == "generator-check" else tuple(size for size in SIZES for _ in range(2))
            first_seed = 51001 if phase == "generator-check" else 53001
            for seed, size in enumerate(sizes, first_seed):
                rows, plans = make_series(root, size, seed, phase)
                cases.extend(rows)
                history.extend(plans)
        summary = dimensions(cases, seeds)
        manifest = root / "manifest.json"
        write_json(manifest, dict(schema=1, phase=phase, seeds=seeds, cases=cases, history=history,
                                  sources=sources, summary=summary))
        audit(manifest, checker)
        index[phase] = dict(summary, manifest=f"{phase}/manifest.json", sha256=digest(manifest))
    write_json(output / "workload-index.json", dict(schema=1, phases=index))
    return index


def instant(timestamp):
    value = datetime.fromisoformat(timestamp)
    require(value.utcoffset() is not None, f"timestamp lacks timezone: {timestamp}")
    return value


def route_loads(problem, external):
    return [sum(problem.demands[node] for node in route) for route in problem.internal(external)]


def coordinates(path):
    lines = path.read_text().split("NODE_COORD_SECTION\n", 1)[1].split("DEMAND_SECTION", 1)[0]
    return {int(node): (int(x), int(y)) for node, x, y in map(str.split, lines.splitlines())}


def audit_series(case, problem, previous, old_problem, routes, previous_routes, model, old_model):
    name = case["id"]
    customers = case["customers"]
    require(problem.exact and problem.capacity == 100 and case["k"] * 10 == customers
            and all(len(route) == 10 for route in routes), f"bad planted fleet for {name}")
    require(previous["case_id"] == f"{case['series']}-day-{case['day_offset'] - 1}",
            f"larger series skips a source day for {name}")
    before = coordinates(old_model)
    after = coordinates(model)
    old_demand = dict(zip(old_problem.ids, old_problem.demands))
    new_demand = dict(zip(problem.ids, problem.demands))
    same_nodes = old_demand.keys() == new_demand.keys()
    if case["day_offset"] == 1:
        require(same_nodes and routes == previous_routes and old_demand != new_demand
                and all(4 <= old_demand[node] <= 9 and 4 <= new_demand[node] <= 10 for node in problem.ids[1:])
                and before[problem.depot] == after[problem.depot]
                and sum(before[node] != after[node] for node in before) == (customers + 10) // 20,
                f"bad quantity or coordinate changes for {name}")
        require(problem.check(problem.internal(previous_routes)) >= 0, f"invalid previous membership for {name}")
    elif case["day_offset"] == 2:
        introduced = new_demand.keys() - old_demand.keys()
        retired = old_demand.keys() - new_demand.keys()
        changes = [(old, new) for old_route, route in zip(previous_routes, routes, strict=True)
                   for old, new in zip(old_route, route, strict=True) if old != new]
        require(len(introduced) == len(retired) == customers // 10
                and {old for old, _ in changes} == retired and {new for _, new in changes} == introduced
                and all(4 <= new_demand[node] <= 10 for node in introduced)
                and all(before[node] == after[node] and old_demand[node] == new_demand[node]
                        for node in after.keys() & before.keys()), f"bad customer replacements for {name}")
    else:
        prior_loads = route_loads(problem, previous_routes)
        expected = [108, 74] * (case["k"] // 2) + [90] * (case["k"] % 2)
        require(same_nodes and before == after and prior_loads == expected
                and route_loads(problem, routes) == [91] * (case["k"] // 2 * 2) + [90] * (case["k"] % 2),
                f"bad capacity-repair loads for {name}")
        for first in range(0, len(routes) - 1, 2):
            second = first + 1
            old_a, old_b = map(set, previous_routes[first:first + 2])
            new_a, new_b = map(set, routes[first:first + 2])
            require(sorted(new_demand[node] for node in old_a) == [9] * 8 + [18] * 2
                    and sorted(new_demand[node] for node in old_b) == [1] * 2 + [9] * 8
                    and old_a | old_b == new_a | new_b and len(old_a & new_b) == len(old_b & new_a) == 1,
                    f"bad capacity-repair exchange for {name}")
        try:
            problem.check(problem.internal(previous_routes))
        except ValueError as error:
            require(str(error) == "vehicle capacity exceeded", f"wrong prior-route failure for {name}: {error}")
        else:
            raise ValueError(f"previous route unexpectedly feasible for {name}")


def audit_proof(case, problem):
    proof = case["proof"]
    heavy = [demand for demand in problem.demands[1:] if demand * 2 > problem.capacity]
    require(proof["kind"] == "more_than_half_capacity"
            and len(heavy) == proof["required_vehicles"] > problem.vehicles == proof["available_vehicles"]
            and all(demand == proof["per_stop_demand"] for demand in heavy)
            and sum(problem.demands) <= problem.vehicles * problem.capacity,
            f"incorrect packing proof for {case['id']}")


def audit(manifest_path, checker=None):
    data = json.loads(manifest_path.read_text())
    root = manifest_path.parent
    phase = data["phase"]
    require(data["schema"] == 1 and data["seeds"] == list(SEEDS[phase]), "invalid workload schema or seeds")
    summary = dimensions(data["cases"], data["seeds"])
    require(summary == data["summary"]
            and (summary["trials_per_arm"], summary["scheduled_ms_per_arm"]) == TOTALS[phase],
            f"incorrect planned trial count or deadlines for {phase}")

    @lru_cache(maxsize=3)
    def model(instance, sha256, k, fleet):
        path = checked_path(root, instance, sha256)
        return path, load(path, k, fleet == "exact")

    history, historic_routes = {}, {}
    for plan in data["history"]:
        name = plan["case_id"]
        require(name not in history and plan["rounding"] and plan["fleet"] in ("exact", "at-most")
                and instant(plan["available_at"]).date() == date.fromisoformat(plan["date"]),
                f"duplicate or invalid history row for {name}")
        instance, problem = model(plan["instance"], plan["instance_sha256"], plan["k"], plan["fleet"])
        routes_path = checked_path(root, plan["routes"], plan["sha256"])
        routes, cost = route_file(routes_path)
        independent_cost = problem.check(problem.internal(routes))
        require(independent_cost == cost, f"incorrect checked history cost for {name}")
        if checker:
            flag = "--exact-routes" if problem.exact else "--max-routes"
            result = subprocess.run([str(checker), "check", str(instance), str(routes_path), flag, str(plan["k"])],
                                    capture_output=True, text=True, timeout=30)
            require(result.returncode == 0 and result.stdout.strip() == f"verified cost={cost} vehicles={len(routes)}",
                    f"native checker disagreed for {name}: {result.stdout.strip()} {result.stderr.strip()}")
        history[name] = plan
        historic_routes[name] = routes

    case_ids = set()
    recurring = defaultdict(dict)
    for case in data["cases"]:
        name = case["id"]
        require(name not in case_ids and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", name),
                f"duplicate or invalid case ID {name}")
        case_ids.add(name)
        require(case["deadlines_ms"] == list(SCHEDULE[phase][case["group"]]) and case["rounding"]
                and case["fleet"] in ("exact", "at-most"), f"invalid schedule, rounding or fleet for {name}")
        instance, problem = model(case["instance"], case["instance_sha256"], case["k"], case["fleet"])
        require((case["customers"], case["capacity"], case["demand"]) ==
                (len(problem.ids) - 1, problem.capacity, sum(problem.demands)),
                f"incorrect model metadata for {name}")
        if case["group"].startswith("public-x"):
            hint = re.fullmatch(r"X-n\d+-k(\d+)", case["day_id"])
            sensitivity = case["group"] == "public-x-k-plus-one"
            require(hint and case["fleet"] == "at-most" and case["k"] == int(hint[1]) + int(sensitivity)
                    and case["start"] == "cold" and case["previous"] is None and case["previous_sha256"] is None
                    and case["stratum"] == public_band(case["customers"]), f"invalid public case {name}")
            continue
        require(case["start"] in ("warm", "cold") and case["start"] not in recurring[case["day_id"]],
                f"duplicate or invalid start mode for {name}")
        recurring[case["day_id"]][case["start"]] = case
        cutoff = instant(case["dispatch_cutoff"])
        today = date.fromisoformat(case["date"])
        require(instant(case["input_as_of"]) <= cutoff and today == cutoff.date(),
                f"model arrives after cutoff or has the wrong date for {name}")
        if case["witness"]:
            current = history[case["day_id"]]
            require(current["routes"] == case["witness"] and current["sha256"] == case["witness_sha256"]
                    and current["instance"] == case["instance"] and current["instance_sha256"] == case["instance_sha256"]
                    and current["fleet"] == case["fleet"] and current["k"] == case["k"]
                    and current["series"] == case["series"] and current["date"] == case["date"]
                    and instant(current["available_at"]) > cutoff and case["proof"] is None,
                    f"invalid current witness provenance for {name}")
        else:
            audit_proof(case, problem)
        prior_fields = ("previous", "previous_sha256", "previous_case_id", "previous_available_at")
        if case["start"] == "cold":
            require(all(case[field] is None for field in prior_fields), f"cold case exposes history: {name}")
            continue
        previous = history[case["previous_case_id"]]
        require(previous["routes"] == case["previous"] and previous["sha256"] == case["previous_sha256"]
                and previous["available_at"] == case["previous_available_at"] and previous["series"] == case["series"]
                and date.fromisoformat(previous["date"]) == today - timedelta(days=1)
                and instant(previous["available_at"]) <= cutoff and previous["routes"] != case["witness"],
                f"previous-day leakage or provenance mismatch for {name}")
        if case["group"] == "larger-recurring":
            old_instance, old_problem = model(previous["instance"], previous["instance_sha256"],
                                              previous["k"], previous["fleet"])
            audit_series(case, problem, previous, old_problem, historic_routes[case["day_id"]],
                         historic_routes[previous["case_id"]], instance, old_instance)
    for day, pair in recurring.items():
        require(pair.keys() == {"cold", "warm"}, f"missing start pair for {day}")
        cold, warm = pair["cold"], pair["warm"]
        require(all(cold[key] == warm[key] for key in cold
                    if key not in {"id", "start", *prior_fields}), f"start pair uses different data for {day}")
    return dict(summary, history=len(history))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for action, label in (("build", "output"), ("audit", "manifest")):
        command = commands.add_parser(action)
        command.add_argument(label, type=Path)
        command.add_argument("--checker", type=Path, help="also check history with this CLI executable")
    args = parser.parse_args()
    checker = args.checker.resolve(strict=True) if args.checker else None
    if args.command == "build":
        result = build(args.output, checker)
    else:
        result = audit(args.manifest, checker)
    print(json.dumps(result, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
