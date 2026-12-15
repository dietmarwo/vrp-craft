"""A required road and a delivery share a vehicle until demand risk increases."""

from dataclasses import replace

from vrp_craft import rich as r

net = r.Network(4, [r.Edge(0, 2, 1), r.Edge(1, 2, 4, True), r.Edge(1, 3, 1), r.Edge(3, 0, 1)])
matrix = net.matrix
problem = r.Problem(
    matrix,
    matrix,
    tasks=[
        r.Task(net.modes(1, cost=4, duration=4), demand=3, open=2, close=2, eligible=[0]),
        r.Task([r.Mode(3, 3, cost=0, duration=1)], demand=2, open=7, close=9),
    ],
    vehicles=[
        r.Vehicle(depot=0, capacity=7, fixed=3, rate=1, start=0, end=10),
        r.Vehicle(depot=0, capacity=4, fixed=5, rate=2, start=0, end=12),
    ],
    uncertainty=r.Budgeted(gamma=1, deviations=[2, 2]),
)
one = r.solve(problem, exact=True)
assert one.status == "optimal" and one.cost == 10
audit = r.check(problem, one.plan)
assert audit.routes[0].load == 7 and audit.routes[0].finish == 9
assert one.plan[0][0] == r.Visit(0, 1)  # Serve road 1 in reverse after waiting one unit.
print(one.cost, net.expand(problem, one.plan, required=[1, None]))

for risk in [r.Budgeted(2, [2, 2]), r.Scenarios([[5, 4]])]:
    peak = replace(problem, uncertainty=risk)
    two = r.solve(peak, exact=True)
    assert two.status == "optimal" and two.cost == 29
    assert all(two.plan)
    assert r.solve(peak, warm=two.plan, max_work=0).cost == two.cost
    print(two.cost, net.expand(peak, two.plan, required=[1, None]))
