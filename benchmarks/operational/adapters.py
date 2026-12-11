"""Optional fixed-fleet comparators used by the Stage 7 dispatch runner."""

import math
from pathlib import Path
from time import perf_counter_ns


CONFIGS = {
    "ortools": {
        "insertion_gls": {"construction": "PARALLEL_CHEAPEST_INSERTION", "search": "GUIDED_LOCAL_SEARCH"},
        "savings_gls": {"construction": "SAVINGS", "search": "GUIDED_LOCAL_SEARCH"},
        "insertion_tabu": {"construction": "PARALLEL_CHEAPEST_INSERTION", "search": "TABU_SEARCH"},
    },
    "gurobi": {
        "balanced": {"MIPFocus": 0},
        "feasibility": {"MIPFocus": 1},
        "bounds": {"MIPFocus": 3},
    },
}
DEFAULT_CONFIG = {"ortools": "insertion_gls", "gurobi": "balanced"}
MIP_FORMULATION = "directed-arcs-load-mtz-zero-demand-order-v1"


def checked_cost(matrix, demands, capacity, vehicles, exact, routes):
    """Return the cost of a complete warm start under today's inputs."""
    if routes is None or len(routes) > vehicles or (exact and len(routes) != vehicles):
        return None
    seen = set()
    cost = 0
    for route in routes:
        if not route:
            return None
        load = 0
        origin = 0
        for customer in route:
            if not 0 < customer < len(demands) or customer in seen:
                return None
            seen.add(customer)
            load += demands[customer]
            cost += matrix[origin][customer]
            origin = customer
        if load > capacity:
            return None
        cost += matrix[origin][0]
    return cost if len(seen) == len(demands) - 1 else None


def _left(deadline_ns):
    return max(0, deadline_ns - perf_counter_ns())


def _gap(objective, bound):
    if objective is None or bound is None:
        return None
    difference = max(0, objective - bound)
    if objective == 0:
        return 0.0 if difference == 0 else None
    return difference / abs(objective)


def _result(status, reason, **fields):
    return {"status": status, "reason": reason, "solver_version": None,
            "bound": None, "gap": None, "objective": None, **fields}


def solve(solver, *, matrix, demands, capacity, vehicles, exact, previous, seed,
          deadline_ns, emit, config=None, archive=None, observe=None):
    """Solve using zero-based indices, depot zero, and an absolute dispatch deadline.

    The runner checks and timestamps emitted complete routes and solver metadata. A
    projected warm start counts only when it passes today's complete-route checks.
    """
    name = config or DEFAULT_CONFIG[solver]
    settings = CONFIGS[solver][name]
    warm_cost = checked_cost(matrix, demands, capacity, vehicles, exact, previous)
    warm_status = "not_supplied" if previous is None else "rejected"
    best_cost = None

    def publish(routes, bound=None):
        nonlocal best_cost
        if _left(deadline_ns) == 0:
            return
        cost = checked_cost(matrix, demands, capacity, vehicles, exact, routes)
        if cost is None:
            raise RuntimeError(f"{solver} returned invalid routes")
        if best_cost is None or cost < best_cost:
            emit(routes, bound=bound, gap=_gap(cost, bound))
            best_cost = cost

    def report(**fields):
        if observe is not None and _left(deadline_ns):
            observe(fields)

    if not _left(deadline_ns):
        return _result("no_solution", "deadline_before_model", warm_start=warm_status)

    if solver == "ortools":
        result = _ortools(matrix, demands, capacity, vehicles, exact, previous, warm_cost,
                          seed, deadline_ns, settings, publish, report)
    else:
        result = _gurobi(matrix, demands, capacity, vehicles, exact, previous, warm_cost,
                         seed, deadline_ns, settings, publish, report, archive)

    if result["status"] == "finished":
        result["status"] = "solved" if best_cost is not None else "no_solution"
    if result["status"] != "unavailable":
        result["objective"] = best_cost
        result["gap"] = _gap(best_cost, result["bound"])
    result.setdefault("warm_start", warm_status)
    return {"config": name, **result}


def _ortools(matrix, demands, capacity, vehicles, exact, previous, warm_cost,
             seed, deadline_ns, settings, publish, report):
    try:
        import ortools
        from ortools.constraint_solver import pywrapcp, routing_enums_pb2
    except (ImportError, OSError) as exc:
        return _result("unavailable", "ortools_import", error=str(exc))

    details = {"solver_version": ortools.__version__}
    report(**details)
    if warm_cost is not None:
        publish(previous)
        details["warm_start"] = "checked_fallback"
    if exact and len(demands) - 1 < vehicles:
        return _result("infeasible", "fewer_customers_than_vehicles", **details)
    if len(demands) == 1:
        publish([])
        return _result("finished", "empty_instance", bound=0, **details)

    # Surplus homogeneous slots can never be used on at-most-K days.
    slots = vehicles if exact else min(vehicles, len(demands) - 1)
    manager = pywrapcp.RoutingIndexManager(len(demands), slots, 0)
    routing = pywrapcp.RoutingModel(manager)
    solver = routing.solver()
    solver.ReSeed(seed % (2**31 - 1))
    edge = routing.RegisterTransitCallback(
        lambda source, target: matrix[manager.IndexToNode(source)][manager.IndexToNode(target)]
    )
    routing.SetArcCostEvaluatorOfAllVehicles(edge)
    demand = routing.RegisterUnaryTransitCallback(lambda index: demands[manager.IndexToNode(index)])
    routing.AddDimensionWithVehicleCapacity(demand, 0, [capacity] * slots, True, "Capacity")
    if exact:
        stops = routing.RegisterUnaryTransitCallback(lambda index: int(manager.IndexToNode(index) != 0))
        routing.AddDimension(stops, 0, len(demands) - 1, True, "Stops")
        counts = routing.GetDimensionOrDie("Stops")
        for vehicle in range(slots):
            counts.CumulVar(routing.End(vehicle)).SetMin(1)

    params = pywrapcp.DefaultRoutingSearchParameters()
    params.first_solution_strategy = routing_enums_pb2.FirstSolutionStrategy.Value.Value(settings["construction"])
    params.local_search_metaheuristic = routing_enums_pb2.LocalSearchMetaheuristic.Value.Value(settings["search"])
    params.sat_parameters.num_workers = 1
    params.sat_parameters.random_seed = seed % (2**31 - 1)
    routing.AddSearchMonitor(solver.CustomLimit(lambda: not _left(deadline_ns)))

    def routes_from(next_value):
        routes = []
        for vehicle in range(slots):
            index = next_value(routing.NextVar(routing.Start(vehicle)))
            route = []
            while not routing.IsEnd(index):
                route.append(manager.IndexToNode(index))
                index = next_value(routing.NextVar(index))
            if route:
                routes.append(route)
        return routes

    best = warm_cost if warm_cost is not None else math.inf
    callback_error = None

    def checkpoint():
        nonlocal best, callback_error
        if _left(deadline_ns) and routing.CostVar().Value() < best:
            try:
                publish(routes_from(lambda arc: arc.Value()))
                best = routing.CostVar().Value()
            except Exception as exc:
                callback_error = exc
                solver.FinishCurrentSearch()

    routing.AddAtSolutionCallback(checkpoint)
    params.time_limit.FromNanoseconds(_left(deadline_ns))
    routing.CloseModelWithParameters(params)
    assignment = None
    if warm_cost is not None and _left(deadline_ns):
        route_indices = [[manager.NodeToIndex(customer) for customer in route] for route in previous]
        route_indices.extend([] for _ in range(slots - len(route_indices)))
        assignment = routing.ReadAssignmentFromRoutes(route_indices, False)
        details["warm_start"] = "loaded" if assignment is not None else "load_failed_fallback"
        report(warm_start=details["warm_start"])

    if not _left(deadline_ns):
        return _result("finished", "deadline_before_search", **details)
    params.time_limit.FromNanoseconds(_left(deadline_ns))
    result = routing.SolveFromAssignmentWithParameters(assignment, params)
    if callback_error is not None:
        raise callback_error
    if result is not None and _left(deadline_ns):
        publish(routes_from(result.Value))
    values = routing_enums_pb2.RoutingSearchStatus.DESCRIPTOR.enum_types_by_name["Value"]
    status = values.values_by_number[routing.status()].name
    if status == "ROUTING_INFEASIBLE":
        return _result("infeasible", status, **details)
    if status == "ROUTING_INVALID":
        return _result("error", status, **details)
    return _result("finished", status, **details)


def _mip_data(demands, capacity):
    customers = range(1, len(demands))
    # Consecutive stops with combined demand above capacity can share no route.
    arcs = [(i, j) for i in range(len(demands)) for j in range(len(demands))
            if i != j and (not i or not j or demands[i] + demands[j] <= capacity)]
    zero = [i for i in customers if demands[i] == 0]
    return customers, arcs, zero if len(zero) > 1 else []


def _mip_model(gp, model, matrix, demands, capacity, vehicles, exact):
    customers, arcs, zero = _mip_data(demands, capacity)
    x = model.addVars(arcs, obj={arc: matrix[arc[0]][arc[1]] for arc in arcs},
                      vtype=gp.GRB.BINARY, name="arc")
    load = model.addVars(customers, lb={i: demands[i] for i in customers}, ub=capacity, name="load")
    order = model.addVars(zero, lb=1, ub=len(zero), name="zero_order")
    model.addConstrs((x.sum(i, "*") == 1 for i in customers), name="customer_out")
    model.addConstrs((x.sum("*", i) == 1 for i in customers), name="customer_in")
    depot_out = x.sum(0, "*")
    model.addConstr(depot_out == x.sum("*", 0), name="depot_balance")
    if exact:
        model.addConstr(depot_out == vehicles, name="exact_fleet")
    else:
        model.addConstr(depot_out <= vehicles, name="fleet_limit")
        minimum = (sum(demands) + capacity - 1) // capacity
        model.addConstr(depot_out >= max(1, minimum), name="fleet_lower_bound")
    model.addConstrs((load[j] >= load[i] + demands[j] - capacity * (1 - x[i, j])
                      for i, j in arcs if i and j), name="load_transition")
    model.addConstrs((order[j] >= order[i] + 1 - len(zero) * (1 - x[i, j])
                      for i in zero for j in zero if i != j), name="zero_order_transition")
    return x, load, order


def _mip_start(x, load, order, demands, previous):
    selected = set()
    for route in previous:
        origin = 0
        running_load = 0
        zero_visits = 0
        for customer in route:
            selected.add((origin, customer))
            running_load += demands[customer]
            load[customer].Start = running_load
            if customer in order:
                zero_visits += 1
                order[customer].Start = zero_visits
            origin = customer
        selected.add((origin, 0))
    for arc, variable in x.items():
        variable.Start = int(arc in selected)


def _mip_routes(values):
    starts = []
    next_stop = {}
    for (origin, target), value in values.items():
        if value > 0.5:
            if origin == 0:
                starts.append(target)
            else:
                next_stop[origin] = target
    routes = []
    visited = set()
    for target in starts:
        route = []
        while target:
            if target in visited:
                raise RuntimeError("Gurobi returned a repeated customer")
            route.append(target)
            visited.add(target)
            target = next_stop[target]
        routes.append(route)
    return routes


def _gurobi(matrix, demands, capacity, vehicles, exact, previous, warm_cost,
            seed, deadline_ns, settings, publish, report, archive):
    try:
        import gurobipy as gp
    except (ImportError, OSError) as exc:
        return _result("unavailable", "gurobipy_import", error=str(exc))

    details = {"solver_version": ".".join(map(str, gp.gurobi.version())), "formulation": MIP_FORMULATION}
    report(**details)
    try:
        with gp.Env(empty=True) as environment:
            environment.setParam("OutputFlag", 0)
            environment.start()
            if exact and len(demands) - 1 < vehicles:
                return _result("infeasible", "fewer_customers_than_vehicles", **details)
            if len(demands) == 1:
                publish([])
                return _result("finished", "empty_instance", bound=0, **details)
            if any(demand > capacity for demand in demands):
                return _result("infeasible", "customer_above_capacity", **details)
            if warm_cost is not None:
                publish(previous)
                details["warm_start"] = "checked_fallback"
            with gp.Model("cvrp", env=environment) as model:
                return _optimize_gurobi(gp, model, matrix, demands, capacity, vehicles, exact,
                                        previous, warm_cost, seed, deadline_ns, settings,
                                        publish, report, archive, details)
    except gp.GurobiError as exc:
        reason = {
            gp.GRB.Error.NO_LICENSE: "gurobi_license_unavailable",
            gp.GRB.Error.SIZE_LIMIT_EXCEEDED: "gurobi_license_size_limit",
        }.get(exc.errno)
        return _result("unavailable" if reason else "error", reason or "gurobi_error",
                       error=str(exc), error_code=exc.errno, **details)


def _optimize_gurobi(gp, model, matrix, demands, capacity, vehicles, exact,
                     previous, warm_cost, seed, deadline_ns, settings,
                     publish, report, archive, details):
    x, load, order = _mip_model(gp, model, matrix, demands, capacity, vehicles, exact)
    model.Params.Threads = 1
    model.Params.Seed = seed % 2_000_000_001
    model.Params.MIPGap = 0
    model.Params.MIPGapAbs = 0
    for name, value in settings.items():
        model.setParam(name, value)
    if warm_cost is not None:
        _mip_start(x, load, order, demands, previous)
        details["warm_start"] = "submitted"
    model.update()
    details.update(model_vars=model.NumVars, model_constraints=model.NumConstrs)
    report(**details)

    best = warm_cost if warm_cost is not None else math.inf
    last_progress = 0
    callback_error = None

    def finite(value):
        return value if math.isfinite(value) and abs(value) < gp.GRB.INFINITY else None

    def checkpoint(active, where):
        nonlocal best, last_progress, callback_error
        now = perf_counter_ns()
        if now >= deadline_ns:
            active.terminate()
            return
        codes = gp.GRB.Callback
        try:
            if where == codes.MIPSOL:
                objective = active.cbGet(codes.MIPSOL_OBJ)
                bound = finite(active.cbGet(codes.MIPSOL_OBJBND))
                if objective < best:
                    publish(_mip_routes(active.cbGetSolution(x)), bound)
                    best = objective
            elif where == codes.MIP and now - last_progress >= 50_000_000:
                bound = finite(active.cbGet(codes.MIP_OBJBND))
                report(bound=bound, gap=_gap(finite(best), bound), nodes=active.cbGet(codes.MIP_NODCNT))
                last_progress = now
        except Exception as exc:
            callback_error = exc
            active.terminate()

    remaining = _left(deadline_ns)
    if not remaining:
        return _result("finished", "deadline_before_search", **details)
    # Permit the solver to hand back its final incumbent and bound before the
    # enclosing process hits the same absolute wall-clock cutoff.
    reserve = min(5_000_000, remaining // 100)
    model.Params.TimeLimit = (remaining - reserve) / 1e9
    model.optimize(checkpoint)
    if callback_error is not None:
        raise callback_error

    bound = finite(model.ObjBound)
    status_code = model.Status
    status_names = {getattr(gp.GRB.Status, name): name.lower() for name in dir(gp.GRB.Status)
                    if name.isupper() and isinstance(getattr(gp.GRB.Status, name), int)}
    reason = status_names.get(status_code, f"status_{status_code}")
    details.update(nodes=model.NodeCount, runtime_s=model.Runtime, solution_count=model.SolCount)
    if model.SolCount:
        details["solver_objective"] = model.ObjVal
        if _left(deadline_ns):
            publish(_mip_routes(model.getAttr("X", x)), bound)
    status = "infeasible" if status_code == gp.GRB.INFEASIBLE else "finished"
    result = _result(status, reason, bound=bound, **details)
    report(reason=reason, bound=bound, gap=_gap(finite(best), bound), **details)
    if archive is not None:
        path = Path(archive)
        model.write(str(path))
        model.write(str(path.with_suffix(".prm")))
    return result
