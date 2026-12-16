"""Validate a dial-a-ride answer independently of the solver."""

from collections.abc import Mapping
from dataclasses import dataclass
from math import dist, fsum, isclose, isfinite

TIME_TOLERANCE = 1e-7


@dataclass(frozen=True)
class _Node:
    coordinates: tuple[float, float]
    earliest: float
    latest: float
    service: float
    load: int


@dataclass(frozen=True)
class _Instance:
    num_users: int
    num_vehicles: int
    max_duration: float
    max_ride: float
    capacity: int
    nodes: tuple[_Node, ...]

    @property
    def end(self):
        return len(self.nodes) - 1

    def travel(self, origin, destination):
        distance = dist(self.nodes[origin].coordinates, self.nodes[destination].coordinates)
        if not isfinite(distance):
            raise ValueError(f"distance from node {origin} to {destination} must be finite")
        return distance


def _mapping(value, label):
    if not isinstance(value, Mapping):
        raise ValueError(f"{label} must be a mapping")  # noqa: TRY004
    return value


def _integer(value, label):
    if type(value) is not int:
        raise ValueError(f"{label} must be an integer")
    return value


def _number(value, label):
    if type(value) not in (float, int):
        raise ValueError(f"{label} must be a finite number")
    try:
        value = float(value)
    except OverflowError as error:
        raise ValueError(f"{label} must be a finite number") from error
    if not isfinite(value):
        raise ValueError(f"{label} must be a finite number")
    return value


def _parse_instance(instance):
    instance = _mapping(instance, "instance")
    n = _integer(instance.get("num_users"), "num_users")
    num_nodes = _integer(instance.get("num_nodes"), "num_nodes")
    num_vehicles = _integer(instance.get("num_vehicles"), "num_vehicles")
    capacity = _integer(instance.get("vehicle_capacity"), "vehicle_capacity")
    max_duration = _number(instance.get("maximum_route_duration"), "maximum_route_duration")
    max_ride = _number(instance.get("maximum_ride_time"), "maximum_ride_time")
    if min(n, num_vehicles, capacity, max_duration, max_ride) < 0:
        raise ValueError("counts, capacity, and maximum times must be nonnegative")

    raw_nodes = instance.get("nodes")
    if num_nodes != 2 * n + 2 or not isinstance(raw_nodes, list) or len(raw_nodes) != num_nodes:
        raise ValueError("instance must have two depot nodes and two nodes per request")
    nodes = {}
    for raw_node in raw_nodes:
        raw_node = _mapping(raw_node, "node")
        node_id = _integer(raw_node.get("node_id"), "node_id")
        if not 0 <= node_id < num_nodes or node_id in nodes:
            raise ValueError(f"unexpected or repeated node ID {node_id}")
        node = _Node(
            coordinates=(_number(raw_node.get("x"), "x"), _number(raw_node.get("y"), "y")),
            earliest=_number(raw_node.get("earliest_time"), "earliest_time"),
            latest=_number(raw_node.get("latest_time"), "latest_time"),
            service=_number(raw_node.get("service_duration"), "service_duration"),
            load=_integer(raw_node.get("load"), "load"),
        )
        if node.service < 0 or node.earliest > node.latest:
            raise ValueError(f"invalid service duration or time window for node {node_id}")
        nodes[node_id] = node

    if nodes[0].load or nodes[num_nodes - 1].load:
        raise ValueError("depots must have zero load")
    for pickup in range(1, n + 1):
        load = nodes[pickup].load
        if load <= 0 or nodes[pickup + n].load != -load:
            raise ValueError(f"invalid loads for request {pickup}")
    return _Instance(
        n,
        num_vehicles,
        max_duration,
        max_ride,
        capacity,
        tuple(nodes[node_id] for node_id in range(num_nodes)),
    )


def validate(instance, answer):
    """Return total Euclidean travel distance or raise ValueError.

    List a route for every vehicle using zero-based keys and include both
    depots. Clocks are service start times. Ride time runs from the end of
    pickup service to the start of drop-off service.
    """
    problem = _parse_instance(instance)
    answer = _mapping(answer, "answer")
    reported_cost = _number(answer.get("objective_value"), "objective_value")
    routes = _mapping(answer.get("routes"), "routes")
    service_times = _mapping(answer.get("service_times"), "service_times")
    ride_times = _mapping(answer.get("ride_times"), "ride_times")
    if len(routes) != problem.num_vehicles:
        raise ValueError("answer must contain a route for every vehicle")
    vehicle_keys = {str(vehicle) for vehicle in range(problem.num_vehicles)}

    seen = set()
    service_keys = set()
    ride_keys = set()
    distances = []
    for vehicle, route in routes.items():
        if vehicle not in vehicle_keys:
            raise ValueError(f"unknown vehicle {vehicle!r}")
        if not isinstance(route, list) or len(route) < 2:
            raise ValueError(f"vehicle {vehicle} must supply a route with both depots")
        if route[0] != 0 or route[-1] != problem.end:
            raise ValueError(f"vehicle {vehicle} has incorrect start or end depot")
        pickup_ends = {}
        previous_id, previous_finish = 0, 0.0
        load = 0
        for index, node_id in enumerate(route):
            node_id = _integer(node_id, f"node ID on vehicle {vehicle}")
            if index == 0:
                key = f"depot_start_{vehicle}"
            elif index == len(route) - 1:
                key = f"depot_end_{vehicle}"
            else:
                if not 0 < node_id < problem.end or node_id in seen:
                    raise ValueError(f"unexpected or repeated service node {node_id}")
                seen.add(node_id)
                key = str(node_id)

            node = problem.nodes[node_id]
            service_keys.add(key)
            clock = _number(service_times.get(key), f"service time for {key}")
            if node.earliest - clock > TIME_TOLERANCE or clock - node.latest > TIME_TOLERANCE:
                raise ValueError(f"service at {key} is outside its time window")
            if index:
                travel = problem.travel(previous_id, node_id)
                if previous_finish + travel - clock > TIME_TOLERANCE:
                    raise ValueError(f"vehicle {vehicle} cannot reach {key} by its service time")
                distances.append(travel)
            else:
                departure = clock
            previous_id = node_id
            previous_finish = clock + node.service

            if 1 <= node_id <= problem.num_users:
                pickup_ends[node_id] = previous_finish
            elif problem.num_users < node_id < problem.end:
                pickup = node_id - problem.num_users
                if pickup not in pickup_ends:
                    raise ValueError(
                        f"request {pickup} must be picked up first on vehicle {vehicle}"
                    )
                ride = clock - pickup_ends.pop(pickup)
                if ride < -TIME_TOLERANCE or ride - problem.max_ride > TIME_TOLERANCE:
                    raise ValueError(f"request {pickup} is outside its ride time limit")
                ride_key = str(pickup)
                ride_keys.add(ride_key)
                reported_ride = _number(ride_times.get(ride_key), f"ride time for {pickup}")
                if abs(reported_ride - ride) > TIME_TOLERANCE:
                    raise ValueError(f"ride time for request {pickup} does not match its schedule")
            load += node.load
            if not 0 <= load <= problem.capacity:
                raise ValueError(f"vehicle {vehicle} exceeds its capacity at {key}")

        if pickup_ends:
            raise ValueError(f"vehicle {vehicle} has requests without drop-offs")
        if clock - departure - problem.max_duration > TIME_TOLERANCE:
            raise ValueError(f"vehicle {vehicle} exceeds the maximum route duration")

    if len(seen) != 2 * problem.num_users:
        raise ValueError("answer must serve every request exactly once")
    if service_times.keys() != service_keys:
        raise ValueError("answer has service times for unscheduled visits")
    if ride_times.keys() != ride_keys:
        raise ValueError("answer has ride times for unscheduled requests")
    try:
        cost = fsum(distances)
    except OverflowError as error:
        raise ValueError("total travel distance must be finite") from error
    if not isclose(cost, reported_cost, abs_tol=TIME_TOLERANCE, rel_tol=1e-9):
        raise ValueError(f"objective value {reported_cost} does not match travel distance {cost}")
    return cost
