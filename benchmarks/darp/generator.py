"""Generate seeded synthetic dial-a-ride instances and feasible solutions."""

import itertools
from dataclasses import dataclass
from math import dist, fsum
from random import Random


@dataclass(frozen=True)
class _Setting:
    requests_per_vehicle: int
    capacity: int
    cohort_size: int
    window_margin: float
    ride_margin: float
    duration_margin: float


_FAMILIES = {
    "easy": _Setting(8, 4, 1, 65, 65, 90),
    "tight": _Setting(7, 2, 1, 2.5, 3, 6),
    "overlap": _Setting(9, 3, 3, 7, 5, 12),
    "clustered": _Setting(10, 4, 2, 16, 14, 25),
}
FAMILIES = tuple(_FAMILIES)
_CENTERS = ((-35, -28), (32, -32), (-31, 37), (39, 29))


def _jitter(rng, center, radius):
    x, y = center
    return (x + rng.uniform(-radius, radius), y + rng.uniform(-radius, radius))


def _coordinates(rng, family, vehicle, cohort_size):
    if family == "overlap":
        origin = _jitter(rng, (0, 0), 18)
        destination = _jitter(rng, origin, 15)
        return [
            (_jitter(rng, origin, 1.5), _jitter(rng, destination, 1.5)) for _ in range(cohort_size)
        ]

    center = _CENTERS[vehicle % len(_CENTERS)] if family == "clustered" else (0, 0)
    spread = 5 if family == "clustered" else 30
    origins = [_jitter(rng, center, spread) for _ in range(cohort_size)]
    return [(origin, _jitter(rng, origin, 8)) for origin in origins]


def _node(node_id, coordinates, service_duration, load):
    x, y = coordinates
    return {
        "node_id": node_id,
        "x": x,
        "y": y,
        "earliest_time": 0.0,
        "latest_time": 0.0,
        "service_duration": service_duration,
        "load": load,
    }


def generate(n, seed, family, *, variable_groups=False):
    """Return an instance and a feasible answer for a family and integer seed.

    Easy instances have broad windows, tight instances have short windows and
    limited slack, overlap instances have simultaneous rides, and clustered
    instances group requests around several origins away from the depot.
    Set variable_groups=True to vary simultaneous group sizes within an
    overlap instance. All default fixtures retain their original seeds.
    """
    if type(n) is not int or n < 0:
        raise ValueError("n must be a nonnegative integer")
    if type(seed) is not int:
        raise ValueError("seed must be an integer")
    if not isinstance(family, str) or family not in _FAMILIES:
        raise ValueError(f"unknown family {family!r}, choose from {', '.join(FAMILIES)}")

    if variable_groups and family != "overlap":
        raise ValueError("variable_groups requires overlap")
    setting = _FAMILIES[family]
    rng = Random(seed)
    num_vehicles = max(1, (n + setting.requests_per_vehicle - 1) // setting.requests_per_vehicle)
    end = 2 * n + 1
    nodes = {0: _node(0, (0, 0), 0, 0), end: _node(end, (0, 0), 0, 0)}
    pickups = list(range(1, n + 1))
    rng.shuffle(pickups)

    routes = {}
    service_times = {}
    ride_times = {}
    distances = []
    durations = []
    for vehicle in range(num_vehicles):
        group = pickups[vehicle::num_vehicles]
        route = [0]
        offset = 0
        while offset < len(group):
            size = rng.randint(1, setting.cohort_size) if variable_groups else setting.cohort_size
            cohort = group[offset : offset + size]
            offset += size
            coordinates = _coordinates(rng, family, vehicle, len(cohort))
            max_load = min(2, setting.capacity // len(cohort))
            for pickup, (origin, destination) in zip(cohort, coordinates):
                load = rng.randint(1, max_load)
                nodes[pickup] = _node(pickup, origin, rng.randint(1, 3), load)
                nodes[pickup + n] = _node(pickup + n, destination, rng.randint(1, 3), -load)
            route.extend(cohort)
            route.extend(pickup + n for pickup in cohort)
        route.append(end)
        routes[str(vehicle)] = route

        departure = rng.uniform(0, 4)
        clock = departure
        service_times[f"depot_start_{vehicle}"] = departure
        for previous, current in itertools.pairwise(route):
            origin, destination = nodes[previous], nodes[current]
            travel = dist((origin["x"], origin["y"]), (destination["x"], destination["y"]))
            distances.append(travel)
            clock += origin["service_duration"] + travel
            if current == end:
                service_times[f"depot_end_{vehicle}"] = clock
                continue
            if current <= n:
                clock += rng.uniform(0, 2)
            before = setting.window_margin * rng.uniform(0.5, 1.0)
            after = setting.window_margin * rng.uniform(0.5, 1.0)
            destination["earliest_time"] = max(0.0, clock - before)
            destination["latest_time"] = clock + after
            service_times[str(current)] = clock
            if current > n:
                pickup = current - n
                pickup_end = service_times[str(pickup)] + nodes[pickup]["service_duration"]
                ride_times[str(pickup)] = clock - pickup_end
        durations.append(clock - departure)

    horizon = max(service_times.values()) + setting.duration_margin
    nodes[0]["latest_time"] = horizon
    nodes[end]["latest_time"] = horizon
    instance = {
        "num_users": n,
        "num_nodes": end + 1,
        "num_vehicles": num_vehicles,
        "maximum_route_duration": max(durations) + setting.duration_margin,
        "maximum_ride_time": max(ride_times.values(), default=0.0) + setting.ride_margin,
        "vehicle_capacity": setting.capacity,
        "nodes": [nodes[node_id] for node_id in range(end + 1)],
    }
    answer = {
        "objective_value": fsum(distances),
        "routes": routes,
        "service_times": service_times,
        "ride_times": ride_times,
    }
    return instance, answer
