#!/usr/bin/env python3
"""Write and independently check workloads for the packing comparison."""

import argparse
from collections import Counter, defaultdict
import csv
from dataclasses import replace
from datetime import date, datetime, timedelta
from hashlib import sha256
import itertools
import json
from pathlib import Path
import random
import re
import shutil
import sys

HERE = Path(__file__).resolve().parent
PROJECT = HERE.parents[1]
PUBLIC = HERE.parent / "public"
OPERATIONAL = HERE.parent / "operational"
sys.path.insert(1, str(OPERATIONAL))
from problem import load, route_file

DEVELOPMENT = ("X-n101-k25", "X-n469-k138", "X-n586-k159", "X-n819-k171")
TIMING = ("X-n573-k30",)
SIZES = ((100, 25), (250, 50), (500, 75))
GEOMETRIES = ("dispersed", "clustered")
BANDS = {"near-full": (0, 10), "tight": (50, 200), "loose": (1500, 2500)}
HISTORY_TYPES = ("unchanged", "demand-change", "customer-replacement")
GROUPS = {"tight", "loose", "impossible", "public", "timing"}
MODES = ("development", "qualification", "timing", "archived-timing")


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def rng_for(seed, label):
    return random.Random(int.from_bytes(sha256(f"packing-v1:{seed}:{label}".encode()).digest(), "big"))


def slack_bounds(total, band):
    low, high = BANDS[band]
    return (total * low + 9999) // 10000, total * high // 10000


def points_for(rng, count, geometry):
    if geometry == "dispersed":
        return [(rng.randrange(1001), rng.randrange(1001)) for _ in range(count)]
    centers = [(rng.randrange(80, 921), rng.randrange(80, 921)) for _ in range(5)]
    points = []
    for _ in range(count):
        x, y = rng.choice(centers)
        points.append((x + rng.randint(-60, 60), y + rng.randint(-60, 60)))
    return points


def model_text(day, points, demands, capacity, rng):
    point_order = list(points)
    demand_order = list(demands)
    rng.shuffle(point_order)
    rng.shuffle(demand_order)
    rows = [f"NAME : {day}", "TYPE : CVRP", f"DIMENSION : {len(points)}",
            "EDGE_WEIGHT_TYPE : EUC_2D", f"CAPACITY : {capacity}", "NODE_COORD_SECTION"]
    rows.extend(f"{node} {points[node][0]} {points[node][1]}" for node in point_order)
    rows.append("DEMAND_SECTION")
    rows.extend(f"{node} {demands[node]}" for node in demand_order)
    rows.extend(("DEPOT_SECTION", "1", "-1", "EOF"))
    return "\n".join(rows) + "\n"


def customer_data(seed, day, geometry, demand_groups):
    count = sum(map(len, demand_groups))
    ids = rng_for(seed, day + "/ids").sample(range(2, 10 * count + 2), count)
    id_iter = iter(ids)
    routes = [[next(id_iter) for _ in group] for group in demand_groups]
    demands = {1: 0}
    for route, group in zip(routes, demand_groups):
        demands.update(zip(route, group))
    points = {1: (500, 500)}
    points.update(zip(ids, points_for(rng_for(seed, day + "/geometry"), count, geometry)))
    return points, demands, routes


def split_load(rng, load, count, style):
    # A lower bound near half the mean restrains variation for balanced compositions.
    minimum = max(1, load // (2 * count)) if style == "balanced" else 1
    reduced = load - (minimum - 1) * count
    cuts = [0, *sorted(rng.sample(range(1, reduced), count - 1)), reduced]
    return [b - a + minimum - 1 for a, b in zip(cuts, cuts[1:])]


def packed_demands(rng, customers, k, capacity, slack, style, recurring):
    loads = [capacity] * k
    eligible = list(range(k))
    for _ in range(slack):
        route = rng.choice(eligible)
        loads[route] -= 1
        if loads[route] == 1:
            eligible.remove(route)
    counts = [1] * k
    if recurring:
        # Keep a shared demand in two routes so the historical assignment can differ.
        counts[:2] = [2, 2]
    eligible = [index for index in range(k) if counts[index] < loads[index]]
    for _ in range(customers - sum(counts)):
        route = rng.choice(eligible)
        counts[route] += 1
        if counts[route] == loads[route]:
            eligible.remove(route)
    if not recurring:
        return [split_load(rng, total, count, style) for total, count in zip(loads, counts)]
    common = rng.randint(1, min(loads[0] // counts[0], loads[1] // counts[1]))
    groups = [[common, *split_load(rng, total - common, count - 1, style)]
              for total, count in zip(loads[:2], counts[:2])]
    groups.extend(split_load(rng, total, count, style) for total, count in zip(loads[2:], counts[2:]))
    return groups


def route_evidence(root, model, path, k, external):
    problem = load(root / model, k, True)
    routes = problem.internal(external)
    cost = problem.check(routes)
    (root / path).write_text(problem.route_text(routes, cost), encoding="utf-8")
    return {"path": path, "sha256": digest(root / path), "cost": cost}


def previous_day(root, seed, day, service_date, k, capacity, model, kind, points, demands, routes):
    prev_model = f"history/{day}-prior.vrp"
    prev_routes = [route.copy() for route in routes]
    prev_routes[0][0], prev_routes[1][0] = prev_routes[1][0], prev_routes[0][0]
    rng = rng_for(seed, day + "/prior")
    if kind == "unchanged":
        shutil.copyfile(root / model, root / prev_model)
    else:
        prev_demands = demands.copy()
        prev_points = points.copy()
        if kind == "demand-change":
            # Redistribute quantity on the source day while preserving source-route loads.
            donors = [(route, node) for route in prev_routes if len(route) > 1
                      for node in route if prev_demands[node] > 1]
            route, donor = rng.choice(donors)
            recipient = rng.choice([node for node in route if node != donor])
            units = rng.randint(1, min(5, prev_demands[donor] - 1))
            prev_demands[donor] -= units
            prev_demands[recipient] += units
        else:
            first_new = max(points) + 1
            selections = rng.sample(range(k), max(1, k // 5))
            for index, route_index in enumerate(selections):
                route = prev_routes[route_index]
                position = rng.randrange(len(route))
                departed = route[position]
                replacement = first_new + index
                x, y = prev_points.pop(departed)
                prev_points[replacement] = (x + rng.randint(-15, 15), y + rng.randint(-15, 15))
                prev_demands[replacement] = prev_demands.pop(departed)
                route[position] = replacement
        content = model_text(day + "-prior", prev_points, prev_demands, capacity, rng)
        (root / prev_model).write_text(content, encoding="utf-8")
    for route in prev_routes:
        rng.shuffle(route)
    evidence = route_evidence(root, prev_model, f"history/{day}-prior.routes", k, prev_routes)
    yesterday = service_date - timedelta(days=1)
    return {
        "history_kind": kind, "previous": evidence["path"], "previous_sha256": evidence["sha256"],
        "previous_date": str(yesterday), "previous_available_at": f"{yesterday}T16:00:00+00:00",
        "previous_model": prev_model, "previous_model_sha256": digest(root / prev_model),
    }


def profile(day, group, k, model, model_hash, *, exact=False, prior=None, **metadata):
    start = "warm" if prior else "cold"
    policy = "exact" if exact else "at-most"
    return {"id": f"{day}-{start}-{policy}", "day": day, "group": group, "k": k, "model": model,
            "sha256": model_hash, "exact": exact, "start": start, "previous": None,
            "previous_sha256": None, **metadata, **(prior or {})}


def feasible_profiles(root, seed, day, customers, k, geometry, band, capacity, style, service_date, history=None):
    rng = rng_for(seed, day + "/demand")
    slack = rng.randint(*slack_bounds(k * capacity, band))
    groups = packed_demands(rng, customers, k, capacity, slack, style, history is not None)
    points, demands, routes = customer_data(seed, day, geometry, groups)
    model = f"instances/{day}.vrp"
    content = model_text(day, points, demands, capacity, rng_for(seed, day + "/order"))
    (root / model).write_text(content, encoding="utf-8")
    prior = None
    if history is not None:
        prior = previous_day(root, seed, day, service_date, k, capacity, model, history, points, demands, routes)
    order = rng_for(seed, day + "/witness")
    for route in routes:
        order.shuffle(route)
    order.shuffle(routes)
    evidence = route_evidence(root, model, f"witnesses/{day}.routes", k, routes)
    model_hash = digest(root / model)
    group = "loose" if band == "loose" else "tight"
    return [profile(day, group, k, model, model_hash, exact=exact, prior=previous,
                    customers=customers, capacity=capacity, geometry=geometry, slack_band=band,
                    slack=slack, composition=style, witness=evidence["path"], witness_sha256=evidence["sha256"],
                    witness_cost=evidence["cost"], date=str(service_date), timezone="UTC",
                    input_as_of=f"{service_date}T08:00:00+00:00",
                    dispatch_cutoff=f"{service_date}T08:00:00+00:00")
            for previous in ([None, prior] if prior else [None]) for exact in (False, True)]


def impossible_profiles(root, seed):
    designs = [
        ("oversized", 3, 10, [11, 1, 1]),
        ("aggregate", 3, 10, [8, 8, 8, 7]),
        ("heavy-items-1", 2, 10, [6, 6, 6]),
        ("heavy-items-2", 5, 19, [10, 11, 10, 11, 10, 11, 1, 1, 1]),
    ]
    for index, (name, k, capacity, demands) in enumerate(designs):
        day = f"impossible-{name}"
        geometry = "dispersed"
        points, quantities, _ = customer_data(seed, day, geometry, [demands])
        model = f"instances/{day}.vrp"
        content = model_text(day, points, quantities, capacity, rng_for(seed, day + "/order"))
        (root / model).write_text(content, encoding="utf-8")
        model_hash = digest(root / model)
        service_date = date(2027, 1, 28) + timedelta(days=index)
        proof = name if index < 2 else "heavy-items"
        for exact in (False, True):
            yield profile(day, "impossible", k, model, model_hash, exact=exact, proof=proof,
                          customers=len(demands), capacity=capacity, geometry=geometry,
                          date=str(service_date), timezone="UTC", input_as_of=f"{service_date}T08:00:00+00:00",
                          dispatch_cutoff=f"{service_date}T08:00:00+00:00")


def qualification_profiles(root, seed, *, sizes=SIZES):
    # Each tight cell gets two draws per capacity and two per composition.
    cells = itertools.product(sizes, GEOMETRIES, ("near-full", "tight"))
    for cell, ((customers, k), geometry, band) in enumerate(cells):
        group = f"tight-n{customers}-{geometry}-{band}"
        warm_draw = rng_for(seed, group + "/history-draw").randrange(4)
        for draw, (capacity, style) in enumerate(itertools.product((206, 1000), ("skewed", "balanced"))):
            day = f"{group}-{draw + 1}"
            service_date = date(2027, 1, 2) + timedelta(days=(cell * 4 + draw) % 26)
            kind = HISTORY_TYPES[cell % len(HISTORY_TYPES)] if draw == warm_draw else None
            yield from feasible_profiles(root, seed, day, customers, k, geometry, band, capacity, style,
                                         service_date, kind)
    for size, (customers, k) in enumerate(sizes):
        for geography, geometry in enumerate(GEOMETRIES):
            for draw in range(2):
                day = f"loose-n{customers}-{geometry}-{draw + 1}"
                capacity = (206, 1000)[(size + geography + draw) % 2]
                style = ("skewed", "balanced")[(geography + draw) % 2]
                service_date = date(2027, 1, 2) + timedelta(days=size * 4 + geography * 2 + draw)
                yield from feasible_profiles(root, seed, day, customers, k, geometry, "loose", capacity,
                                             style, service_date)
    yield from impossible_profiles(root, seed)


def checked_file(root, relative, expected):
    path = Path(relative)
    if path.is_absolute() or ".." in path.parts or not (root / path).resolve().is_relative_to(root.resolve()):
        raise ValueError(f"workload file escapes its directory: {relative}")
    target = root / path
    if digest(target) != expected:
        raise ValueError(f"workload hash mismatch: {target}")
    return target


def public_profiles(root, names, group):
    with (PUBLIC / "manifest.csv").open(newline="", encoding="utf-8") as manifest:
        rows = {row["instance"]: row for row in csv.DictReader(manifest)}
    for name in names:
        row = rows[name]
        path = checked_file(PUBLIC, row["file"], row["sha256"])
        model = f"instances/{path.name}"
        shutil.copyfile(path, root / model)
        k = int(re.fullmatch(r"X-n\d+-k(\d+)", name)[1])
        yield profile(name, group, k, model, row["sha256"], customers=int(row["customers"]),
                      capacity=int(row["capacity"]), reference_cost=int(row["bks"]))


def archived_recurring_profiles(root):
    source = PROJECT / "evidence/operational/inputs/train"
    manifest = json.loads((source / "manifest.json").read_text(encoding="utf-8"))
    histories = {row["case_id"]: row for row in manifest["history"]}
    selected = {"grid-A-01-2025-01-08", "grid-A-01-2025-01-09",
                "grid-A-02-2025-01-08", "grid-A-02-2025-01-09"}
    for current in manifest["days"]:
        day = current["case_id"]
        if day not in selected:
            continue
        prev = histories[current["previous_case_id"]]
        if (prev["fleet"] != current["fleet"] or prev["fleet_policy"] != current["fleet_policy"]
                or prev["sha256"] != current["previous_sha256"] or prev["routes"] != current["previous"]
                or prev["available_at"] != current["previous_available_at"]):
            raise ValueError(f"archived source day does not match {day}")
        model = f"instances/{day}.vrp"
        previous_model = f"history/{day}-prior.vrp"
        previous_routes = f"history/{day}-prior.routes"
        copies = [(current["instance"], current["instance_sha256"], model),
                  (prev["instance"], prev["instance_sha256"], previous_model),
                  (prev["routes"], prev["sha256"], previous_routes)]
        for relative, expected, destination in copies:
            shutil.copyfile(checked_file(source, relative, expected), root / destination)
        prior = {"history_kind": "unchanged" if current["stratum"] == "unchanged" else "perturbed",
                 "previous": previous_routes, "previous_sha256": prev["sha256"], "previous_date": prev["date"],
                 "previous_available_at": prev["available_at"], "previous_model": previous_model,
                 "previous_model_sha256": prev["instance_sha256"]}
        for start in (None, prior):
            yield profile(day, "loose", current["fleet"], model, current["instance_sha256"], prior=start,
                          exact=current["fleet_policy"] == "exactly", date=current["date"],
                          customers=current["customers"], capacity=current["capacity"],
                          input_as_of=current["input_as_of"], dispatch_cutoff=current["dispatch_cutoff"],
                          timezone="UTC", source_partition="train")


def archived_timing_profiles(root, archive):
    expected = {"1177": ("recurring-250-53003-day-3", "cold"),
                "1279": ("recurring-250-53003-day-2", "warm")}
    with (archive / "trials.csv").open(newline="", encoding="utf-8") as stream:
        trials = [row for row in csv.DictReader(stream) if row["i"] in expected]
    with (archive / "instances.csv").open(newline="", encoding="utf-8") as stream:
        instances = {row["case"]: row for row in csv.DictReader(stream)}
    if Counter(row["i"] for row in trials) != Counter(expected.keys()):
        raise ValueError("archive must contain one record each for trials 1177 and 1279")
    for trial in trials:
        number = trial["i"]
        day, start = expected[number]
        row = instances[day]
        if ((trial["case"], trial["start"]) != (day, start) or trial["solver"] != "vrp"
                or trial["exact"] != "True" or row["exact"] != "True" or trial["k"] != row["fleet"]
                or trial["customers"] != row["customers"] or trial["t"] != "8"
                or trial["seed"] != "31002" or trial["ms"] != "1000"):
            raise ValueError(f"archive trial differs from the recorded diagnostic: {number}")
        path = checked_file(archive, Path(row["instance"]).relative_to("compare"), row["sha256"])
        model = f"instances/{path.name}"
        shutil.copyfile(path, root / model)
        prior = None
        if start == "warm":
            previous = Path(row["previous"]).relative_to("compare")
            source_day = previous.stem
            source = instances[source_day]
            if (source_day != "recurring-250-53003-day-1" or source["fleet"] != row["fleet"]
                    or source["exact"] != "True"):
                raise ValueError(f"archive prior does not match the source dispatch: {number}")
            source_model = Path(source["instance"]).relative_to("compare")
            checked_model = checked_file(archive, source_model, source["sha256"])
            checked_prior = checked_file(archive, previous, row["previous_sha256"])
            prior = {"previous": f"history/{previous.name}", "previous_sha256": row["previous_sha256"],
                     "previous_model": f"history/{source_model.name}", "previous_model_sha256": source["sha256"],
                     "history_kind": "customer-replacement", "previous_day": source_day}
            shutil.copyfile(checked_model, root / prior["previous_model"])
            shutil.copyfile(checked_prior, root / prior["previous"])
        yield profile(day, "timing", int(row["fleet"]), model, row["sha256"], exact=True, prior=prior,
                      customers=int(row["customers"]), capacity=int(row["capacity"]),
                      archive_trial=int(number), archive_cost=int(trial["cost"]),
                      archive_seed=int(trial["seed"]), archive_deadline_ms=int(trial["ms"]),
                      archive_threads=int(trial["t"]))


def checked_routes(root, relative, expected, problem):
    path = checked_file(root, relative, expected)
    external, claimed = route_file(path)
    internal = problem.internal(external)
    if problem.check(internal) != claimed:
        raise ValueError(f"claimed route cost does not match {path}")
    return external, claimed


def audit_proof(kind, problem):
    demands = problem.demands[1:]
    capacity = problem.capacity
    fleet = problem.vehicles
    oversized = max(demands, default=0) > capacity
    overloaded = sum(demands) > fleet * capacity
    heavy = sum(2 * demand > capacity for demand in demands)
    valid = {
        "oversized": oversized and not overloaded,
        "aggregate": overloaded and not oversized,
        "heavy-items": not overloaded and not oversized and heavy == fleet + 1,
    }
    if len(demands) < fleet or not valid.get(kind):
        raise ValueError(f"incorrect {kind} impossibility certificate")


def audit_history(root, row, problem, witness):
    if row.get("archive_trial"):
        series, _, day = row["day"].rpartition("-day-")
        if row["previous_day"] != f"{series}-day-{int(day) - 1}":
            raise ValueError(f"invalid archived prior day for {row['id']}")
    else:
        cutoff = datetime.fromisoformat(row["dispatch_cutoff"])
        available = datetime.fromisoformat(row["previous_available_at"])
        today = date.fromisoformat(row["date"])
        prior_date = date.fromisoformat(row["previous_date"])
        if not (available.utcoffset() is not None and prior_date + timedelta(days=1) == today
                and available.date() == prior_date and available <= cutoff):
            raise ValueError(f"invalid previous-day timing for {row['id']}")
    prior = load(checked_file(root, row["previous_model"], row["previous_model_sha256"]),
                 row["k"], row["exact"])
    if prior.depot != problem.depot or prior.capacity != problem.capacity:
        raise ValueError(f"prior day changed depot or vehicle capacity for {row['id']}")
    routes, _ = checked_routes(root, row["previous"], row["previous_sha256"], prior)
    if witness is not None:
        if (row["previous"] == row["witness"]
                or {frozenset(route) for route in routes} == {frozenset(route) for route in witness}):
            raise ValueError(f"prior routes duplicate the hidden witness for {row['id']}")
    kind = row["history_kind"]
    unchanged = row["previous_model_sha256"] == row["sha256"]
    same_customers = problem.ids == prior.ids
    if kind == "unchanged" and not unchanged:
        raise ValueError(f"unchanged day differs from prior instance for {row['id']}")
    if kind == "demand-change" and (not same_customers or problem.demands == prior.demands
                                    or problem.matrix != prior.matrix):
        raise ValueError(f"demand-change day does not preserve IDs and change quantities for {row['id']}")
    if kind == "customer-replacement" and (same_customers or len(problem.ids) != len(prior.ids)):
        raise ValueError(f"replacement day does not replace customers for {row['id']}")
    if kind == "perturbed" and unchanged:
        raise ValueError(f"perturbed prior instance is unchanged for {row['id']}")


def audit_cases(root, rows):
    ids = set()
    by_day = defaultdict(list)
    for row in rows:
        ident = row["id"]
        if not re.fullmatch(r"[A-Za-z0-9_-]+", ident) or ident in ids:
            raise ValueError(f"invalid or duplicate profile ID: {ident}")
        if (row["group"] not in GROUPS or row["start"] not in ("cold", "warm")
                or type(row["exact"]) is not bool or type(row["k"]) is not int or row["k"] <= 0
                or Path(row["model"]).suffix != ".vrp"):
            raise ValueError(f"invalid dispatch profile: {ident}")
        if bool(row["previous"]) != (row["start"] == "warm"):
            raise ValueError(f"previous-plan availability does not match start for {ident}")
        if row.get("date"):
            cutoff = datetime.fromisoformat(row["dispatch_cutoff"])
            latest_input = datetime.fromisoformat(row["input_as_of"])
            if not (cutoff.utcoffset() is not None and latest_input.utcoffset() is not None
                    and cutoff.date() == date.fromisoformat(row["date"]) and latest_input <= cutoff):
                raise ValueError(f"invalid dispatch timing for {ident}")
        ids.add(ident)
        by_day[row["day"]].append(row)
    for day, profiles in by_day.items():
        first = profiles[0]
        path = checked_file(root, first["model"], first["sha256"])
        problem = load(path, first["k"], False)
        matched = set()
        for row in profiles:
            common = ("group", "model", "sha256", "k", "capacity", "customers",
                      "witness", "witness_sha256", "witness_cost", "proof",
                      "slack", "slack_band", "composition", "geometry", "date")
            key = (row["start"], row["exact"])
            if any(row.get(field) != first.get(field) for field in common) or key in matched:
                raise ValueError(f"inconsistent profiles for day {day}")
            matched.add(key)
            if row.get("capacity") != problem.capacity or row.get("customers") != len(problem.ids) - 1:
                raise ValueError(f"instance metadata does not match {path}")
            model = replace(problem, exact=row["exact"])
            witness = None
            if row["group"] == "impossible":
                audit_proof(row["proof"], model)
            if row.get("slack_band"):
                total = model.vehicles * model.capacity
                slack = total - sum(model.demands)
                low, high = slack_bounds(total, row["slack_band"])
                if slack != row["slack"] or not low <= slack <= high or min(model.demands[1:]) <= 0:
                    raise ValueError(f"invalid slack or demand composition for {row['id']}")
                witness, cost = checked_routes(root, row["witness"], row["witness_sha256"], model)
                if cost != row["witness_cost"]:
                    raise ValueError(f"witness objective does not match for {row['id']}")
            if row["previous"]:
                audit_history(root, row, model, witness)


def audit_qualification(rows, *, sizes=SIZES):
    by_day = defaultdict(list)
    for row in rows:
        by_day[row["day"]].append(row)
    tight_cells, loose_cells = defaultdict(list), defaultdict(list)
    histories = Counter()
    proofs = Counter()
    fleet_for = dict(sizes)
    for day, profiles in by_day.items():
        first = profiles[0]
        cold = [row for row in profiles if row["start"] == "cold"]
        warm = [row for row in profiles if row["start"] == "warm"]
        if sorted(row["exact"] for row in cold) != [False, True]:
            raise ValueError(f"both cold fleet policies are required for {day}")
        if warm:
            if sorted(row["exact"] for row in warm) != [False, True] or first["group"] != "tight":
                raise ValueError(f"warm profiles must come from tight days under both policies: {day}")
            for field in ("history_kind", "previous", "previous_sha256", "previous_model",
                          "previous_model_sha256"):
                if warm[0][field] != warm[1][field]:
                    raise ValueError(f"warm fleet policies have different source inputs for {day}")
            if warm[0]["history_kind"] not in HISTORY_TYPES:
                raise ValueError(f"unknown warm history kind for {day}")
            histories[warm[0]["history_kind"]] += 1
        group = first["group"]
        if group == "impossible":
            proofs[first["proof"]] += 1
            continue
        customers = first["customers"]
        geometry = first["geometry"]
        band = first["slack_band"]
        if fleet_for.get(customers) != first["k"] or geometry not in GEOMETRIES:
            raise ValueError(f"unexpected size, fleet or geometry for {day}")
        design = (first["capacity"], first["composition"])
        if group == "tight" and band in ("near-full", "tight"):
            tight_cells[customers, geometry, band].append((design, bool(warm)))
        elif group == "loose" and band == "loose":
            loose_cells[customers, geometry].append(design)
        else:
            raise ValueError(f"unexpected qualification group or slack band for {day}")
    tight_design = set(itertools.product((206, 1000), ("balanced", "skewed")))
    for customers, geometry, band in itertools.product(fleet_for, GEOMETRIES, ("near-full", "tight")):
        cell = tight_cells[customers, geometry, band]
        if len(cell) != 4 or {design for design, _ in cell} != tight_design or sum(warm for _, warm in cell) != 1:
            raise ValueError(f"invalid tight-day balancing for {(customers, geometry, band)}")
    for customers, geometry in itertools.product(fleet_for, GEOMETRIES):
        cell = loose_cells[customers, geometry]
        if sorted(capacity for capacity, _ in cell) != [206, 1000] or {style for _, style in cell} != {
                "balanced", "skewed"}:
            raise ValueError(f"invalid loose-day balancing for {(customers, geometry)}")
    if histories != Counter({kind: 4 for kind in HISTORY_TYPES}):
        raise ValueError("expected four warm days of each history kind")
    if proofs != Counter({"oversized": 1, "aggregate": 1, "heavy-items": 2}):
        raise ValueError("expected one oversized, one aggregate and two heavy-item proof days")


def validate_manifest(path, *, sizes=SIZES):
    """Check immutable inputs, prior-day plans, hidden witnesses and group counts."""
    path = Path(path)
    manifest = json.loads(path.read_text(encoding="utf-8"))
    rows = manifest["cases"]
    if manifest.get("schema") != 1 or not rows:
        raise ValueError("unsupported or empty packing case manifest")
    audit_cases(path.parent, rows)
    if manifest["mode"] == "qualification":
        audit_qualification(rows, sizes=sizes)
    return manifest


def create_workload(root, mode, seed, *, recurring=False, archive=None, sizes=SIZES):
    if mode not in MODES:
        raise ValueError(f"unsupported workload mode: {mode}")
    if recurring and mode != "development":
        raise ValueError("recurring examples are available only in development mode")
    if (archive is not None) != (mode == "archived-timing"):
        raise ValueError("archived-timing mode requires the comparison archive directory")
    root = Path(root)
    root.mkdir(parents=True, exist_ok=True)
    if any(root.iterdir()):
        raise ValueError(f"output directory must be empty: {root}")
    for directory in ("instances", "history", "witnesses"):
        (root / directory).mkdir()
    if mode == "qualification":
        cases = qualification_profiles(root, seed, sizes=sizes)
    elif mode == "archived-timing":
        cases = archived_timing_profiles(root, Path(archive))
    elif recurring:
        cases = archived_recurring_profiles(root)
    elif mode == "timing":
        cases = public_profiles(root, TIMING, "timing")
    else:
        cases = public_profiles(root, DEVELOPMENT, "public")
    manifest = {"schema": 1, "mode": mode, "seed": seed, "recurring": recurring,
                "generator_sha256": digest(Path(__file__)), "problem_sha256": digest(OPERATIONAL / "problem.py"),
                "cost_convention": "rounded EUC_2D with both depot legs", "cases": list(cases)}
    temporary = root / "manifest.tmp"
    temporary.write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    try:
        validate_manifest(temporary, sizes=sizes)
    except Exception:
        temporary.unlink()
        raise
    target = root / "manifest.json"
    temporary.replace(target)
    return target


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--mode", choices=MODES, required=True)
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--recurring", action="store_true",
                        help="use archived unchanged and perturbed development examples")
    parser.add_argument("--archive", type=Path, help="comparison archive directory for archived-timing mode")
    args = parser.parse_args()
    if args.recurring and args.mode != "development":
        parser.error("--recurring requires --mode development")
    try:
        path = create_workload(args.out, args.mode, args.seed, recurring=args.recurring, archive=args.archive)
    except (OSError, ValueError) as exc:
        parser.exit(1, f"{parser.prog}: {exc}\n")
    print(path)


if __name__ == "__main__":
    main()
