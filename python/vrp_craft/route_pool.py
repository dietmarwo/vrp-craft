"""Recombine feasible vehicle routes with exact service coverage.

Callers supply the route costs and feasibility checks for their routing problem.
The incumbent defines the service universe and provides a feasible fallback.
"""

from __future__ import annotations

import heapq
import json
import math
import os
import random
import subprocess
import sys
import time
from collections import defaultdict
from functools import cache
from numbers import Integral, Real


def _route(cost, stops):
    if isinstance(cost, bool) or not isinstance(cost, Real):
        raise ValueError("route cost must be finite")  # noqa: TRY004
    try:
        finite = math.isfinite(cost)
    except OverflowError:
        finite = False
    if not finite:
        raise ValueError("route cost must be finite")
    stops = tuple(stops)
    if (
        not stops
        or any(
            isinstance(node, bool) or not isinstance(node, Integral) or node < 1 for node in stops
        )
        or len(set(stops)) != len(stops)
    ):
        raise ValueError("route must contain distinct positive service IDs")
    return int(cost) if isinstance(cost, Integral) else float(cost), tuple(map(int, stops))


class RoutePool:
    """A bounded collection of feasible routes, keeping the cheapest per service set."""

    def __init__(self, max_columns=12_000):
        if not isinstance(max_columns, int) or isinstance(max_columns, bool) or max_columns < 1:
            raise ValueError("max_columns must be a positive integer")
        self.max_columns = max_columns
        self._columns = {}
        self._heap = []
        self._serial = 0

    def __len__(self):
        return len(self._columns)

    def __iter__(self):
        return (route for _, route in self._columns.values())

    def add(self, cost, stops):
        """Add a route, returning whether it enters the pool."""
        return self._add(_route(cost, stops))

    def _add(self, route):
        cost, stops = route
        key = frozenset(stops)
        old = self._columns.get(key)
        if old is not None and cost >= old[1][0]:
            return False
        # Evict the most expensive route per service, breaking ties by insertion order.
        priority = (-cost / len(key), self._serial, key)
        if old is None and len(self) == self.max_columns:
            while self._columns.get(self._heap[0][2], (None,))[0] != self._heap[0]:
                heapq.heappop(self._heap)
            if priority[0] <= self._heap[0][0]:
                return False
            del self._columns[heapq.heappop(self._heap)[2]]
        self._serial += 1
        self._columns[key] = (priority, route)
        heapq.heappush(self._heap, priority)
        if len(self._heap) > 2 * self.max_columns:
            self._heap = [entry for entry, _ in self._columns.values()]
            heapq.heapify(self._heap)
        return True

    def extend(self, routes):
        for cost, stops in routes:
            self.add(cost, stops)

    def optimize(self, incumbent, **options):
        """Recombine the current collection with the supplied incumbent."""
        options.setdefault("max_columns", self.max_columns)
        return optimize(self, incumbent, **options)


def optimize(
    routes,
    incumbent,
    *,
    seconds,
    max_routes=None,
    seed=530,
    stats=None,
    max_columns=12_000,
    max_ip_columns=2_500,
    use_highs=True,
):
    """Return the lowest-cost complete partition found within the time budget.

    A route is ``(cost, ordered_service_ids)``. Service IDs are positive integers
    with no depot entries. The incumbent must cover each service once and respect
    ``max_routes``. Incumbent routes are protected in addition to ``max_columns``
    pooled candidates. If supplied, ``stats`` receives the master ``status`` and
    available LP ``duals`` keyed by original service ID. ``optimal`` refers to the
    retained route pool. When HiGHS is unavailable the Python neighborhood search
    can still improve the incumbent.
    """
    if (
        isinstance(seconds, bool)
        or not isinstance(seconds, Real)
        or not math.isfinite(seconds)
        or seconds < 0
    ):
        raise ValueError("seconds must be a finite nonnegative number")
    deadline = time.monotonic() + seconds
    if max_routes is not None and (
        not isinstance(max_routes, int) or isinstance(max_routes, bool) or max_routes < 0
    ):
        raise ValueError("max_routes must be a nonnegative integer")
    if (
        isinstance(max_ip_columns, bool)
        or not isinstance(max_ip_columns, int)
        or max_ip_columns < 1
    ):
        raise ValueError("max_ip_columns must be a positive integer")
    pool = RoutePool(max_columns)
    incumbent = [_route(cost, stops) for cost, stops in incumbent]
    services = {node for _, stops in incumbent for node in stops}
    if sum(len(stops) for _, stops in incumbent) != len(services):
        raise ValueError("incumbent must cover each service exactly once")
    if max_routes is not None and len(incumbent) > max_routes:
        raise ValueError("incumbent exceeds max_routes")
    if stats is None:
        stats = {}
    for key in ("duals", "vehicle_dual", "lp_bound", "active_columns"):
        stats.pop(key, None)
    stats.update(
        status="skipped",
        columns=len(incumbent),
        neighborhoods=0,
        neighborhood_improvements=0,
    )
    if not incumbent or seconds == 0:
        return incumbent

    incumbent_columns = {frozenset(stops): (cost, stops) for cost, stops in incumbent}
    for cost, stops in routes:
        if time.monotonic() >= deadline:
            break
        route = _route(cost, stops)
        key = frozenset(route[1])
        if key in incumbent_columns:
            if route[0] < incumbent_columns[key][0]:
                incumbent_columns[key] = route
        elif key <= services:
            pool._add(route)

    columns = list(incumbent_columns.values())
    warm = list(range(len(columns)))
    stats["columns"] = len(columns) + len(pool)
    if time.monotonic() >= deadline:
        stats["status"] = "time_limit"
        return columns
    if not pool:
        return columns
    columns.extend(pool)
    row_ids = sorted(services)
    row_index = {node: offset for offset, node in enumerate(row_ids)}
    rows = []
    masks = []
    for _, stops in columns:
        if time.monotonic() >= deadline:
            stats["status"] = "time_limit"
            return columns[: len(warm)]
        indices = [row_index[node] for node in stops]
        rows.append(indices)
        masks.append(sum(1 << index for index in indices))
    costs = [cost for cost, _ in columns]
    rng = random.Random(seed)
    if use_highs:
        now = time.monotonic()
        local_until = now + min(0.35, 0.20 * (deadline - now))
        warm = _neighborhoods(costs, masks, warm, max_routes, local_until, rng, stats)
        outcome = _run_master(
            costs,
            rows,
            warm,
            len(row_ids),
            max_routes,
            max_ip_columns,
            seed,
            deadline,
        )
        if "duals" in outcome:
            outcome["duals"] = dict(zip(row_ids, outcome["duals"]))
        candidate = outcome.pop("selected", None)
        stats.update(outcome)
        if candidate is not None:
            if _is_partition(masks, candidate, (1 << len(row_ids)) - 1, max_routes):
                if _cost(costs, candidate) < _cost(costs, warm):
                    warm = candidate
            else:
                stats["status"] = "rejected"
    if stats["status"] != "optimal":
        warm = _neighborhoods(costs, masks, warm, max_routes, deadline, rng, stats)
        if not use_highs:
            stats["status"] = "time_limit" if time.monotonic() >= deadline else "feasible"
    return [columns[index] for index in warm]


def _cost(costs, selected):
    return sum(costs[index] for index in selected)


def _is_partition(masks, selected, target, max_routes):
    if not isinstance(selected, list) or (max_routes is not None and len(selected) > max_routes):
        return False
    covered = 0
    for index in selected:
        if type(index) is not int or not 0 <= index < len(masks) or covered & masks[index]:
            return False
        covered |= masks[index]
    return covered == target


def _service_bits(mask):
    while mask:
        bit = mask & -mask
        yield bit
        mask ^= bit


class _NeighborhoodTimeout(Exception):
    pass


def _repartition(costs, masks, candidates, target, slots, warm, deadline):
    by_service = defaultdict(list)
    # Every chosen column covers at least one service. When there are at
    # least as many slots as services, this bound cannot reject any state.
    use_cover_bound = slots < target.bit_count()
    max_services = 0
    for index in candidates:
        if time.monotonic() >= deadline:
            return warm
        mask = masks[index]
        if use_cover_bound:
            max_services = max(max_services, mask.bit_count())
        for service in _service_bits(mask):
            by_service[service].append(index)

    # Cache only the winning column. Trace the chosen cover before clearing the cache.
    @cache
    def best(uncovered, remaining):
        if time.monotonic() >= deadline:
            raise _NeighborhoodTimeout
        if not uncovered:
            return 0, None
        if not remaining or (
            use_cover_bound and uncovered.bit_count() > max_services * remaining
        ):
            return math.inf, None
        result = math.inf, None
        for offset, index in enumerate(by_service[uncovered & -uncovered]):
            if offset % 64 == 0 and time.monotonic() >= deadline:
                raise _NeighborhoodTimeout
            if masks[index] & uncovered != masks[index]:
                continue
            tail, _ = best(uncovered ^ masks[index], remaining - 1)
            if costs[index] + tail < result[0]:
                result = costs[index] + tail, index
        return result

    try:
        selected = []
        uncovered, remaining = target, slots
        while uncovered:
            if time.monotonic() >= deadline:
                return warm
            _, index = best(uncovered, remaining)
            if index is None:
                return warm
            selected.append(index)
            uncovered ^= masks[index]
            remaining -= 1
    except (_NeighborhoodTimeout, RecursionError):
        return warm
    finally:
        best.cache_clear()
    return selected if selected and _cost(costs, selected) < _cost(costs, warm) else warm


def _neighborhoods(costs, masks, warm, max_routes, deadline, rng, stats):
    for _ in range(8):
        if time.monotonic() >= deadline:
            break
        size = len(warm)
        owners = {
            service: 1 << offset
            for offset, index in enumerate(warm)
            for service in _service_bits(masks[index])
        }
        groups = defaultdict(list)
        for index, mask in enumerate(masks):
            if time.monotonic() >= deadline:
                return warm
            touched = 0
            for service in _service_bits(mask):
                touched |= owners[service]
            if touched.bit_count() <= 6:
                groups[touched].append(index)
        if size <= 6:
            clusters = [(1 << size) - 1]
        else:
            touched_groups = [
                group
                for group, indices in groups.items()
                if group.bit_count() > 1 or len(indices) > 1
            ]
            rng.shuffle(touched_groups)
            clusters = []
            for group in touched_groups[:48]:
                desired = max(group.bit_count(), rng.randint(3, 6))
                available = [1 << pos for pos in range(size) if group & (1 << pos) == 0]
                clusters.append(group | sum(rng.sample(available, desired - group.bit_count())))

        for cluster in dict.fromkeys(clusters):
            if time.monotonic() >= deadline:
                return warm
            old = [index for pos, index in enumerate(warm) if cluster & (1 << pos)]
            target = sum(masks[index] for index in old)
            slots = target.bit_count() if max_routes is None else max_routes - size + len(old)
            candidates = []
            subset = cluster
            while subset:
                candidates.extend(groups.get(subset, ()))
                subset = cluster & (subset - 1)
            if len(candidates) <= len(old):
                continue
            stats["neighborhoods"] += 1
            selected = _repartition(
                costs,
                masks,
                candidates,
                target,
                slots,
                old,
                min(deadline, time.monotonic() + 0.04),
            )
            if selected != old:
                stats["neighborhood_improvements"] += 1
                outside = [index for pos, index in enumerate(warm) if not cluster & (1 << pos)]
                warm = outside + selected
                break
        else:
            break
    return warm


def _run_master(costs, rows, warm, count, max_routes, max_ip_columns, seed, deadline):
    if deadline - time.monotonic() < 0.06:
        return {"status": "time_limit"}
    request = json.dumps([costs, rows, warm, count, max_routes, max_ip_columns, seed])
    env = dict(os.environ, OMP_NUM_THREADS="1", OPENBLAS_NUM_THREADS="1", MKL_NUM_THREADS="1")
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        return {"status": "time_limit"}
    try:
        process = subprocess.run(
            [sys.executable, __file__, str(deadline)],
            input=request,
            capture_output=True,
            text=True,
            timeout=remaining,
            check=False,
            env=env,
        )
        if process.returncode == 0:
            return _worker_records(process.stdout)
        return _worker_records(process.stdout, failure="rejected")
    except subprocess.TimeoutExpired as expired:
        return _worker_records(expired.stdout, failure="time_limit")
    except OSError:
        return {"status": "rejected"}


def _worker_records(output, failure=None):
    """Read the last finished worker record, even after a partial write."""
    if output:
        for line in reversed(output.splitlines()):
            try:
                record = json.loads(line)
            except (ValueError, UnicodeError):
                continue
            if isinstance(record, dict) and "status" in record:
                if failure is not None:
                    record["status"] = failure
                return record
    return {"status": failure or "rejected"}


def _master_worker(request, deadline, publish):
    try:
        import highspy
    except ImportError:
        return {"status": "unavailable"}
    costs, rows, warm, count, max_routes, max_ip_columns, seed = request
    if max(abs(cost) for cost in costs) * (count + 1) > 1 << 53:
        return {"status": "skipped"}
    ok = highspy.HighsStatus.kOk
    error = highspy.HighsStatus.kError

    def model(active, binary):
        solver = highspy.Highs()
        options = {
            "output_flag": False,
            "threads": 1,
            "random_seed": seed % (1 << 31),
            "mip_abs_gap": 0.0,
            "mip_rel_gap": 0.0,
        }
        for key, value in options.items():
            if solver.setOptionValue(key, value) != ok:
                raise RuntimeError("cannot set HiGHS option")
        lower = [1.0] * count
        upper = lower.copy()
        if max_routes is not None:
            lower.append(-highspy.kHighsInf)
            upper.append(float(max_routes))
        if solver.addRows(len(lower), lower, upper, 0, [], [], []) != ok:
            raise RuntimeError("cannot create HiGHS coverage rows")
        starts, indices = [0], []
        for index in active:
            indices.extend(rows[index])
            if max_routes is not None:
                indices.append(count)
            starts.append(len(indices))
        size = len(active)
        column_upper = 1.0 if binary else highspy.kHighsInf
        if (
            solver.addCols(
                size,
                [costs[i] for i in active],
                [0.0] * size,
                [column_upper] * size,
                len(indices),
                starts,
                indices,
                [1.0] * len(indices),
            )
            != ok
        ):
            raise RuntimeError("cannot create HiGHS route columns")
        return solver

    all_indices = range(len(costs))
    outcome = {"status": "time_limit"}
    support = set()
    priorities = costs
    started = time.monotonic()
    lp_fraction = 0.65 if len(costs) > 500 else 0.40
    lp_deadline = started + min(1.8, lp_fraction * (deadline - started))
    try:
        relaxation = model(all_indices, False)
        remaining = lp_deadline - time.monotonic()
        if remaining > 0 and relaxation.setOptionValue("time_limit", remaining) == ok:
            status = relaxation.run()
            if status != error and relaxation.getModelStatus() == highspy.HighsModelStatus.kOptimal:
                solution = relaxation.getSolution()
                dual = solution.row_dual
                expected = count + (max_routes is not None)
                if solution.dual_valid and len(dual) == expected and all(map(math.isfinite, dual)):
                    outcome.update(duals=dual[:count], lp_bound=relaxation.getObjectiveValue())
                    vehicle_dual = 0.0
                    if max_routes is not None:
                        vehicle_dual = dual[-1]
                        outcome["vehicle_dual"] = vehicle_dual
                    publish(outcome)
                    priorities = [
                        cost - sum(dual[row] for row in route) - vehicle_dual
                        for cost, route in zip(costs, rows)
                    ]
                    support = {
                        index for index, value in enumerate(solution.col_value) if value > 1e-8
                    }

        required = set(warm) | support
        ranked = sorted((i for i in all_indices if i not in required), key=priorities.__getitem__)
        extra = max(0, max_ip_columns - len(required))
        active = sorted(required | set(ranked[:extra]))
        outcome["active_columns"] = len(active)
        if time.monotonic() >= deadline - 0.02:
            return outcome
        solver = model(active, True)
        size = len(active)
        if solver.changeColsIntegrality(size, list(range(size)), [1] * size) != ok:
            raise RuntimeError("cannot make HiGHS route columns binary")
        known = set(warm)
        start = highspy.HighsSolution()
        start.col_value = [float(index in known) for index in active]
        start.value_valid = True
        if solver.setSolution(start) != ok:
            raise RuntimeError("cannot seed HiGHS with the incumbent")
        remaining = deadline - time.monotonic() - 0.025
        if remaining <= 0:
            return outcome
        if solver.setOptionValue("time_limit", remaining) != ok or solver.run() == error:
            raise RuntimeError("cannot solve HiGHS route master")
        status = solver.getModelStatus()
        values = solver.getSolution()
        if status != highspy.HighsModelStatus.kTimeLimit:
            outcome["status"] = "feasible"
        if (
            values.value_valid
            and len(values.col_value) == size
            and all(
                math.isfinite(value) and min(abs(value), abs(value - 1)) <= 1e-6
                for value in values.col_value
            )
        ):
            outcome["selected"] = [
                index for index, value in zip(active, values.col_value) if value > 0.5
            ]
            if status == highspy.HighsModelStatus.kOptimal and size == len(costs):
                outcome["status"] = "optimal"
    except (TypeError, ValueError, RuntimeError):
        outcome["status"] = "rejected"
    return outcome


if __name__ == "__main__":

    def _publish(outcome):
        print(json.dumps(outcome), flush=True)

    _publish(_master_worker(json.load(sys.stdin), float(sys.argv[1]), _publish))
