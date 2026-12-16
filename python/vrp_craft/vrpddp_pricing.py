"""Bounded VRPDDP pricing with incumbent route complements."""

import heapq
import math
import time
from itertools import pairwise

from . import vrpddp

_TOLERANCE = 1e-4
_WIDTH = 18
_MAX_STOPS = 20
_MAX_AFFECTED = 4


def _subsequence(data, stops):
    """Cost a subset of an incumbent route, repairing pickup-first adjacency."""
    try:
        return vrpddp._route_cost(data, stops), stops
    except ValueError:
        # Delivering first is feasible for these subsets because each total demand
        # was within capacity on the original route.
        reordered = tuple(sorted(stops, key=lambda node: node > data.n))
        try:
            return vrpddp._route_cost(data, reordered), reordered
        except ValueError:
            return None


def _complement(data, positions, duals, columns, owners, nodes, deadline):
    affected = {owners[node] for node in nodes}
    if len(affected) > _MAX_AFFECTED:
        return None
    residual = []
    for index in sorted(affected):
        stops = tuple(node for node in columns[index][1] if node not in nodes)
        if not stops:
            continue
        column = _subsequence(data, stops)
        if column is None:
            return None
        residual.append(column)

    # A crossing column can leave several small remainders. Try joining the
    # cheapest pair of remainders before comparing to the original routes.
    while len(residual) > 1 and time.monotonic() < deadline:
        best = None
        saving = 0
        for i, (left_cost, left) in enumerate(residual):
            for j in range(i + 1, len(residual)):
                if time.monotonic() >= deadline:
                    break
                right_cost, right = residual[j]
                orders = ((left, right, right_cost), (right, left, left_cost))
                for first, second, second_cost in orders:
                    proposal = _subsequence(data, (*first, *second))
                    joined = [proposal] if proposal is not None else []
                    if len(first) == 1 and len(second) > 1:
                        options = _insertions(
                            data, positions, duals, second, second_cost, 0.0, first, deadline
                        )
                        if options:
                            inserted = _subsequence(data, options[0][2])
                            if inserted is not None:
                                joined.append(inserted)
                    for column in joined:
                        gain = left_cost + right_cost - column[0]
                        if gain > saving:
                            saving, best = gain, (i, j, column)
        if best is None:
            break
        i, j, joined = best
        residual.pop(j)
        residual[i] = joined
    return affected, residual


def _insertions(data, positions, duals, stops, cost, credit, candidates, deadline):
    """Find cheapest feasible insertion positions for the shortlisted services."""
    n = data.n
    load = sum(data.delivery[node - 1] for node in stops if node <= n)
    loads = [load]
    for node in stops:
        load += data.pickup[node - n - 1] if node > n else -data.delivery[node - 1]
        loads.append(load)
    prefix = []
    suffix = []
    highest = 0
    for load in loads:
        highest = max(highest, load)
        prefix.append(highest)
    highest = 0
    for load in reversed(loads):
        highest = max(highest, load)
        suffix.append(highest)
    suffix.reverse()
    distance = data.distance
    seen = set(stops)
    wrapped = (0, *stops, 0)
    gaps = [
        (index, previous, following, positions[previous], positions[following])
        for index, (previous, following) in enumerate(pairwise(wrapped))
    ]
    options = []
    for node in candidates:
        if time.monotonic() >= deadline:
            break
        if node in seen:
            continue
        delivery = node <= n
        demand = data.delivery[node - 1] if delivery else data.pickup[node - n - 1]
        if demand + (loads[0] if delivery else loads[-1]) > data.capacity:
            continue
        best = None
        location = positions[node]
        for index, previous, following, source, target in gaps:
            if delivery:
                feasible = prefix[index] + demand <= data.capacity and previous != node + n
            else:
                feasible = suffix[index] + demand <= data.capacity and following != node - n
            if feasible:
                next_cost = cost + distance[source][location] + distance[location][target]
                next_cost -= distance[source][target]
                if best is None or next_cost < best[0]:
                    best = next_cost, index
        if best is not None:
            next_cost, index = best
            next_credit = credit + duals[node]
            route = (*stops[:index], node, *stops[index:])
            options.append((next_cost - next_credit, next_cost, route, next_credit))
    return heapq.nsmallest(3, options)


def _beam(data, columns, duals, positions, deadline):
    services = range(1, 2 * data.n + 1)
    depot = data.distance[0]
    preferred = heapq.nsmallest(8, services, key=lambda node: (-duals[node], node))
    cheap = heapq.nsmallest(
        12, services, key=lambda node: (2 * depot[positions[node]] - duals[node], node)
    )
    seeds = []
    for node in dict.fromkeys([*cheap, *preferred]):
        cost = 2 * depot[positions[node]]
        seeds.append((cost - duals[node], cost, (node,), duals[node]))
    eligible = []
    for cost, stops in columns:
        if len(stops) < _MAX_STOPS:
            credit = sum(duals[node] for node in stops)
            eligible.append((cost - credit, cost, stops, credit))
    # Incumbent routes anchor extensions in several regions. Singles let the
    # beam build different service sets even when those routes are at capacity.
    incumbent_seeds = heapq.nlargest(10, eligible)
    seeds.extend(incumbent_seeds)
    distance = data.distance
    for _, _, stops, credit in incumbent_seeds:
        if time.monotonic() >= deadline:
            return
        if len(stops) == 1:
            continue
        # Dropping a service can free capacity for a better replacement from
        # another route. Choose the cheapest deletion of each service type.
        wrapped = (0, *stops, 0)
        removals = {}
        for index, node in enumerate(stops):
            a, b, c = (positions[service] for service in wrapped[index : index + 3])
            increase = distance[a][c] - distance[a][b] - distance[b][c] + duals[node]
            role = node <= data.n
            if role not in removals or increase < removals[role][0]:
                removals[role] = increase, index
        for _, index in removals.values():
            remaining = _subsequence(data, (*stops[:index], *stops[index + 1 :]))
            if remaining is not None:
                cost, route = remaining
                next_credit = credit - duals[stops[index]]
                seeds.append((cost - next_credit, cost, route, next_credit))
    cache = {}
    for _ in range(_MAX_STOPS):
        if not seeds:
            break
        children = {}
        for reduced, cost, stops, credit in seeds:
            if time.monotonic() >= deadline:
                return
            nodes = frozenset(stops)
            if reduced < -_TOLERANCE:
                yield reduced, stops, nodes
            if len(stops) >= _MAX_STOPS:
                continue
            # Use several positions to search on both sides of a route. The
            # distance order also accounts for the LP credit of each service.
            candidates = dict.fromkeys(preferred)
            for anchor in (stops[0], stops[len(stops) // 2], stops[-1]):
                location = positions[anchor]
                if location not in cache:
                    distances = data.distance[location]
                    cache[location] = heapq.nsmallest(
                        12,
                        services,
                        key=lambda node: (distances[positions[node]] - duals[node], node),
                    )
                candidates.update(dict.fromkeys(cache[location]))
            options = _insertions(data, positions, duals, stops, cost, credit, candidates, deadline)
            for child in options:
                key = frozenset(child[2])
                if key not in children or child < children[key]:
                    children[key] = child
        # Keep cheaper labels of the same length, and reserve part of the
        # beam for routes with better reduced cost per service.
        seeds = heapq.nsmallest(_WIDTH // 2, children.values())
        average = heapq.nsmallest(
            _WIDTH, children.values(), key=lambda label: (label[0] / len(label[2]), label)
        )
        keys = {frozenset(label[2]) for label in seeds}
        for label in average:
            if len(seeds) >= _WIDTH:
                break
            key = frozenset(label[2])
            if key not in keys:
                keys.add(key)
                seeds.append(label)


def add_priced(data, pool, duals, incumbent, deadline, report):
    """Add checked priced routes and return a better complete cover if found."""
    services = range(1, 2 * data.n + 1)
    if time.monotonic() >= deadline or any(
        not math.isfinite(duals.get(node, math.nan)) for node in services
    ):
        return incumbent
    positions = [data.location(node) for node in range(2 * data.n + 1)]
    columns = [
        (vrpddp._route_cost(data, route[1:-1]), tuple(route[1:-1])) for route in incumbent["routes"]
    ]
    owners = {node: i for i, (_, route) in enumerate(columns) for node in route}
    best = incumbent
    seen = {}
    for key in (
        "priced_negative_columns",
        "priced_complement_columns",
        "priced_cover_candidates",
        "priced_cover_improvements",
        "rejected_columns",
        "generated_columns",
    ):
        report.setdefault(key, 0)
    for reduced, route, nodes in _beam(data, columns, duals, positions, deadline):
        if time.monotonic() >= deadline:
            break
        if reduced >= seen.get(nodes, math.inf) - _TOLERANCE:
            continue
        seen[nodes] = reduced
        try:
            cost = vrpddp._route_cost(data, route)
        except ValueError:
            report["rejected_columns"] += 1
            continue
        if cost - sum(duals[node] for node in route) >= -_TOLERANCE:
            continue
        if pool.add(cost, route):
            report["priced_negative_columns"] += 1
            report["generated_columns"] += 1
        complement = _complement(data, positions, duals, columns, owners, nodes, deadline)
        if complement is None:
            continue
        affected, residual = complement
        report["priced_cover_candidates"] += 1
        previous_cost = sum(columns[i][0] for i in affected)
        delta = cost + sum(column[0] for column in residual) - previous_cost
        # Keep complements within the saving indicated by the LP even if this
        # particular complete cover needs another change to improve.
        if delta <= -reduced:
            for other_cost, other in residual:
                if pool.add(other_cost, other):
                    report["priced_complement_columns"] += 1
                    report["generated_columns"] += 1
        if incumbent["objective_value"] + delta < best["objective_value"]:
            frozen = [stops for i, (_, stops) in enumerate(columns) if i not in affected]
            try:
                routes = [*frozen, route, *(stops for _, stops in residual)]
                best = vrpddp._encode_solution(data, routes)
            except ValueError:
                report["rejected_columns"] += 1
            else:
                report["priced_cover_improvements"] += 1
    return best
