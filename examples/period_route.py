"""Check a fixed day's stock deliveries with the released rich routing API."""

from vrp_craft import rich


def main():
    # The calendar's dispatch decision is external. Local task numbers map
    # back to original customers, and each route slot maps to its vehicle.
    customers = ("north-17", "south-4")
    vehicles = ("van-north", "van-south")
    travel = ((0, 2, 9, 10), (2, 0, 10, 9), (9, 10, 0, 2), (10, 9, 2, 0))
    problem = rich.Problem(
        travel, travel,
        (rich.Task((rich.Mode(1, 1, 0, 1),), 3, 2, 2, (0,)),
         rich.Task((rich.Mode(3, 3, 0, 1),), 4, 2, 3, (1,))),
        (rich.Vehicle(0, 3, 1, 2, 0, 6), rich.Vehicle(2, 4, 2, 1, 0, 6)),
    )
    solution = rich.solve(problem, exact=True)
    assert solution.status == "optimal" and solution.plan is not None
    audit = rich.check(problem, solution.plan)
    assert audit.cost == 15 and [route.load for route in audit.routes] == [3, 4]
    routes = {vehicle: tuple(customers[visit.task] for visit in route)
              for vehicle, route in zip(vehicles, solution.plan)}
    print(audit.cost, routes)


if __name__ == "__main__":
    main()
