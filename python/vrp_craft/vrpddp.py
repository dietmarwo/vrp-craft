"""Solve split delivery and pickup routing with Rust and optional HiGHS recombination."""

import argparse
from dataclasses import dataclass
from decimal import Decimal
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

try:
    from ._native import price_vrpddp as _native_price, solve_vrpddp as _native_solve
except ImportError:
    _native_price = _native_solve = None

try:
    from ._native import solve_vrpddp_traced as _native_traced
except ImportError:
    _native_traced = None

_I64_MAX = (1 << 63) - 1
# Search strategies; "classic" is the original search and the default.
STRATEGIES = (
    "classic", "joint", "separate", "dual", "adaptive", "joint_classic", "separate_classic",
    "warm_nn", "warm_tour", "warm_diverse", "warm_split",
    "warm_regret", "warm_restart", "warm_trim", "warm_fast",
    "dual_elite", "population", "population_joint", "population_inherit", "population_relink",
)
_U64_MAX = (1 << 64) - 1
_MASTER_POOL_LIMIT = 16_000
_MASTER_MIN_SECONDS = 0.16
_MASTER_RESTRICT_AT = 5000
_MASTER_RESTRICT_TO = 4000
_PRICING_SEARCH_SHARE = 0.12
_PRICING_SEARCH_SECONDS = 6.0
_PRICING_GENERATION_SHARE = 0.55
_PRICING_COLUMNS = 4000
_PRICING_FIRST_MASTER = 2500
# Pricing stops when no route has a reduced cost below this tolerance.
_PRICING_TOLERANCE = 1e-4


def _integer(value, label, low=0, high=_I64_MAX):
    if type(value) is not int or not low <= value <= high:
        raise ValueError(f"{label} must be an integer between {low} and {high}")
    return value


@dataclass
class _Instance:
    n: int
    capacity: int
    delivery: list[int]
    pickup: list[int]
    distance: list[list[int]]

    def location(self, node):
        return node if node <= self.n else node - self.n

    def detail(self, node):
        customer = self.location(node)
        if node == 0:
            role, delivery, pickup = "depot", 0, 0
        elif node <= self.n:
            role, delivery, pickup = "linehaul", self.delivery[customer - 1], 0
        else:
            role, delivery, pickup = "backhaul", 0, self.pickup[customer - 1]
        return {
            "node_id": node,
            "role": role,
            "customer_id": customer,
            "delivery": delivery,
            "pickup": pickup,
        }


def _instance(data):
    if not isinstance(data, dict):
        raise ValueError("instance must be a JSON object")
    n = _integer(data.get("num_customers"), "num_customers")
    capacity = _integer(data.get("vehicle_capacity"), "vehicle_capacity", 1)
    customers = data.get("customers")
    distance = data.get("distance_matrix")
    if not isinstance(customers, list) or len(customers) != n:
        raise ValueError("num_customers does not match customers length")
    if not isinstance(distance, list) or len(distance) != n + 1:
        raise ValueError("distance_matrix must have num_customers + 1 rows")

    delivery = [0] * n
    pickup = [0] * n
    seen = set()
    for customer in customers:
        if not isinstance(customer, dict):
            raise ValueError("each customer must be a JSON object")
        node = _integer(customer.get("id"), "customer id", 1, n)
        if node in seen:
            raise ValueError(f"duplicate customer id {node}")
        seen.add(node)
        delivery[node - 1] = _integer(customer.get("delivery_demand"), "delivery_demand", high=capacity)
        pickup[node - 1] = _integer(customer.get("pickup_demand"), "pickup_demand", high=capacity)

    for i, row in enumerate(distance):
        if not isinstance(row, list) or len(row) != n + 1:
            raise ValueError(f"distance matrix row {i} has the wrong length")
        for j, value in enumerate(row):
            _integer(value, f"distance[{i}][{j}]")
            if j < i and distance[j][i] != value:
                raise ValueError(f"distance matrix is asymmetric between {i} and {j}")
    return _Instance(n, capacity, delivery, pickup, distance)


def _route_cost(instance, route):
    if not isinstance(route, (list, tuple)) or not route:
        raise ValueError("routes must contain at least one service")
    n = instance.n
    for node in route:
        _integer(node, "service id", 1, 2 * n)
    if len(set(route)) != len(route):
        raise ValueError("a service occurs more than once on the same route")
    load = sum(instance.delivery[node - 1] for node in route if node <= n)
    if load > instance.capacity:
        raise ValueError("route starts above capacity")
    previous, total = 0, 0
    for node in route:
        if node <= n:
            if previous == n + node:
                raise ValueError("a pickup immediately precedes its own delivery")
            load -= instance.delivery[node - 1]
        else:
            load += instance.pickup[node - n - 1]
        if not 0 <= load <= instance.capacity:
            raise ValueError(f"route load is outside capacity after service {node}")
        total += instance.distance[instance.location(previous)][instance.location(node)]
        previous = node
    total += instance.distance[instance.location(previous)][0]
    return _integer(total, "route cost")


def _encode_solution(instance, routes):
    seen = set()
    wrapped, detailed = [], []
    total = 0
    for route in routes:
        total += _route_cost(instance, route)
        if seen.intersection(route):
            raise ValueError("a service occurs on more than one route")
        seen.update(route)
        wrapped.append([0, *route, 0])
        detailed.append([instance.detail(node) for node in wrapped[-1]])
    if len(seen) != 2 * instance.n:
        raise ValueError("routes do not cover every expanded service")
    return {
        "objective_value": _integer(total, "objective_value"),
        "routes": wrapped,
        "routes_detailed": detailed,
    }


def _check_solution(instance, solution, *, warm=False):
    if not isinstance(solution, dict):
        raise ValueError("solution must be a JSON object")
    routes = solution.get("routes")
    if not isinstance(routes, list):
        raise ValueError("solution requires a routes array")
    unwrapped = []
    for route in routes:
        if (
            not isinstance(route, list)
            or len(route) < 3
            or type(route[0]) is not int
            or type(route[-1]) is not int
            or route[0] != 0
            or route[-1] != 0
        ):
            raise ValueError("routes must be depot-wrapped and contain at least one service")
        unwrapped.append(route[1:-1])
    checked = _encode_solution(instance, unwrapped)
    if not warm or "objective_value" in solution:
        value = solution.get("objective_value")
        if warm and type(value) is float and value.is_integer():
            value = int(value)
        if warm and isinstance(value, Decimal) and value.is_finite():
            if value == checked["objective_value"]:
                value = checked["objective_value"]
        value = _integer(value, "objective_value")
        if value != checked["objective_value"]:
            raise ValueError("objective_value disagrees with the supplied distances")
    if not warm or "routes_detailed" in solution:
        supplied = solution.get("routes_detailed")
        expected = checked["routes_detailed"]
        if not isinstance(supplied, list) or len(supplied) != len(expected):
            raise ValueError("routes_detailed has the wrong number of routes")
        for actual_route, expected_route in zip(supplied, expected):
            if not isinstance(actual_route, list) or len(actual_route) != len(expected_route):
                raise ValueError("routes_detailed has the wrong number of stops")
            for actual, stop in zip(actual_route, expected_route):
                if not isinstance(actual, dict) or any(
                    type(actual.get(key)) is not type(value) or actual[key] != value
                    for key, value in stop.items()
                ):
                    raise ValueError("routes_detailed disagrees with a route or customer demand")
    return checked


def encode_routes(instance, routes, *, joint=False):
    """Check unwrapped activity IDs and return a complete service witness.

    For joint routes each customer denotes delivery followed by pickup.
    Separate routes carry service IDs. Normalize adjacent pickup then delivery
    at the same customer before checking every original load and cost.
    """
    data = _instance(instance)
    expanded = []
    for route in routes:
        ids = [_integer(i, "activity", 1, data.n if joint else 2 * data.n) for i in route]
        if joint:
            ids = [node for i in ids for node in (i, data.n + i)]
        else:
            for i in range(len(ids) - 1):
                if ids[i] == ids[i + 1] + data.n:
                    ids[i], ids[i + 1] = ids[i + 1], ids[i]
        expanded.append(ids)
    return _encode_solution(data, expanded)


def validate_solution(instance, solution):
    """Return the recomputed integer cost, or raise ValueError for an invalid answer."""
    return _check_solution(_instance(instance), solution)["objective_value"]


def _binary_path(binary):
    if binary is not None:
        path = Path(binary).expanduser()
        if path.is_file():
            return str(path.resolve())
        found = shutil.which(os.fspath(binary))
        if found:
            return found
        raise FileNotFoundError(f"VRPDDP executable not found: {binary}")

    package = Path(__file__).resolve().parent
    packaged = package.name == "vrp_craft"
    root = package.parent.parent if packaged else package.parent
    executable = "vrpddp.exe" if os.name == "nt" else "vrpddp"
    for profile in ("release", "debug"):
        candidate = root / "target" / profile / executable
        if candidate.is_file():
            return str(candidate)
    if not packaged:
        found = shutil.which(executable)
        if found:
            return found
    raise FileNotFoundError("VRPDDP executable not found. Build with cargo build --release --bin vrpddp or pass --binary.")


def _run_cli(instance, binary, warm, options, deadline, margin, need_pool):
    with tempfile.TemporaryDirectory(prefix="vrpddp-") as directory:
        directory = Path(directory)
        stats_path = directory / "stats.json"
        pool_path = directory / "pool.json"
        command = [
            _binary_path(binary), "--stats", str(stats_path),
            "--workers", str(options["workers"]), "--seed", str(options["seed"]),
            "--pool-limit", str(options["pool_limit"]),
        ]
        if need_pool:
            command.extend(["--pool", str(pool_path)])
        if warm is not None:
            warm_path = directory / "warm.json"
            warm_path.write_text(json.dumps(warm), encoding="utf-8")
            command.extend(["--warm-start", str(warm_path)])
        if options["iterations"] is not None:
            command.extend(["--iterations", str(options["iterations"])])
        if not options["cooperate"]:
            command.append("--no-cooperate")

        request = json.dumps({
            "num_customers": instance.n,
            "vehicle_capacity": instance.capacity,
            "customers": [
                {"id": node, "delivery_demand": delivery, "pickup_demand": pickup}
                for node, (delivery, pickup) in enumerate(zip(instance.delivery, instance.pickup), 1)
            ],
            "distance_matrix": instance.distance,
        }, separators=(",", ":"))
        if deadline is None:
            command.append("--no-time-limit")
            timeout = None
        else:
            time_limit = min(options["time_limit"], deadline - time.monotonic() - margin)
            if time_limit <= 0:
                raise subprocess.TimeoutExpired(command, 0)
            command.extend(["--time-limit", str(time_limit)])
            timeout = max(0, deadline - time.monotonic() - margin / 2)
        process = subprocess.run(command, input=request, capture_output=True, text=True, timeout=timeout, check=False)
        if process.returncode:
            raise RuntimeError(process.stderr.strip() or f"vrpddp exited with status {process.returncode}")
        checked = _check_solution(instance, json.loads(process.stdout))
        stats = json.loads(stats_path.read_text(encoding="utf-8"))
        if stats["cost"] != checked["objective_value"]:
            raise RuntimeError("Rust statistics disagree with the validated objective")
        pool = json.loads(pool_path.read_text(encoding="utf-8")) if need_pool else []
        return checked, pool, stats


def _run_native(instance, warm, options):
    warm_routes = None if warm is None else [route[1:-1] for route in warm["routes"]]
    args = (instance.capacity, instance.delivery, instance.pickup, instance.distance)
    if options["strategy"] == "classic":
        legacy = {key: value for key, value in options.items() if key != "strategy"}
        routes, cost, pool, iterations, accepted, improvements = _native_solve(
            *args, **legacy, warm_routes=warm_routes,
        )
        traces = []
    else:
        routes, cost, pool, iterations, accepted, improvements, traces = _native_traced(
            *args, **options, warm_routes=warm_routes,
        )
    solution = _encode_solution(instance, routes)
    if cost != solution["objective_value"]:
        raise RuntimeError("Rust objective disagrees with the validated routes")
    return solution, pool, {
        **({"ils_workers": traces} if traces else {}),
        "iterations": iterations,
        "accepted": accepted,
        "improvements": improvements,
        "pool_size": len(pool),
    }


def _recombine(instance, incumbent, pool, deadline, stats=None):
    if deadline - time.monotonic() < _MASTER_MIN_SECONDS:
        return None, "skipped"
    columns = {}
    incumbent_routes = [route[1:-1] for route in incumbent["routes"]]
    try:
        for route in incumbent_routes + list(pool):
            if time.monotonic() >= deadline:
                return None, "time_limit"
            cost = _route_cost(instance, route)
            key = tuple(sorted(route))
            current = columns.get(key)
            if current is None or cost < current[0]:
                columns[key] = (cost, route)
    except (TypeError, ValueError):
        return None, "rejected"
    if len(columns) <= len(incumbent_routes):
        return None, "skipped"
    if max(cost for cost, _ in columns.values()) * (2 * instance.n) > (1 << 53):
        return None, "skipped"
    by_key = {key: index for index, key in enumerate(columns)}
    start = [by_key[tuple(sorted(route))] for route in incumbent_routes]
    columns = list(columns.values())
    if stats is not None:
        stats["master_columns"] = len(columns)
    request = json.dumps({
        "columns": columns, "rows": 2 * instance.n, "start": start,
    }, separators=(",", ":"))
    available = deadline - time.monotonic()
    if available < _MASTER_MIN_SECONDS:
        return None, "skipped"
    env = dict(os.environ)
    for name in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"):
        env[name] = "1"
    try:
        process = subprocess.run(
            [sys.executable, __file__, "_master_worker", str(deadline)],
            input=request, capture_output=True, text=True, env=env,
            timeout=available, check=False,
        )
        if process.returncode:
            return None, "rejected"
        response = json.loads(process.stdout)
        if stats is not None:
            stats.update(response.get("stats", {}))
        status = response["status"]
        if status not in {"unavailable", "rejected", "optimal", "time_limit", "feasible"}:
            return None, "rejected"
        if "columns" not in response:
            return None, status
        selected = response["columns"]
        for index in selected:
            _integer(index, "master column index", high=len(columns) - 1)
        return _encode_solution(instance, [columns[index][1] for index in selected]), status
    except subprocess.TimeoutExpired:
        return None, "time_limit"
    except (OSError, TypeError, KeyError, ValueError):
        return None, "rejected"


def _pricing_supported(instance):
    """True when the native extension can price this instance exactly."""
    if _native_price is None:
        return False
    probe = _native_price(
        instance.capacity, instance.delivery, instance.pickup, instance.distance,
        [0.0] * (2 * instance.n), limit=0, node_limit=0, time_limit=0.0,
    )
    return probe is not None


def _generate(instance, incumbent, pool, deadline, workers, stats):
    """Column generation with exact pricing, then an integer master, in a bounded child."""
    available = deadline - time.monotonic()
    if available < 4 * _MASTER_MIN_SECONDS:
        return None, "skipped"
    columns = {}
    incumbent_routes = [route[1:-1] for route in incumbent["routes"]]
    try:
        for route in incumbent_routes + list(pool):
            cost = _route_cost(instance, route)
            key = tuple(sorted(route))
            if key not in columns or cost < columns[key][0]:
                columns[key] = (cost, route)
    except (TypeError, ValueError):
        return None, "rejected"
    request = json.dumps({
        "capacity": instance.capacity, "delivery": instance.delivery, "pickup": instance.pickup,
        "distance": instance.distance, "columns": list(columns.values()),
        "start": incumbent_routes, "workers": workers,
    }, separators=(",", ":"))
    env = dict(os.environ)
    for name in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"):
        env[name] = "1"
    available = deadline - time.monotonic()
    try:
        process = subprocess.run(
            [sys.executable, __file__, "_pricing_worker", str(deadline)],
            input=request, capture_output=True, text=True, env=env,
            timeout=max(0.0, available), check=False,
        )
        if process.returncode:
            return None, "rejected"
        response = json.loads(process.stdout.rstrip().split("\n")[-1])
        stats.update(response.get("stats", {}))
        status = response["status"]
        if status not in {"unavailable", "rejected", "optimal", "time_limit", "feasible"}:
            return None, "rejected"
        if "routes" not in response:
            return None, status
        return _encode_solution(instance, response["routes"]), status
    except subprocess.TimeoutExpired as exc:
        # A later integer master can outlive its time budget. Use only a
        # complete line and recheck the routes. Never inherit a proof here.
        output = exc.stdout or b""
        if isinstance(output, str):
            output = output.encode()
        for line in reversed(output.split(b"\n")[:-1]):
            try:
                routes = json.loads(line)["checkpoint"]
                result = _encode_solution(instance, routes)
            except (TypeError, ValueError, KeyError, IndexError, OverflowError):
                continue
            if result["objective_value"] < incumbent["objective_value"]:
                stats["pricing_status"] = "time_limit"
                stats["pricing_checkpoint"] = True
                return result, "time_limit"
        return None, "time_limit"
    except (OSError, TypeError, KeyError, ValueError):
        return None, "rejected"


def _pricing_worker(deadline, checkpoint=None):
    """Solve the route linear program over all routes, then integer masters of growing size."""
    try:
        import highspy
    except ImportError:
        return {"status": "unavailable"}
    # This file runs as a script here, so import the extension through its package.
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
    try:
        from vrp_craft._native import price_vrpddp as price
    except ImportError:
        return {"status": "unavailable"}
    started = time.monotonic()
    request = json.load(sys.stdin)
    data = (request["capacity"], request["delivery"], request["pickup"], request["distance"])
    rows = 2 * len(request["delivery"])
    workers = request["workers"]
    ok = highspy.HighsStatus.kOk
    columns = {tuple(sorted(route)): (cost, route) for cost, route in request["columns"]}
    order = list(columns)
    index = {key: position for position, key in enumerate(order)}
    start = [tuple(sorted(route)) for route in request["start"]]
    best = [columns[key][1] for key in start]
    upper = sum(columns[key][0] for key in start)
    stats = {"pricing_iterations": 0, "pricing_status": "time_limit", "lower_bound": None}

    instance = _Instance(rows // 2, *data)

    def checked_cover(chosen):
        cover, served, total = [], set(), 0
        try:
            for key in chosen:
                expected, route = columns[key]
                cost = _route_cost(instance, route)
                if cost != expected or served.intersection(route):
                    return None
                served.update(route)
                total += cost
                cover.append(route)
        except ValueError:
            return None
        if len(served) == rows:
            return total, cover
        return None

    if checked_cover(start) is None:
        return {"status": "rejected", "stats": stats}

    def model(keys, binary):
        solver = highspy.Highs()
        limit = 1.0 if binary else highspy.kHighsInf
        for name, value in (("output_flag", False), ("threads", 1), ("mip_rel_gap", 0.0), ("mip_abs_gap", 0.5)):
            if solver.setOptionValue(name, value) != ok:
                raise RuntimeError(f"cannot set HiGHS option {name}")
        if solver.addRows(rows, [1.0] * rows, [1.0] * rows, 0, [], [], []) != ok:
            raise RuntimeError("cannot create HiGHS coverage rows")
        add(solver, keys, limit)
        return solver

    def add(solver, keys, limit=highspy.kHighsInf):
        starts, indices, costs = [], [], []
        for key in keys:
            starts.append(len(indices))
            costs.append(columns[key][0])
            indices.extend(node - 1 for node in key)
        count = len(keys)
        if count and solver.addCols(
            count, costs, [0.0] * count, [limit] * count, len(indices), starts, indices, [1.0] * len(indices)
        ) != ok:
            raise RuntimeError("cannot create HiGHS route columns")

    def merge(routes, costs, solver=None):
        """Add new routes and cheaper orderings. Returns how many changed the model."""
        fresh, cheaper = [], 0
        for route, cost in zip(routes, costs):
            key = tuple(sorted(route))
            if key not in columns:
                columns[key] = (cost, route)
                index[key] = len(order)
                order.append(key)
                fresh.append(key)
            elif cost < columns[key][0]:
                columns[key] = (cost, route)
                cheaper += 1
                if solver is not None and solver.changeColCost(index[key], float(cost)) != ok:
                    raise RuntimeError("cannot update a HiGHS route cost")
        if solver is not None:
            add(solver, fresh)
        return len(fresh) + cheaper

    # Column generation. Pricing is exact, so when it finds no route below zero
    # the linear program is solved over every feasible route.
    generation_end = started + _PRICING_GENERATION_SHARE * (deadline - started)
    relaxation = model(order, False)
    value, prices, converged = None, None, False
    last_pricing, last_truncated = 0.0, False
    while True:
        remaining = generation_end - time.monotonic()
        # A truncated pass cannot be the converging one. When the next pass
        # would get less time than the last one took, keep that time for the
        # integer masters instead of starting a pass that cannot finish.
        if (
            remaining <= 0.05
            or (last_truncated and remaining <= last_pricing)
            or relaxation.setOptionValue("time_limit", remaining) != ok
        ):
            break
        if relaxation.run() == highspy.HighsStatus.kError:
            return {"status": "rejected", "stats": stats}
        if relaxation.getModelStatus() != highspy.HighsModelStatus.kOptimal:
            break
        solution = relaxation.getSolution()
        if (
            not solution.dual_valid
            or len(solution.row_dual) != rows
            or not all(math.isfinite(price_) for price_ in solution.row_dual)
        ):
            break
        value, prices = relaxation.getInfo().objective_function_value, list(solution.row_dual)
        remaining = generation_end - time.monotonic()
        if remaining <= 0.05:
            break
        pricing_started = time.monotonic()
        priced = price(
            *data, prices, threshold=-_PRICING_TOLERANCE, limit=_PRICING_COLUMNS,
            workers=workers, time_limit=remaining,
        )
        last_pricing = time.monotonic() - pricing_started
        if priced is None:
            return {"status": "unavailable", "stats": stats}
        stats["pricing_iterations"] += 1
        routes, costs, _, _, truncated, complete = priced
        last_truncated = truncated
        if not merge(routes, costs, relaxation):
            # An unchanged column below the cutoff still violates the
            # tolerance used to certify the bound, even if due to rounding.
            converged = complete and not truncated and not routes
            break
    stats["pricing_columns"] = len(order)
    stats["pricing_elapsed_seconds"] = time.monotonic() - started
    if value is not None:
        stats["lp_value"] = value
    # No solution has more routes than services. With every reduced cost at
    # least -tolerance, a solution costs at least the linear value minus that
    # many tolerances. The same allowance widens the gap for exact masters.
    allowance = rows * _PRICING_TOLERANCE + 1e-6
    if converged:
        # A complete pricing pass checks the final row prices. Bound the
        # rounding error in accumulating each route's costs and prices,
        # then allow for up to one route per service.
        # Native pricing admits arc distances of at most 1,000,000.
        magnitude = (rows + 1) * (1_000_000 + max(map(abs, prices), default=0))
        allowance += rows * (2 * rows + 1) * math.ulp(magnitude)
        if math.isfinite(value) and math.isfinite(allowance):
            dual_value = math.fsum(prices)
            if abs(dual_value - value) <= allowance:
                certified_value = min(math.nextafter(dual_value, -math.inf), value)
                rounded = math.nextafter(certified_value - allowance, -math.inf)
                if math.isfinite(rounded):
                    bound = math.ceil(rounded)
                    if bound <= upper:
                        stats["lower_bound"] = bound
        converged = stats["lower_bound"] is not None
    if converged:
        stats["pricing_status"] = "converged"
        if stats["lower_bound"] == upper:
            return {"status": "optimal", "routes": best, "stats": stats}

        if solution.value_valid:
            values = solution.col_value
            if len(values) == len(order) and all(
                math.isfinite(x) and min(abs(x), abs(x - 1)) <= 1e-8 for x in values
            ):
                candidate = checked_cover(key for key, x in zip(order, values) if x > 0.5)
                if candidate is not None:
                    if candidate[0] < stats["lower_bound"]:
                        stats.update(lower_bound=None, pricing_status="inconsistent")
                        return {"status": "feasible", "routes": candidate[1], "stats": stats}
                    if candidate[0] == stats["lower_bound"]:
                        return {"status": "optimal", "routes": candidate[1], "stats": stats}

    # Integer masters. A route can be part of a better solution only if its
    # reduced cost is at most the gap, so a master that holds every such route
    # is exact. Smaller masters are tried first because they solve faster.
    label, size = "feasible", _PRICING_FIRST_MASTER
    while prices is not None:
        remaining = deadline - time.monotonic() - 0.15
        if remaining <= 0.2:
            label = "time_limit"
            break
        exact = False
        if converged:
            gap = math.nextafter(upper - 1 - certified_value + allowance, math.inf)
            priced = price(*data, prices, threshold=gap, limit=size, workers=workers, time_limit=remaining / 2)
            if priced is None:
                break
            routes, costs, _, _, truncated, complete = priced
            merge(routes, costs)
            exact = complete and not truncated
        if exact:
            active = {tuple(sorted(route)) for route in routes}
        else:
            reduced = {key: columns[key][0] - sum(prices[node - 1] for node in key) for key in order}
            active = set(sorted(order, key=reduced.__getitem__)[:size])
        active.update(tuple(sorted(route)) for route in best)
        active = list(active)
        master = model(active, True)
        count = len(active)
        if master.changeColsIntegrality(count, list(range(count)), [1] * count) != ok:
            return {"status": "rejected", "stats": stats}
        position = {key: offset for offset, key in enumerate(active)}
        warm = highspy.HighsSolution()
        values = [0.0] * count
        for route in best:
            values[position[tuple(sorted(route))]] = 1.0
        warm.col_value = values
        warm.value_valid = True
        remaining = deadline - time.monotonic() - 0.15
        if remaining <= 0.1 or master.setSolution(warm) != ok or master.setOptionValue("time_limit", remaining) != ok:
            label = "time_limit"
            break
        if master.run() == highspy.HighsStatus.kError:
            return {"status": "rejected", "stats": stats}
        stats["master_active_columns"] = count
        solved = master.getModelStatus() == highspy.HighsModelStatus.kOptimal
        solution = master.getSolution()
        if not solution.value_valid:
            # Solver status alone cannot certify the previous incumbent.
            label = "feasible" if solved else "time_limit"
            break
        values = solution.col_value
        if len(values) != count or any(min(abs(x), abs(x - 1)) > 1e-6 or not math.isfinite(x) for x in values):
            return {"status": "rejected", "stats": stats}
        candidate = checked_cover(key for key, x in zip(active, values) if x > 0.5)
        if candidate is None:
            break
        total = candidate[0]
        if stats["lower_bound"] is not None and total < stats["lower_bound"]:
            stats.update(lower_bound=None, pricing_status="inconsistent")
            return {"status": "feasible", "routes": candidate[1], "stats": stats}
        if solved:
            objective = master.getInfo().objective_function_value
            # Stale model metadata cannot prove optimality. Keep a valid
            # improved cover even when no proof is available.
            if total > upper or not math.isfinite(objective) or abs(total - objective) > 1e-5:
                if total < upper:
                    upper, best = candidate
                    if upper == stats["lower_bound"]:
                        return {"status": "optimal", "routes": best, "stats": stats}
                break
        if total < upper:
            upper, best = candidate
            if upper == stats["lower_bound"]:
                return {"status": "optimal", "routes": best, "stats": stats}
            if checkpoint is not None and solved and not exact:
                checkpoint(best)
        if not solved:
            label = "time_limit"
            break
        if exact:
            label = "optimal"
            break
        if count >= len(order) and not converged:
            break
        size *= 2
    return {"status": label, "routes": best, "stats": stats}


def _highs_model(highspy, columns, rows):
    solver = highspy.Highs()
    ok = highspy.HighsStatus.kOk
    for key, value in (("output_flag", False), ("threads", 1), ("mip_rel_gap", 0.0), ("mip_abs_gap", 0.0)):
        if solver.setOptionValue(key, value) != ok:
            raise RuntimeError(f"cannot set HiGHS option {key}")
    starts, indices, costs = [0], [], []
    for cost, route in columns:
        costs.append(cost)
        indices.extend(node - 1 for node in route)
        starts.append(len(indices))
    count = len(columns)
    if solver.addRows(rows, [1.] * rows, [1.] * rows, 0, [], [], []) != ok:
        raise RuntimeError("cannot create HiGHS coverage rows")
    if solver.addCols(count, costs, [0.] * count, [1.] * count, len(indices), starts, indices, [1.] * len(indices)) != ok:
        raise RuntimeError("cannot create HiGHS route columns")
    return solver


def _restrict_columns(highspy, columns, rows, warm, deadline, stats):
    available = deadline - time.monotonic()
    if len(columns) < _MASTER_RESTRICT_AT or available < 0.70:
        return None, False, False
    started = time.monotonic()
    solver = _highs_model(highspy, columns, rows)
    lp_budget = min(1.8, 0.42 * available) - (time.monotonic() - started)
    if lp_budget <= 0 or solver.setOptionValue("time_limit", lp_budget) != highspy.HighsStatus.kOk:
        return None, False, False
    status = solver.run()
    stats["master_lp_elapsed_seconds"] = time.monotonic() - started
    if status == highspy.HighsStatus.kError:
        return None, False, False
    result = solver.getSolution()
    dual = result.row_dual
    if not result.dual_valid or len(dual) != rows or not all(math.isfinite(value) for value in dual):
        return None, False, False

    # Any row prices give a dual bound once the negative reduced costs of
    # bounded route variables are included. Use integer arithmetic so rounding
    # cannot turn a potentially improving route into a certified exclusion.
    scale = 1_000_000
    prices = [round(value * scale) for value in dual]
    reduced = [cost * scale - sum(prices[node - 1] for node in route) for cost, route in columns]
    bound = sum(prices) + sum(min(0, value) for value in reduced)
    stats["master_lp_bound"] = bound / scale
    target = (sum(columns[index][0] for index in warm) - 1) * scale
    if bound > target:
        return None, False, True

    warm = set(warm)
    eligible = [index for index, value in enumerate(reduced) if index in warm or bound + max(0, value) <= target]
    original_count = len(eligible)
    if original_count > _MASTER_RESTRICT_TO:
        # Always retain the known integer solution and the LP support.
        support = {index for index, value in enumerate(result.col_value) if value > 1e-8}
        required = warm | support.intersection(eligible)
        prioritized = sorted((index for index in eligible if index not in required), key=reduced.__getitem__)
        eligible = sorted(required | set(prioritized[: max(0, _MASTER_RESTRICT_TO - len(required))]))
    return eligible, len(eligible) < original_count, False


def _master_worker(deadline):
    try:
        import highspy
    except ImportError:
        return {"status": "unavailable"}
    request = json.load(sys.stdin)
    if time.monotonic() >= deadline:
        return {"status": "time_limit"}
    columns, rows, warm = request["columns"], request["rows"], request["start"]
    stats = {}
    active, restricted, certified = _restrict_columns(highspy, columns, rows, warm, deadline, stats)
    if certified:
        return {"status": "optimal", "columns": warm, "stats": stats}
    if active is None:
        active = list(range(len(columns)))
    stats["master_active_columns"] = len(active)
    position = {index: offset for offset, index in enumerate(active)}
    if deadline - time.monotonic() < 0.05:
        return {"status": "time_limit", "stats": stats}
    solver = _highs_model(highspy, [columns[index] for index in active], rows)
    ok = highspy.HighsStatus.kOk
    count = len(active)
    if solver.changeColsIntegrality(count, list(range(count)), [1] * count) != ok:
        return {"status": "rejected"}
    values = [0.] * count
    for index in warm:
        values[position[index]] = 1.
    start = highspy.HighsSolution()
    start.col_value = values
    start.value_valid = True
    if solver.setSolution(start) != ok:
        return {"status": "rejected"}

    remaining = deadline - time.monotonic()
    remaining -= min(0.10, remaining / 4)
    if remaining <= 0:
        return {"status": "time_limit", "stats": stats}
    if solver.setOptionValue("time_limit", remaining) != ok:
        return {"status": "rejected"}
    if solver.run() == highspy.HighsStatus.kError:
        return {"status": "rejected"}
    status = solver.getModelStatus()
    if status == highspy.HighsModelStatus.kOptimal and not restricted:
        label = "optimal"
    elif status == highspy.HighsModelStatus.kTimeLimit:
        label = "time_limit"
    else:
        label = "feasible"
    solution = solver.getSolution()
    if not solution.value_valid:
        return {"status": "time_limit" if label == "time_limit" else "rejected", "stats": stats}
    values = solution.col_value
    if len(values) != count or any(min(abs(value), abs(value - 1)) > 1e-6 or not math.isfinite(value) for value in values):
        return {"status": "rejected"}
    return {"status": label, "columns": [index for index, value in zip(active, values) if value > 0.5], "stats": stats}


def _time_limit(value):
    if value is None:
        return None
    if type(value) not in (int, float) or not 0 <= value < 1 << 63:
        raise ValueError("time_limit must be a finite nonnegative number")
    return float(value)


def solve(
    instance, *, time_limit=1.0, workers=1, seed=0, binary=None, warm_start=None,
    master=False, iterations=None, cooperate=True, pool_limit=None, stats=None,
    pricing=False, strategy="classic",
):
    """Return a verified solution dict for an instance loaded from matrix JSON.

    time_limit is a wall-clock budget in seconds. Set it to None and provide
    iterations to use a fixed budget per worker. Enable master to recombine
    feasible routes with optional highspy. Supply a dict as stats to receive
    the native search counts, the master status and the final objective.

    The classic strategy preserves the original search. Joint and separate
    use one ILS worker. Dual, adaptive, joint_classic and separate_classic use exactly
    two independent workers. The latter two retain a classic search worker.
    Dual_elite uses two ILS workers with checked elite exchange.
    Warm strategies construct checked starts for both ILS workers. Warm_restart,
    warm_trim and warm_fast also rebuild starts after stagnation.
    Population pairs separate ILS with a split-aware population search.
    Population_joint keeps the joint ILS trajectory instead.
    Population_inherit and population_relink are diagnostic stages without
    exact repair. The former also omits path relinking.
    Non-classic strategies need the in-process extension.

    Enable pricing, together with master, on instances whose routes hold few
    services. The master then generates routes with exact pricing until the
    linear program over all routes is solved, reports its value as
    lower_bound in stats, and solves integer masters over the routes of
    lowest reduced cost. A master status of "optimal" then certifies the
    answer. Pricing needs a time limit, the native extension and highspy.
    Where it does not apply, the plain master runs.
    """
    started = time.monotonic()
    time_limit = _time_limit(time_limit)
    deadline = None if time_limit is None else started + time_limit
    iterations = None if iterations is None else _integer(iterations, "iterations", high=_U64_MAX)
    if deadline is None and iterations in (None, _U64_MAX):
        raise ValueError("a finite iteration limit or a time limit is required")
    workers = _integer(workers, "workers", 1, sys.maxsize)
    seed = _integer(seed, "seed", high=_U64_MAX)
    if pool_limit is not None:
        pool_limit = _integer(pool_limit, "pool_limit", high=sys.maxsize)
    if not isinstance(strategy, str) or strategy not in STRATEGIES:
        raise ValueError(f"unknown search strategy {strategy!r}; choose one of {', '.join(STRATEGIES)}")
    if strategy != "classic":
        required = 1 if strategy in ("joint", "separate") else 2
        if workers != required:
            raise ValueError(f"{strategy} requires workers={required}")
        if binary is not None or _native_solve is None or _native_traced is None:
            raise ValueError(f"{strategy} requires the in-process Rust extension")
    if pricing and (not master or deadline is None):
        raise ValueError("pricing requires master=True and a time limit")
    data = _instance(instance)
    fallback = _encode_solution(data, [(i, data.n + i) for i in range(1, data.n + 1)])
    warm = None if warm_start is None else _check_solution(data, warm_start, warm=True)
    best = warm if warm is not None and warm["objective_value"] < fallback["objective_value"] else fallback

    margin = 0.0 if deadline is None else min(0.20, time_limit * 0.035)
    reserve = 0.0 if not master or time_limit is None else min(8.0, time_limit * 0.22)
    use_master = master and (deadline is None or reserve >= _MASTER_MIN_SECONDS)
    # Exact pricing builds its own routes, so the native search only has to
    # supply a start. Most of the time goes to the linear and integer masters.
    use_pricing = bool(pricing) and use_master and binary is None and _pricing_supported(data)
    if use_pricing:
        search = min(_PRICING_SEARCH_SECONDS, max(0.25, _PRICING_SEARCH_SHARE * time_limit))
        reserve = max(reserve, time_limit - margin - search)
    if pool_limit is None:
        pool_limit = _MASTER_POOL_LIMIT if use_master else 0
    info = {
        "iterations": 0, "accepted": 0, "improvements": 0, "pool_size": len(best["routes"]),
        "rust_status": "skipped", "master_cost": None, "master_elapsed_seconds": 0.0,
        "master_status": "skipped" if master else "disabled",
        "pricing_status": ("skipped" if use_pricing else "unsupported") if pricing else "disabled",
    }
    pool = []
    if iterations != 0 and best["objective_value"] > 0:
        native_time = None if deadline is None else max(0.0, deadline - time.monotonic() - margin - (reserve if use_master else 0.0))
        if native_time is None or native_time > 0.0:
            options = {
                "time_limit": native_time, "workers": workers, "seed": seed,
                "iterations": iterations, "cooperate": cooperate, "pool_limit": pool_limit,
                "strategy": strategy,
            }
            try:
                if binary is None and _native_solve is not None:
                    result, pool, native_stats = _run_native(data, warm, options)
                else:
                    native_deadline = None if deadline is None else deadline - (reserve if use_master else 0.0)
                    result, pool, native_stats = _run_cli(data, binary, warm, options, native_deadline, margin, use_master)
                info.update(native_stats)
                info["rust_status"] = "completed"
                if result["objective_value"] <= best["objective_value"]:
                    best = result
            except subprocess.TimeoutExpired:
                info["rust_status"] = "time_limit"
    info["rust_cost"] = best["objective_value"]

    if use_master and pool and best["objective_value"] > 0:
        master_started = time.monotonic()
        master_deadline = master_started + 1.0 if deadline is None else deadline - margin
        candidate = None
        if use_pricing:
            candidate, info["master_status"] = _generate(data, best, pool, master_deadline, workers, info)
            if info["master_status"] == "unavailable":
                # No highspy or no extension in the child. The plain master reports the same.
                use_pricing, info["pricing_status"] = False, "unavailable"
        if not use_pricing:
            candidate, info["master_status"] = _recombine(data, best, pool, master_deadline, stats=info)
        info["master_elapsed_seconds"] = time.monotonic() - master_started
        if candidate is not None:
            info["master_cost"] = candidate["objective_value"]
            if candidate["objective_value"] < best["objective_value"]:
                best = candidate
    info["cost"] = best["objective_value"]
    info["elapsed_seconds"] = time.monotonic() - started
    if stats is not None:
        # A caller may reuse the same mapping for multiple solves.
        for field in ("lower_bound", "lp_value", "pricing_checkpoint", "pricing_columns",
                      "pricing_iterations", "pricing_elapsed_seconds", "master_active_columns"):
            if field not in info:
                stats.pop(field, None)
        stats.update(info)
    return best


def solve_cooperative(
    instance, *, time_limit=1.0, workers=2, seed=530, warm_start=None, pool_limit=12_000,
    stats=None, profile="standard", restricted_repair=True,
):
    """Search in epochs with checked warm starts and optional HiGHS route recombination.

    With two workers, alternate dual ILS and classic search. With one worker,
    use classic search. The current native extension enables elite exchange
    between the two ILS workers. Older extensions retain the supplied dual
    warm start as a safety incumbent. The standard profile uses the original
    search, recombination, pricing and repair schedule. The extended profile
    adds short-route enumeration for high demand, complementary pricing and
    8–24 route repair when at least eight routes exist. The adaptive profile
    allocates time from measured search gains and uses workload and pool
    progress to schedule HiGHS recombination, pricing and restricted repair.
    The search profile uses the adaptive search allocation with no master,
    pricing or repair. Set restricted_repair=False to return the separate
    repair slice to search without disabling the shared master.
    Provide a dict in stats to collect work counts, phase
    timings and checked incumbent costs.
    """
    from .vrpddp_coop import solve

    return solve(
        instance, time_limit=time_limit, workers=workers, seed=seed,
        warm_start=warm_start, pool_limit=pool_limit, stats=stats, profile=profile,
        restricted_repair=restricted_repair,
    )


def _read_json(path, *, warm=False):
    options = {"parse_float": Decimal} if warm else {}
    if path == "-":
        return json.load(sys.stdin, **options)
    with open(path, encoding="utf-8") as handle:
        return json.load(handle, **options)


def _write_json(path, value):
    if path == "-":
        json.dump(value, sys.stdout, separators=(",", ":"))
        sys.stdout.write("\n")
        return
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(value, handle, separators=(",", ":"))
        handle.write("\n")


def main(argv=None):
    """Read an instance and write checker-compatible JSON."""
    started = time.monotonic()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--instance", default="-")
    parser.add_argument("--output", default="-")
    budget = parser.add_mutually_exclusive_group()
    budget.add_argument("--time-limit", type=float, default=1.0)
    budget.add_argument("--no-time-limit", action="store_true")
    parser.add_argument("--workers", type=int, default=1)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--iterations", type=int)
    parser.add_argument("--strategy", choices=STRATEGIES, default="classic",
                        help="dual, adaptive, hybrid, dual_elite, warm and population strategies "
                             "need --workers 2")
    parser.add_argument("--no-cooperate", action="store_true")
    parser.add_argument("--binary")
    parser.add_argument("--warm-start")
    parser.add_argument("--stats")
    parser.add_argument("--master", action="store_true")
    parser.add_argument("--pricing", action="store_true")
    parser.add_argument("--pool-limit", type=int)
    args = parser.parse_args(argv)
    if args.instance == args.warm_start == "-":
        parser.error("instance and warm start cannot both use stdin")
    if args.output == args.stats:
        parser.error("output and stats destinations must differ")
    try:
        instance = _read_json(args.instance)
        warm = None if args.warm_start is None else _read_json(args.warm_start, warm=True)
        limit = None if args.no_time_limit else max(0.0, _time_limit(args.time_limit) - (time.monotonic() - started))
        stats = {}
        result = solve(
            instance, time_limit=limit, workers=args.workers, seed=args.seed, binary=args.binary,
            warm_start=warm, master=args.master, iterations=args.iterations,
            cooperate=not args.no_cooperate, pool_limit=args.pool_limit, stats=stats,
            pricing=args.pricing, strategy=args.strategy,
        )
        _write_json(args.output, result)
        if args.stats is not None:
            stats["elapsed_seconds"] = time.monotonic() - started
            _write_json(args.stats, stats)
    except (OSError, ValueError, RuntimeError) as error:
        print(f"vrpddp: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "_master_worker":
        print(json.dumps(_master_worker(float(sys.argv[2]))))
    elif len(sys.argv) == 3 and sys.argv[1] == "_pricing_worker":
        def checkpoint(routes):
            print(json.dumps({"checkpoint": routes}, separators=(",", ":")), flush=True)

        print(json.dumps(_pricing_worker(float(sys.argv[2]), checkpoint)))
    else:
        raise SystemExit(main())
