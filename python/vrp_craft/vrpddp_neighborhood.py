"""Exact route-cover repair inside a selected group of VRPDDP routes."""

import math
import time

from . import vrpddp
from .route_pool import optimize

_MIN_MASTER = 0.16


def _select_routes(data, columns, groups, rng, size, deadline):
    """Grow a cluster by completing overlapping groups of pooled routes."""
    weights = {mask: math.log1p(count) * (0.25 + merit) for mask, (count, merit) in groups.items()}
    crossings = [mask for mask in weights if mask.bit_count() > 1]
    seeds = crossings or list(weights)
    seeds = sorted(seeds, key=lambda mask: -weights[mask] / math.sqrt(mask.bit_count()))
    selected = rng.choice(seeds[:5])

    endpoints = [(data.location(route[0]), data.location(route[-1])) for _, route in columns]
    while selected.bit_count() < size:
        if time.monotonic() >= deadline:
            return 0
        available = size - selected.bit_count()
        expansion, best = 0, 0.0
        for offset, mask in enumerate(crossings):
            if offset % 128 == 0 and time.monotonic() >= deadline:
                return 0
            new = mask & ~selected
            added = new.bit_count()
            overlap = (mask & selected).bit_count()
            if overlap and 0 < added <= available:
                score = weights[mask] * overlap / (mask.bit_count() * added)
                if score > best:
                    expansion, best = new, score
        if expansion:
            selected |= expansion
            continue
        # Keep filling the group when the overlap graph is disconnected.
        ends = [node for i, pair in enumerate(endpoints) if selected & (1 << i) for node in pair]
        closest = min(
            (i for i in range(len(columns)) if not selected & (1 << i)),
            key=lambda i: (
                min(data.distance[a][b] for a in ends for b in endpoints[i]),
                -weights.get(1 << i, 0.0),
            ),
        )
        selected |= 1 << closest
    return selected


def repair_large(data, incumbent, pool, duals, rng, size, deadline, report):
    """Repartition 8–24 incumbent routes using the eligible pooled columns."""
    from .vrpddp_coop import _columns

    if type(size) is not int or not 8 <= size <= 24:
        raise ValueError("large repair requires a size between 8 and 24")
    report.update(status="skipped", requested_routes=size, routes=0)
    if len(incumbent["routes"]) < 8:
        report["reason"] = "too_few_routes"
        return incumbent
    if time.monotonic() >= deadline:
        report["status"] = "time_limit"
        return incumbent

    columns = _columns(data, incumbent)
    size = min(size, len(columns))
    owners = {node: 1 << i for i, (_, route) in enumerate(columns) for node in route}
    incumbent_columns = {route for _, route in columns}
    duals = duals or {}
    credits = {
        node: duals.get(node, cost / len(route)) for cost, route in columns for node in route
    }
    entries, groups = [], {}
    for offset, (cost, route) in enumerate(pool):
        if offset % 128 == 0 and time.monotonic() >= deadline:
            report["status"] = "time_limit"
            return incumbent
        if route in incumbent_columns or any(node not in owners for node in route):
            continue
        mask = 0
        for node in route:
            mask |= owners[node]
        if mask.bit_count() > size:
            continue
        entries.append((mask, route))
        credit = sum(credits[node] for node in route)
        merit = 1.0 + (credit - cost) / max(1, abs(credit) + abs(cost))
        count, highest = groups.get(mask, (0, 0.0))
        groups[mask] = count + 1, max(highest, merit)

    if not entries:
        report["reason"] = "no_alternatives"
        return incumbent
    selected = _select_routes(data, columns, groups, rng, size, deadline)
    if not selected:
        report["status"] = "time_limit"
        return incumbent
    inside, frozen = [], []
    for i, column in enumerate(columns):
        (inside if selected & (1 << i) else frozen).append(column)
    report.update(routes=len(inside), services=sum(len(route) for _, route in inside))

    candidates = []
    crossings = rejected = 0
    for offset, (mask, route) in enumerate(entries):
        if offset % 128 == 0 and time.monotonic() >= deadline:
            report["status"] = "time_limit"
            return incumbent
        if mask & ~selected:
            continue
        try:
            cost = vrpddp._route_cost(data, route)
        except ValueError:
            rejected += 1
            continue
        candidates.append((cost, route))
        crossings += int(mask.bit_count() > 1)
    report.update(
        candidate_columns=len(candidates), crossing_columns=crossings, rejected_columns=rejected
    )
    if not candidates:
        report["reason"] = "no_alternatives"
        return incumbent
    seconds = deadline - time.monotonic()
    if seconds < _MIN_MASTER:
        report["status"] = "time_limit"
        return incumbent

    maximum = len(candidates) + len(inside)
    cover = optimize(
        candidates,
        inside,
        seconds=seconds,
        seed=rng.randrange(1 << 31),
        stats=report,
        max_columns=maximum,
        max_ip_columns=maximum,
    )
    try:
        checked = vrpddp._encode_solution(data, [route for _, route in frozen + cover])
    except ValueError:
        report["status"] = "rejected"
        return incumbent
    if checked["objective_value"] > incumbent["objective_value"]:
        report["status"] = "rejected"
        return incumbent
    if checked["objective_value"] < incumbent["objective_value"]:
        if report["status"] == "skipped":
            report["status"] = "feasible"
        return checked
    return incumbent
