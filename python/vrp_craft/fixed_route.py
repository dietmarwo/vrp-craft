"""Minimum-cost passenger assignment to fixed shuttle trips."""

from collections import defaultdict
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from heapq import heappop, heappush
from math import inf, isfinite
from time import monotonic
from typing import Any, TypedDict

__all__ = ["assign"]


class _Trip(TypedDict):
    vehicle: int
    departure: int
    route: int
    board: list[int]


class _Assignment(TypedDict):
    trips: list[_Trip]
    objective_value: int


@dataclass(slots=True)
class _Arc:
    target: int
    reverse: int
    capacity: int
    cost: int


def _add_arc(graph, start, end, capacity, cost):
    arc = _Arc(end, len(graph[end]), capacity, cost)
    graph[end].append(_Arc(start, len(graph[start]), 0, -cost))
    graph[start].append(arc)
    return arc


def _min_cost(graph, remaining, deadline):
    source, sink = 0, 1
    size = len(graph)
    potential = [0] * size
    objective = 0

    while remaining:
        if monotonic() >= deadline:
            return None
        distance = [inf] * size
        distance[source] = 0
        previous = [None] * size
        queue = [(0, source)]
        scanned = 0

        while queue:
            cost, node = heappop(queue)
            if cost != distance[node]:
                continue
            if node == sink:
                break
            scanned += 1
            if scanned % 256 == 0 and monotonic() >= deadline:
                return None
            for arc in graph[node]:
                if arc.capacity == 0:
                    continue
                target = arc.target
                candidate = cost + arc.cost + potential[node] - potential[target]
                if candidate < distance[target]:
                    distance[target] = candidate
                    previous[target] = node, arc
                    heappush(queue, (candidate, target))

        if distance[sink] == inf:
            return None

        # The search stops at the sink. Capping updates at its settled
        # distance preserves nonnegative reduced costs on every residual arc.
        limit = distance[sink]
        for node, cost in enumerate(distance):
            potential[node] += min(cost, limit)

        path = []
        amount = remaining
        node = sink
        while node != source:
            node, arc = previous[node]
            path.append(arc)
            amount = min(amount, arc.capacity)
        for arc in path:
            arc.capacity -= amount
            graph[arc.target][arc.reverse].capacity += amount
        remaining -= amount
        objective += amount * sum(arc.cost for arc in path)

    return objective


def _integer(value, name, minimum=0):
    if type(value) is not int or value < minimum:
        raise ValueError(f"{name} must be an integer of at least {minimum}")
    return value


def assign(
    instance: Mapping[str, Any],
    trips: Iterable[Mapping[str, Any]],
    *,
    time_limit: float | None = None,
) -> _Assignment | None:
    """Assign every passenger to a fixed trip with minimum weighted cost.

    Each input trip supplies vehicle, departure and route IDs. Existing board
    lists are ignored. Trips must be jointly fleet-feasible, including any
    slots that end up unused. The result contains used trips in departure order
    and their exact integer objective. A valid but infeasible set of slots or
    an expired time limit returns None.
    """
    if time_limit is not None and (
        isinstance(time_limit, bool) or not isinstance(time_limit, (int, float))
        or not isfinite(time_limit) or time_limit < 0
    ):
        raise ValueError("time_limit must be a finite nonnegative number or None")
    deadline = inf if time_limit is None else monotonic() + time_limit
    if monotonic() >= deadline:
        return None

    try:
        fleet_size = _integer(instance["fleet_size"], "fleet_size")
        capacity = _integer(instance["capacity"], "capacity", 1)
        last_departure = _integer(instance["last_departure"], "last_departure")
        wait_weight = _integer(instance["wait_weight"], "wait_weight")
        ride_weight = _integer(instance["ride_weight"], "ride_weight")

        releases = defaultdict(lambda: defaultdict(int))
        total = 0
        stop_count = None
        for batch in instance["arrivals"]:
            if monotonic() >= deadline:
                return None
            time = _integer(batch["time"], "arrival time")
            counts = batch["counts"]
            if stop_count is None:
                stop_count = len(counts)
            elif len(counts) != stop_count:
                raise ValueError("arrival counts must use a common stop index")
            for stop, value in enumerate(counts):
                count = _integer(value, "arrival count")
                if count:
                    releases[stop][time] += count
                    total += count

        routes = []
        for route in instance["routes"]:
            if monotonic() >= deadline:
                return None
            stops = route["stops"]
            rides = route["ride_times"]
            if len(stops) != len(rides):
                raise ValueError("route stops and ride_times must have the same length")
            for stop in stops:
                _integer(stop, "route stop")
                if stop_count is not None and stop >= stop_count:
                    raise ValueError("route stop is outside the arrival counts")
            for ride in rides:
                _integer(ride, "ride time")
            routes.append((_integer(route["duration"], "route duration", 1), list(zip(stops, rides))))

        slots = []
        for trip in trips:
            if monotonic() >= deadline:
                return None
            departure = _integer(trip["departure"], "trip departure")
            vehicle = _integer(trip["vehicle"], "trip vehicle")
            route_id = _integer(trip["route"], "trip route")
            if departure > last_departure or vehicle >= fleet_size or route_id >= len(routes):
                raise ValueError("trip departure, vehicle or route is outside the instance limits")
            slots.append((departure, vehicle, route_id))
        slots.sort()

        available = {}
        for departure, vehicle, route_id in slots:
            if departure < available.get(vehicle, 0):
                raise ValueError(f"vehicle {vehicle} has overlapping fixed trips")
            available[vehicle] = departure + routes[route_id][0]
    except (KeyError, IndexError, TypeError, AttributeError) as error:
        raise ValueError("invalid fixed-route instance or trips") from error

    if total == 0:
        return {"trips": [], "objective_value": 0} if monotonic() < deadline else None
    if total > capacity * len(slots):
        return None
    if any(max(batches) > last_departure for batches in releases.values()):
        return None

    # Each stop has one node per relevant event time. Waiting arcs connect
    # successive events, so each release reaches precisely its eligible trips.
    # One arc out of each trip caps the combined load across all its stops.
    graph = [[] for _ in range(2 + len(slots))]
    first_release = {stop: min(batches) for stop, batches in releases.items()}
    board_events = defaultdict(lambda: defaultdict(list))
    for trip_node, (departure, _, route_id) in enumerate(slots, start=2):
        if monotonic() >= deadline:
            return None
        _add_arc(graph, trip_node, 1, capacity, 0)
        for position, (stop, ride) in enumerate(routes[route_id][1]):
            if departure >= first_release.get(stop, inf):
                board_events[stop][departure].append((trip_node, position, ride))

    board_arcs = [[] for _ in slots]
    for stop, batches in releases.items():
        if monotonic() >= deadline or not board_events[stop]:
            return None
        events = board_events[stop]
        earlier = None
        for time in sorted(batches.keys() | events.keys()):
            node = len(graph)
            graph.append([])
            if earlier is not None:
                earlier_node, earlier_time = earlier
                _add_arc(graph, earlier_node, node, total, wait_weight * (time - earlier_time))
            if time in batches:
                _add_arc(graph, 0, node, batches[time], 0)
            for trip_node, position, ride in events.get(time, ()):
                arc = _add_arc(graph, node, trip_node, capacity, ride_weight * ride)
                board_arcs[trip_node - 2].append((position, arc))
            earlier = node, time

    objective = _min_cost(graph, total, deadline)
    if objective is None:
        return None
    assigned = []
    for (departure, vehicle, route_id), arcs in zip(slots, board_arcs):
        board = [0] * len(routes[route_id][1])
        for position, arc in arcs:
            board[position] = capacity - arc.capacity
        if any(board):
            assigned.append({"vehicle": vehicle, "departure": departure, "route": route_id,
                             "board": board})
    if monotonic() >= deadline:
        return None
    return {"trips": assigned, "objective_value": objective}
