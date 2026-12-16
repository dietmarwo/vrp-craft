"""Enumerate short, geographically local VRPDDP routes for recombination."""

import heapq
import time

from . import vrpddp

_MAX_STOPS = 8
_MAX_COLUMNS = 3000


def _nearby(data, count, deadline):
    """Use an undirected nearest-neighbor graph to define eligible location sets."""
    nearby = [0, *(1 << index for index in range(data.n))]
    for node in range(1, data.n + 1):
        if time.monotonic() >= deadline:
            return None
        row = data.distance[node]
        neighbors = heapq.nsmallest(
            count,
            (other for other in range(1, data.n + 1) if other != node),
            key=row.__getitem__,
        )
        for other in neighbors:
            nearby[node] |= 1 << (other - 1)
            nearby[other] |= 1 << (node - 1)
    return nearby


def _bits(mask):
    while mask:
        bit = mask & -mask
        yield bit
        mask ^= bit


def _anchor(data, anchor, nearby, maximum, deadline):
    """Find cheapest feasible orders on cliques with the given smallest location."""
    n, capacity = data.n, data.capacity
    distance = data.distance
    anchor_bit = 1 << (anchor - 1)
    # Both service types share a location mask. Include the anchor in the
    # clique from the start, even if its first visit comes later in the route.
    allowed = nearby[anchor] & -anchor_bit
    orders = {}
    labels = {}
    visited = 0
    complete = True

    def extend(route, seen, options, previous, picked, peak, cost):
        nonlocal visited, complete
        visited += 1
        if visited % 32 == 0 and time.monotonic() >= deadline:
            complete = False
            return
        size = len(route)
        has_anchor = bool((seen | (seen >> n)) & anchor_bit)
        if has_anchor:
            total = cost + distance[previous][0]
            best = orders.get(seen)
            if total <= vrpddp._I64_MAX and (best is None or total < best[0]):
                orders[seen] = (total, route)
        if size == maximum:
            return
        if size == maximum - 1 and not has_anchor:
            options &= anchor_bit
        for service_bit in _bits((options | (options << n)) & ~seen):
            node = service_bit.bit_length()
            if node <= n:
                if route and route[-1] == n + node:
                    continue
                location = node
                next_picked = picked
                # This delivery was already loaded at every earlier stop.
                next_peak = peak + data.delivery[location - 1]
            else:
                location = node - n
                next_picked = picked + data.pickup[location - 1]
                next_peak = max(peak, next_picked)
            if next_peak > capacity:
                continue
            next_cost = cost + distance[previous][location]
            if next_cost > vrpddp._I64_MAX:
                continue
            next_seen = seen | service_bit
            key = (next_seen, node)
            known = labels.get(key, ())
            # Matching service sets and last stops have identical picked loads
            # and completions. A cheaper prefix with no greater peak dominates.
            if any(
                old_peak <= next_peak and old_cost <= next_cost for old_peak, old_cost in known
            ):
                continue
            labels[key] = [
                (old_peak, old_cost)
                for old_peak, old_cost in known
                if old_peak < next_peak or old_cost < next_cost
            ] + [(next_peak, next_cost)]
            extend(
                (*route, node),
                next_seen,
                options & nearby[location],
                location,
                next_picked,
                next_peak,
                next_cost,
            )
            if not complete:
                return

    extend((), 0, allowed, 0, 0, 0, 0)
    return orders.values(), visited, complete


def _longest(quantities, capacity):
    for size, amount in enumerate(sorted(quantities)):
        capacity -= amount
        if capacity < 0:
            return size
    return len(quantities)


def add_dense(data, pool, deadline, report, *, max_columns=_MAX_COLUMNS):
    """Add independently checked routes within an absolute monotonic deadline.

    Exact ordering applies to the enumerated service sets when enumeration
    finishes. These sets cover at most eight services on a clique of nearby
    locations. A column quota limits how many checked routes enter the pool.
    Pass the incumbent separately to the master to protect it from pool eviction.
    """
    started = time.monotonic()
    maximum = min(
        _MAX_STOPS,
        _longest(data.delivery, data.capacity) + _longest(data.pickup, data.capacity),
    )
    limit = min(max_columns, pool.max_columns)
    neighbors = min(max(0, data.n - 1), 8 if data.n <= 100 else 6)
    report.update(
        status="skipped",
        max_stops=maximum,
        neighbors=neighbors,
        anchors=0,
        completed_anchors=0,
        states=0,
        enumerated=0,
        offered=0,
        admitted=0,
        services_covered=0,
        column_limit=limit,
        elapsed_seconds=0.0,
    )
    if maximum == 0 or limit <= 0:
        return
    nearby = _nearby(data, neighbors, deadline)
    if nearby is None:
        report.update(status="time_limit", elapsed_seconds=time.monotonic() - started)
        return

    capacity = data.capacity
    # Credit heavier services and locations farther from the depot when
    # ranking columns for a limited share of the pool.
    credits = [0] + [
        data.distance[0][data.location(node)] * (capacity + 2 * amount)
        for node, amount in enumerate((*data.delivery, *data.pickup), 1)
    ]

    def priority(column):
        cost, route = column
        return (2 * capacity * cost - sum(credits[node] for node in route), route)

    covered = set()
    for anchor in range(1, data.n + 1):
        now = time.monotonic()
        if now >= deadline:
            break
        remaining = data.n + 1 - anchor
        # Give every area its own share, allowing unused time and quota to
        # carry to the next location. Reserve time to validate accepted routes.
        budget = (deadline - now) / remaining
        orders, states, complete = _anchor(data, anchor, nearby, maximum, now + 0.8 * budget)
        report["anchors"] += 1
        report["completed_anchors"] += int(complete)
        report["states"] += states
        report["enumerated"] += len(orders)
        quota = (limit - report["offered"]) // remaining
        for cost, route in heapq.nsmallest(quota, orders, key=priority):
            if time.monotonic() >= deadline:
                break
            checked = vrpddp._route_cost(data, route)
            if checked != cost:
                raise RuntimeError("dense enumeration cost disagrees with route check")
            report["offered"] += 1
            if pool.add(checked, route):
                report["admitted"] += 1
                covered.update(route)

    if report["completed_anchors"] != data.n or time.monotonic() >= deadline:
        status = "time_limit"
    elif report["offered"] < report["enumerated"]:
        status = "column_limit"
    else:
        status = "complete"
    report.update(
        status=status, services_covered=len(covered), elapsed_seconds=time.monotonic() - started
    )
