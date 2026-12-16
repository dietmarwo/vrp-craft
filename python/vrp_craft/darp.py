"""Continuous-time dial-a-ride with a homogeneous fleet and paired passengers.

The Python interface uses Euclidean distance as both time and cost. The Rust
interface also accepts a dense travel matrix. Service nodes are numbered
1..n for pickups and n+1..2n for deliveries. The two depots share a location.
"""

import math
import sys
import time
from concurrent.futures import ThreadPoolExecutor

from ._native import evaluate_darp, solve_darp
from .route_pool import RoutePool

_MAX_SEED = (1 << 64) - 1
_EPS = 1e-7


def _require(condition, message):
    if not condition:
        raise ValueError(message)


def _int(value, name, minimum=0, maximum=_MAX_SEED):
    _require(type(value) is int and minimum <= value <= maximum, f"invalid {name}")
    return value


def _real(value, name, minimum=-math.inf):
    _require(
        type(value) in (int, float)
        and -sys.float_info.max <= value <= sys.float_info.max
        and value >= minimum,
        f"invalid {name}",
    )
    return float(value)


def _model(data):
    _require(isinstance(data, dict), "instance must be a dictionary")
    n = _int(data.get("num_users"), "num_users")
    vehicles = _int(data.get("num_vehicles"), "num_vehicles", 1)
    capacity = _int(data.get("vehicle_capacity"), "vehicle_capacity", 1)
    count = 2 * n + 2
    rows = data.get("nodes")
    _require(
        isinstance(rows, list)
        and len(rows) == count
        and _int(data.get("num_nodes", count), "num_nodes") == count,
        "invalid node count",
    )
    for field in ("cost_type", "travel_time_type"):
        _require(
            data.get(field, "euclidean_distance") in ("euclidean", "euclidean_distance"),
            "only Euclidean travel is supported",
        )
    coords, service, windows, load = [], [], [], []
    _require(all(isinstance(r, dict) for r in rows), "invalid node")
    for i, node in enumerate(sorted(rows, key=lambda r: _int(r.get("node_id"), "node_id"))):
        _require(node["node_id"] == i, "node IDs must cover 0..2n+1 once")
        coords.append((_real(node.get("x"), "x"), _real(node.get("y"), "y")))
        service.append(_real(node.get("service_duration"), "service_duration", 0))
        lo = _real(node.get("earliest_time"), "earliest_time")
        windows.append((lo, _real(node.get("latest_time"), "latest_time", lo)))
        load.append(_int(node.get("load"), "load", -capacity, capacity))
        if 0 < i <= 2 * n:
            pair = i + n if i <= n else i - n
            _require(node.get("paired_node", pair) == pair, "inconsistent paired_node")
    _require(
        coords[0] == coords[-1] and load[0] == load[-1] == 0,
        "start and end depots must coincide and have zero load",
    )
    _require(
        all(load[i] > 0 and load[i] == -load[n + i] for i in range(1, n + 1)),
        "positive pickups and matching negative deliveries required",
    )
    ride = _real(data.get("maximum_ride_time"), "maximum_ride_time", 0)
    duration = _real(data.get("maximum_route_duration"), "maximum_route_duration", 0)
    matrix = [[math.dist(a, b) for b in coords] for a in coords]
    return vehicles, capacity, matrix, windows, service, load[1 : n + 1], [ride] * n, duration


def _routes(model, routes):
    end = len(model[2]) - 1
    _require(
        isinstance(routes, dict) and set(routes) == {str(v) for v in range(model[0])},
        "routes must include each vehicle",
    )
    result = []
    for i in range(model[0]):
        path = routes[str(i)]
        _require(
            isinstance(path, (list, tuple))
            and len(path) >= 2
            and path[0] == 0
            and path[-1] == end
            and all(type(x) is int for x in path)
            and all(0 < x < end for x in path[1:-1]),
            "invalid vehicle path",
        )
        result.append(list(path[1:-1]))
    return result


def _encode(model, plan):
    vehicles, _, matrix, windows, service, demands, _, duration = model
    cost, rows = plan
    n = len(demands)
    end = len(matrix) - 1
    routes, times = {}, {}
    for v in range(vehicles):
        if v < len(rows):
            stops, starts, _ = rows[v]
        else:
            # Even an unused vehicle must admit a direct trip on the depot clocks.
            begin = max(windows[0][0], windows[-1][0] - duration)
            finish = max(windows[-1][0], begin + service[0])
            if (
                begin > windows[0][1] + _EPS
                or finish > windows[-1][1] + _EPS
                or finish - begin > duration + _EPS
            ):
                raise ValueError("no valid direct depot route")
            stops, starts = [], [begin, finish]
        routes[str(v)] = [0, *stops, end]
        times[f"depot_start_{v}"], times[f"depot_end_{v}"] = starts[0], starts[-1]
        times.update((str(i), t) for i, t in zip(stops, starts[1:-1], strict=True))
    rides = {str(i): times[str(i + n)] - times[str(i)] - service[i] for i in range(1, n + 1)}
    return {"objective_value": cost, "routes": routes, "service_times": times, "ride_times": rides}


def _check(model, answer):
    _require(isinstance(answer, dict), "answer must be a dictionary")
    vehicles, _, matrix, windows, service, demands, limits, duration = model
    n = len(demands)
    paths = _routes(model, answer.get("routes"))
    # The native evaluator verifies pairing, load, coverage and schedule existence.
    cost, _ = evaluate_darp(model, paths)
    _require(
        abs(_real(answer.get("objective_value"), "objective_value") - cost) <= _EPS,
        "incorrect objective",
    )
    times, rides = answer.get("service_times"), answer.get("ride_times")
    keys = {str(i) for i in range(1, 2 * n + 1)}
    keys.update(f"depot_{kind}_{v}" for v in range(vehicles) for kind in ("start", "end"))
    _require(isinstance(times, dict) and set(times) == keys, "incorrect service-time keys")
    _require(
        isinstance(rides, dict) and set(rides) == {str(i) for i in range(1, n + 1)},
        "incorrect ride-time keys",
    )
    for v, stops in enumerate(paths):
        path = [0, *stops, 2 * n + 1]
        starts = [
            times[f"depot_start_{v}"],
            *(times[str(i)] for i in stops),
            times[f"depot_end_{v}"],
        ]
        for k, (i, t) in enumerate(zip(path, starts, strict=True)):
            _real(t, "service time")
            _require(windows[i][0] - _EPS <= t <= windows[i][1] + _EPS, "time window violation")
            if k:
                prev = path[k - 1]
                _require(
                    t + _EPS >= starts[k - 1] + service[prev] + matrix[prev][i],
                    "travel or service time violation",
                )
        _require(starts[-1] - starts[0] <= duration + _EPS, "route duration violation")
    for i in range(1, n + 1):
        ride = times[str(i + n)] - times[str(i)] - service[i]
        _require(
            matrix[i][i + n] - _EPS <= ride <= limits[i - 1] + _EPS
            and abs(_real(rides[str(i)], "ride") - ride) <= _EPS,
            "invalid ride time",
        )
    return cost


def validate_solution(instance, answer):
    """Check a complete submitted schedule, including its supplied clocks. Return cost."""
    return _check(_model(instance), answer)


def evaluate(instance, routes):
    """Schedule a vehicle dictionary, recalculating all clocks and objective."""
    model = _model(instance)
    answer = _encode(model, evaluate_darp(model, _routes(model, routes)))
    _check(model, answer)
    return answer


def solve(
    instance,
    *,
    time_limit=1.0,
    seed=530,
    workers=1,
    iterations=None,
    warm_start=None,
    master=False,
    pool_size=48,
    construction="insertion",
    stats=None,
):
    """Search for a DARP plan and return a checked answer or None if none was found.

    The default "insertion" uses the original paired insertion search.
    "fragments" tries to link compatible empty-to-empty groups on cold
    starts, retaining paired insertion as a fallback. With two workers,
    "portfolio" assigns one worker to each construction method. Both
    routes and supplied clocks are checked before returning an answer.

    Supply a full checked answer or a dictionary of vehicle routes as a warm
    start. Fixed work requires time_limit=None, an iteration limit per worker,
    and master=False. The optional route master is restricted to checked routes.
    The wall limit is cooperative and includes setup. Reserve time for final
    validation in a process with an external deadline.
    """
    started = time.monotonic()
    _require(construction in ("insertion", "fragments", "portfolio"), "unknown DARP construction")
    _int(workers, "workers", 1, 2)
    _require(construction != "portfolio" or workers == 2, "portfolio needs two workers")
    _int(seed, "seed")
    _int(pool_size, "pool_size", 0, 10000)
    if iterations is not None:
        _int(iterations, "iterations", 0, (1 << 63) - 1)
    if time_limit is None:
        _require(
            iterations is not None and not master, "fixed work requires iterations and no master"
        )
        deadline = None
    else:
        seconds = _real(time_limit, "time_limit", 0)
        deadline = started + seconds - min(0.05, 0.03 * seconds)
    model = _model(instance)
    n = len(model[5])
    best = None
    if warm_start is not None:
        _require(isinstance(warm_start, dict), "invalid warm_start")
        if "routes" in warm_start:
            _check(model, warm_start)
            warm_start = warm_start["routes"]
        best = evaluate_darp(model, _routes(model, warm_start))
    elif not n:
        best = (0.0, [])
    pool = RoutePool(max_columns=max(1, min(12000, pool_size * model[0] * workers)))
    info = {
        "workers": workers,
        "epochs": 0,
        "construction": construction,
        "master_calls": 0,
        "master_improvements": 0,
        "master_status": "skipped",
        "pool_size": 0,
        "priced_epochs": 0,
        "worker_stats": [],
    }
    prices = None
    limit = iterations if iterations is not None else (1 << 63) - 1
    remaining = [limit] * workers

    def left():
        return max(0.0, deadline - time.monotonic()) if deadline is not None else None

    def run(slot):
        allowance = None if stop is None else max(0.0, stop - time.monotonic())
        return solve_darp(
            model,
            time_limit=allowance,
            iterations=remaining[slot],
            seed=(seed + 104729 * epoch + 7919 * slot) & _MAX_SEED,
            pool_size=pool_size if master else 0,
            warm_start=warm,
            dual_prices=prices,
            fragments=construction == "fragments" or (construction == "portfolio" and slot == 0),
        )

    epochs = 2 if master and time_limit >= 1.5 else 1
    for epoch in range(epochs):
        if not n or not any(remaining) or (deadline is not None and not left()):
            break
        info["epochs"] += 1
        info["priced_epochs"] += int(prices is not None)
        warm = None if best is None else [list(p) for p, _, _ in best[1]]
        if deadline is None:
            stop = None
        else:
            slice_seconds = left() if epoch == epochs - 1 else left() * 0.58
            reserve = min(0.65, slice_seconds * 0.2) if master else 0.0
            stop = min(deadline, time.monotonic() + slice_seconds - reserve)
        if workers == 1:
            results = [run(0)]
        else:
            with ThreadPoolExecutor(max_workers=workers) as group:
                results = list(group.map(run, range(workers)))
        for slot, (candidate, columns, counters) in enumerate(results):
            info["worker_stats"].append(counters)
            remaining[slot] = max(0, remaining[slot] - counters["iterations"])
            if candidate is not None:
                if best is None or candidate[0] < best[0]:
                    best = candidate
                if master:
                    pool.extend((c, p) for p, _, c in candidate[1] if p)
            if master:
                pool.extend(columns)
        if not master or best is None or left() <= 0.01:
            continue
        incumbent = [(c, p) for p, _, c in best[1] if p]
        log = {}
        chosen = pool.optimize(
            incumbent,
            seconds=min(left(), reserve),
            max_routes=model[0],
            use_highs=reserve >= 0.16,
            seed=seed % 2147483647,
            stats=log,
        )
        info["master_calls"] += 1
        info["master_status"] = log["status"]
        if log.get("duals"):
            prices = [
                log["duals"].get(i, 0.0) + log["duals"].get(i + n, 0.0) for i in range(1, n + 1)
            ]
        try:
            checked = evaluate_darp(model, [p for _, p in chosen])
        except ValueError:
            info["master_status"] = "rejected"
        else:
            if checked[0] < best[0] - _EPS:
                best = checked
                info["master_improvements"] += 1
    answer = _encode(model, best) if best is not None else None
    if answer is not None:
        _check(model, answer)
    info.update(
        elapsed_seconds=time.monotonic() - started,
        cost=None if best is None else best[0],
        pool_size=len(pool),
        status="feasible" if best is not None else "no_incumbent",
    )
    if stats is not None:
        stats.update(info)
    return answer
