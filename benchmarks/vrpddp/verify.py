"""Independent coverage, route, and objective verification for experiments."""

from itertools import pairwise


def measure(instance, solution):
    """Verify checker-shaped JSON and return objective and split-route metrics."""
    count = instance["num_customers"]
    capacity = instance["vehicle_capacity"]
    customers = {customer["id"]: customer for customer in instance["customers"]}
    distances = instance["distance_matrix"]
    routes = solution["routes"]
    details = solution["routes_detailed"]
    if len(routes) != len(details):
        raise ValueError("route and detail counts differ")

    def customer_id(node):
        return node - count if node > count else node

    def check_detail(detail, expected):
        return detail == expected and all(type(detail[key]) is type(value)
                                          for key, value in expected.items())

    depot = dict(node_id=0, customer_id=0, role="depot", delivery=0, pickup=0)
    service_to_route = {}
    objective = 0
    for route_index, (route, detailed) in enumerate(zip(routes, details)):
        if (len(route) < 3 or type(route[0]) is not int or type(route[-1]) is not int
                or route[0] != 0 or route[-1] != 0):
            raise ValueError(f"invalid depot endpoints on route {route_index}")
        if (len(route) != len(detailed) or not check_detail(detailed[0], depot)
                or not check_detail(detailed[-1], depot)):
            raise ValueError(f"invalid details for route {route_index}")
        for node in route[1:-1]:
            if type(node) is not int or not 1 <= node <= 2 * count:
                raise ValueError(f"unknown service ID {node}")
            if node in service_to_route:
                raise ValueError(f"duplicate service ID {node}")
            service_to_route[node] = route_index

        outstanding = sum(customers[node]["delivery_demand"]
                          for node in route[1:-1] if node <= count)
        collected = 0
        if outstanding > capacity:
            raise ValueError(f"starting load exceeds capacity on route {route_index}")
        for previous, node in pairwise(route[1:-1]):
            if previous > count and node == customer_id(previous):
                raise ValueError(f"pickup directly precedes its delivery on route {route_index}")
        for node, detail in zip(route[1:-1], detailed[1:-1]):
            customer = customer_id(node)
            delivery = customers[customer]["delivery_demand"] if node <= count else 0
            pickup = customers[customer]["pickup_demand"] if node > count else 0
            expected = dict(node_id=node, customer_id=customer, delivery=delivery, pickup=pickup,
                            role="linehaul" if node <= count else "backhaul")
            if not check_detail(detail, expected):
                raise ValueError(f"incorrect service details for node {node}")
            outstanding -= delivery
            collected += pickup
            if not 0 <= outstanding + collected <= capacity:
                raise ValueError(f"infeasible load after service {node}")
        objective += sum(distances[customer_id(a)][customer_id(b)] for a, b in pairwise(route))

    if len(service_to_route) != 2 * count:
        raise ValueError("incomplete service coverage")
    if type(solution["objective_value"]) is not int or solution["objective_value"] != objective:
        raise ValueError(f"reported objective differs from {objective}")
    split = sum(service_to_route[i] != service_to_route[count + i] for i in customers)
    return dict(cost=objective, route_count=len(routes), split_customers=split,
                split_fraction=split / count if count else 0.0)
