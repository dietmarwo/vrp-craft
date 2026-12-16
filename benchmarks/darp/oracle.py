"""Exhaustive dial-a-ride solver for instances with up to three requests."""

from dataclasses import dataclass
from itertools import combinations, pairwise, permutations
from math import fsum

from .validator import TIME_TOLERANCE, _parse_instance


@dataclass(frozen=True)
class _Route:
    nodes: tuple[int, ...]
    times: tuple[float, ...]
    distance: float


def _is_valid_order(problem, route):
    load = 0
    onboard = set()
    for node_id in route[1:-1]:
        if node_id <= problem.num_users:
            onboard.add(node_id)
        else:
            pickup = node_id - problem.num_users
            if pickup not in onboard:
                return False
            onboard.remove(pickup)
        load += problem.nodes[node_id].load
        if load > problem.capacity:
            return False
    return True


def _service_times(problem, route, legs):
    """Solve the joint time constraints for one order using Bellman–Ford."""
    # Each edge (u, v, limit) requires time[v] - time[u] <= limit.
    reference = len(route)
    positions = {node_id: index for index, node_id in enumerate(route)}
    edges = [(0, len(route) - 1, problem.max_duration)]
    for index, node_id in enumerate(route):
        node = problem.nodes[node_id]
        edges.append((reference, index, node.latest))
        edges.append((index, reference, -node.earliest))
        if index < len(legs):
            edges.append((index + 1, index, -(node.service + legs[index])))
        if 1 <= node_id <= problem.num_users:
            drop = positions[node_id + problem.num_users]
            edges.append((index, drop, node.service + problem.max_ride))

    potentials = [0.0] * (len(route) + 1)
    for _ in range(len(potentials)):
        changed = False
        for origin, destination, limit in edges:
            candidate = potentials[origin] + limit
            if potentials[destination] - candidate > TIME_TOLERANCE / 10:
                potentials[destination] = candidate
                changed = True
        if not changed:
            return tuple(value - potentials[reference] for value in potentials[:-1])
    return None


def _best_route(problem, requests):
    visits = requests + tuple(pickup + problem.num_users for pickup in requests)
    best = None
    for order in permutations(visits):
        route = (0, *order, problem.end)
        if not _is_valid_order(problem, route):
            continue
        legs = [problem.travel(origin, destination) for origin, destination in pairwise(route)]
        distance = fsum(legs)
        if best is not None and distance >= best.distance:
            continue
        times = _service_times(problem, route, legs)
        if times is not None:
            best = _Route(route, times, distance)
    return best


def _best_partition(requests, vehicles_remaining, best_by_group, idle_distance):
    if not requests:
        return ()
    if not vehicles_remaining:
        return None

    best = None
    best_distance = float("inf")
    first, *others = requests
    for count in range(len(others) + 1):
        for members in combinations(others, count):
            group = (first, *members)
            route = best_by_group.get(group)
            if route is None:
                continue
            remaining = tuple(pickup for pickup in others if pickup not in members)
            other_routes = _best_partition(
                remaining, vehicles_remaining - 1, best_by_group, idle_distance
            )
            if other_routes is None:
                continue
            candidate = (route, *other_routes)
            distance = fsum(part.distance - idle_distance for part in candidate)
            if distance < best_distance:
                best = candidate
                best_distance = distance
    return best


def solve_exact(instance):
    """Return a distance-optimal answer, or None if no feasible answer exists.

    The oracle exhausts vehicle partitions and stop orders. Fixed routes use
    difference constraints so that waiting and delayed pickups are searchable.
    Instances with more than three requests raise ValueError.
    """
    problem = _parse_instance(instance)
    if problem.num_users > 3:
        raise ValueError("exact oracle supports up to three requests")

    idle_nodes = (0, problem.end)
    idle_distance = problem.travel(*idle_nodes) if problem.num_vehicles else 0.0
    idle_times = _service_times(problem, idle_nodes, (idle_distance,))
    # A used route has at least the direct travel time by the triangle inequality.
    if idle_times is None and problem.num_vehicles:
        return None

    requests = tuple(range(1, problem.num_users + 1))
    best_by_group = {}
    for size in range(1, len(requests) + 1):
        for group in combinations(requests, size):
            route = _best_route(problem, group)
            if route is not None:
                best_by_group[group] = route
    best = _best_partition(requests, problem.num_vehicles, best_by_group, idle_distance)
    if best is None:
        return None
    best += (_Route(idle_nodes, idle_times, idle_distance),) * (problem.num_vehicles - len(best))

    routes = {}
    service_times = {}
    ride_times = {}
    for vehicle, route in enumerate(best):
        routes[str(vehicle)] = list(route.nodes)
        service_times[f"depot_start_{vehicle}"] = route.times[0]
        service_times[f"depot_end_{vehicle}"] = route.times[-1]
        for node_id, clock in zip(route.nodes[1:-1], route.times[1:-1]):
            service_times[str(node_id)] = clock
            if node_id > problem.num_users:
                pickup = node_id - problem.num_users
                pickup_end = service_times[str(pickup)] + problem.nodes[pickup].service
                ride_times[str(pickup)] = clock - pickup_end

    return {
        "objective_value": fsum(route.distance for route in best),
        "routes": routes,
        "service_times": service_times,
        "ride_times": ride_times,
    }
