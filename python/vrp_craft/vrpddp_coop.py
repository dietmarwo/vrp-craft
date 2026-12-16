"""Cooperative VRPDDP search over independently checked route covers."""

import math
import random
import time

from . import vrpddp
from .route_pool import RoutePool, optimize

_MIN_SEARCH = 0.025
_MIN_MASTER = 0.16
_EVENT_LIMIT = 96
_REDUCED_COST_TOLERANCE = 1e-4


def _columns(data, solution):
    routes = [tuple(route[1:-1]) for route in solution["routes"]]
    return [(vrpddp._route_cost(data, route), route) for route in routes]


def _record(info, **event):
    if len(info["events"]) < _EVENT_LIMIT:
        info["events"].append(event)


def _worker(data, warm, strategy, workers, deadline, seed, limit):
    options = {
        "time_limit": max(0.0, deadline - time.monotonic()),
        "workers": workers,
        "seed": seed,
        "iterations": None,
        "cooperate": True,
        "pool_limit": limit,
        "strategy": strategy,
    }
    try:
        solution, routes, report = vrpddp._run_native(data, warm, options)
    except ValueError as error:
        if strategy != "dual_elite" or "unknown VRPDDP strategy" not in str(error):
            raise
        # The 0.5.0 binary verifies the dual incumbent but starts its ILS from random states.
        options["strategy"] = "dual"
        options["time_limit"] = max(0.0, deadline - time.monotonic())
        solution, routes, report = vrpddp._run_native(data, warm, options)
    used = options["strategy"]
    report["handoff"] = {"dual_elite": "elite", "dual": "safety", "classic": "classic"}[used]
    return solution, routes, report, used


def _add_native_routes(data, pool, routes, deadline, info):
    for route in routes:
        if time.monotonic() >= deadline:
            break
        try:
            cost = vrpddp._route_cost(data, route)
        except ValueError:
            info["rejected_columns"] += 1
            continue
        info["native_pool_admissions"] += int(pool.add(cost, tuple(route)))


def _candidate(data, columns, incumbent):
    try:
        checked = vrpddp._encode_solution(data, [route for _, route in columns])
    except ValueError:
        return incumbent
    if checked["objective_value"] < incumbent["objective_value"]:
        return checked
    return incumbent


def _reduced_cost_columns(data, duals, deadline):
    """Construct negative-reduced-cost routes by feasible ordered insertion."""
    services = range(1, 2 * data.n + 1)
    positions = [data.location(node) for node in range(2 * data.n + 1)]
    distance = data.distance
    solo = {node: 2 * distance[0][positions[node]] - duals[node] for node in services}
    seeds = sorted(services, key=lambda node: (solo[node], node))[:32]
    preferred = sorted(services, key=lambda node: (-duals[node], node))[:12]
    for start in seeds:
        if time.monotonic() >= deadline:
            return
        location = positions[start]
        neighbors = sorted(
            services,
            key=lambda node: (distance[location][positions[node]] - duals[node], node),
        )[:20]
        remaining = sorted(set(neighbors + preferred) - {start})
        route = (start,)
        reduced = solo[start]
        cost = vrpddp._route_cost(data, route)
        credit = duals[start]
        while time.monotonic() < deadline:
            if reduced < -_REDUCED_COST_TOLERANCE:
                yield cost, route
            if len(route) >= 14 or not remaining:
                break
            next_route = None
            best_reduced = reduced - _REDUCED_COST_TOLERANCE
            for node in remaining:
                if time.monotonic() >= deadline:
                    return
                next_credit = credit + duals[node]
                for index in range(len(route) + 1):
                    previous = route[index - 1] if index else 0
                    following = route[index] if index < len(route) else 0
                    a, b, c = positions[previous], positions[node], positions[following]
                    next_cost = cost + distance[a][b] + distance[b][c] - distance[a][c]
                    if next_cost - next_credit >= best_reduced:
                        continue
                    trial = (*route[:index], node, *route[index:])
                    try:
                        checked_cost = vrpddp._route_cost(data, trial)
                    except ValueError:
                        continue
                    next_route = (checked_cost, trial, next_credit, node)
                    best_reduced = checked_cost - next_credit
            if next_route is None:
                break
            cost, route, credit, added = next_route
            reduced = best_reduced
            remaining.remove(added)


def _generate(data, pool, duals, deadline, info):
    if len(duals) != 2 * data.n or any(
        not math.isfinite(duals.get(node, math.nan)) for node in range(1, 2 * data.n + 1)
    ):
        return
    if vrpddp._native_price is not None and info["pricing_status"] != "unsupported":
        seconds = max(0.0, (deadline - time.monotonic()) * 0.55)
        priced = vrpddp._native_price(
            data.capacity,
            data.delivery,
            data.pickup,
            data.distance,
            [duals[node] for node in range(1, 2 * data.n + 1)],
            threshold=-_REDUCED_COST_TOLERANCE,
            limit=256,
            node_limit=80_000,
            time_limit=seconds,
        )
        if priced is None:
            info["pricing_status"] = "unsupported"
        else:
            routes, _, _, _, truncated, complete = priced
            info["pricing_status"] = "complete" if complete and not truncated else "limited"
            for route in routes:
                if time.monotonic() >= deadline:
                    return
                try:
                    cost = vrpddp._route_cost(data, route)
                except ValueError:
                    info["rejected_columns"] += 1
                    continue
                if cost - sum(duals[node] for node in route) < -_REDUCED_COST_TOLERANCE:
                    info["generated_columns"] += int(pool.add(cost, tuple(route)))
            if complete and not truncated:
                return
    for cost, route in _reduced_cost_columns(data, duals, deadline):
        info["generated_columns"] += int(pool.add(cost, route))


def _repair(data, incumbent, pool, duals, rng, size, deadline, report):
    columns = _columns(data, incumbent)
    if len(columns) < 3:
        return incumbent

    # Start with a crossing column when available so the solver can consider
    # exchanging services between incumbent routes.
    owners = {node: i for i, (_, route) in enumerate(columns) for node in route}
    credits = duals or {node: cost / len(route) for cost, route in columns for node in route}
    crossings = []
    for cost, route in pool:
        if time.monotonic() >= deadline:
            return incumbent
        touched = {owners[node] for node in route}
        if 1 < len(touched) <= size:
            crossings.append((cost - sum(credits.get(node, 0.0) for node in route), touched))
    crossings.sort(key=lambda item: item[0])
    affected = rng.choice(crossings[:5])[1] if crossings else set()

    ranked = sorted(
        range(len(columns)),
        key=lambda i: columns[i][0] - sum(credits.get(node, 0.0) for node in columns[i][1]),
        reverse=True,
    )
    if not affected:
        affected.add(rng.choice(ranked[:5]))

    def endpoints(i):
        route = columns[i][1]
        return data.location(route[0]), data.location(route[-1])

    ends = [endpoint for i in affected for endpoint in endpoints(i)]
    close = sorted(
        (i for i in ranked if i not in affected),
        key=lambda i: min(data.distance[a][b] for a in ends for b in endpoints(i)),
    )
    affected.update(close[: size - len(affected)])
    inside = [column for i, column in enumerate(columns) if i in affected]
    services = {node for _, route in inside for node in route}
    candidates = []
    for column in pool:
        if time.monotonic() >= deadline:
            return incumbent
        if services.issuperset(column[1]):
            candidates.append(column)
    if not set(candidates).difference(inside):
        return incumbent
    seconds = deadline - time.monotonic()
    if seconds < _MIN_MASTER:
        return incumbent
    report["routes"] = len(inside)
    maximum = len(candidates) + len(inside)
    selected = optimize(
        candidates,
        inside,
        seconds=seconds,
        seed=rng.randrange(1 << 31),
        stats=report,
        max_columns=maximum,
        max_ip_columns=maximum,
    )
    frozen = [column for i, column in enumerate(columns) if i not in affected]
    return _candidate(data, frozen + selected, incumbent)


def _stage_budgets(available, n, columns, epoch, stall, duals, master_available):
    if not master_available:
        return 0.0, 0.0, 0.0
    # Keep the startup and model construction costs inside sparse, longer
    # master calls. In between, spend the budget on search and local repair.
    master_floor = min(1.35, 0.30 + 0.0011 * n + 0.000060 * columns)
    master = 0.0
    if epoch % 2 or stall >= 2:
        target = max(master_floor, available * (0.25 if stall else 0.20))
        if target <= available * 0.43:
            master = target
    generation = min(0.5, max(0.045, available * 0.065)) if master or (duals and stall) else 0.0
    repair = min(1.5, max(0.18, available * 0.14)) if stall or not master else 0.0
    if master + generation + repair > available * 0.50:
        repair = 0.0
    if master + generation > available * 0.50:
        generation = 0.0
    return master, generation, repair


def _adaptive_budgets(available, n, columns, light, search_rate, stall, cost, info, last_master):
    if columns < max(24, n) or info["epochs"] == 1:
        return 0.0, 0.0, 0.0
    # Light loads yield long, overlapping routes. Give the native search time
    # to mature before trying to extract a better cover from those columns.
    if light and (not stall or available < 2.5):
        return 0.0, 0.0, 0.0
    if search_rate >= 0.001 and not stall:
        return 0.0, 0.0, 0.0
    # A failed master needs a meaningfully different pool before another try.
    # Count accepted replacements as well as growth at the pool size limit.
    if last_master:
        prior_epoch, prior_admissions, prior_cost, misses = last_master
        new_columns = info["native_pool_admissions"] + info["generated_columns"] - prior_admissions
        if info["epochs"] - prior_epoch <= min(misses, 3):
            return 0.0, 0.0, 0.0
        if new_columns < max(12, columns * min(0.4, 0.08 * (1 + misses))):
            return 0.0, 0.0, 0.0
        if misses >= 2 and cost >= prior_cost:
            return 0.0, 0.0, 0.0
    floor = min(1.4, 0.34 + 0.0011 * n + 0.000080 * columns)
    master = max(floor, min(3.0, available * 0.22))
    if master > available * 0.32:
        return 0.0, 0.0, 0.0
    pricing = min(0.35, available * 0.06)
    # Try repair only after recombination has demonstrated value on this run.
    repairs = info["repairs"]
    repair = 0.0
    if info["master_improvements"] and stall and repairs["calls"] == repairs["improvements"]:
        repair = min(0.45, available * 0.06)
    return master, pricing, repair if repair >= _MIN_MASTER else 0.0


def _adaptive_dual_share(throughput, light):
    # Shrink noisy improvement rates towards a demand-dependent starting share.
    prior = 0.0005
    starting_share = 0.70 if light else 0.60
    dual = throughput["dual"] + prior * starting_share
    classic = throughput["classic"] + prior * (1.0 - starting_share)
    return 0.20 + 0.60 * dual / (dual + classic)


def solve(
    instance,
    *,
    time_limit,
    workers,
    seed,
    warm_start,
    pool_limit,
    stats,
    profile="standard",
    restricted_repair=True,
):
    started = time.monotonic()
    if not isinstance(restricted_repair, bool):
        raise ValueError("restricted_repair must be a boolean")  # noqa: TRY004
    if not isinstance(profile, str) or profile not in ("standard", "adaptive", "search", "extended"):
        raise ValueError("profile must be standard, adaptive, search or extended")
    limit = vrpddp._time_limit(time_limit)
    if limit is None:
        raise ValueError("cooperative search requires a finite time_limit")
    workers = vrpddp._integer(workers, "workers", 1, 2)
    seed = vrpddp._integer(seed, "seed", high=vrpddp._U64_MAX)
    pool_limit = vrpddp._integer(pool_limit, "pool_limit", 1)
    data = vrpddp._instance(instance)
    best = vrpddp._encode_solution(data, [(i, data.n + i) for i in range(1, data.n + 1)])
    source = "fallback"
    if warm_start is not None:
        checked = vrpddp._check_solution(data, warm_start, warm=True)
        if checked["objective_value"] < best["objective_value"]:
            best, source = checked, "warm_start"

    deadline = started + limit - min(0.20, limit * 0.035)
    rng = random.Random(seed)
    extended = profile == "extended"
    standard = profile in ("standard", "extended")
    master_rng = rng if standard else random.Random(seed ^ 0x9E3779B97F4A7C15)
    demand_fraction = max(sum(data.delivery), sum(data.pickup)) / (max(1, data.n) * data.capacity)
    light = demand_fraction <= 0.12
    pool = RoutePool(max_columns=pool_limit)
    pool.extend(_columns(data, best))
    info = {
        "profile": profile,
        "restricted_repair": restricted_repair and profile != "search",
        "demand_fraction": demand_fraction,
        "epochs": 0,
        "worker_calls": {"dual": 0, "classic": 0},
        "worker_iterations": {"dual": 0, "classic": 0},
        "worker_elapsed_seconds": {"dual": 0.0, "classic": 0.0},
        "worker_gain": {"dual": 0, "classic": 0},
        "master_calls": 0,
        "master_improvements": 0,
        "master_status": "disabled" if profile == "search" else "skipped",
        "master_lp_bound": None,
        "dual_rows": 0,
        "repairs": {"calls": 0, "optimal": 0, "improvements": 0},
        "generated_columns": 0,
        "rejected_columns": 0,
        "native_pool_admissions": 0,
        "pricing_status": "disabled" if profile == "search" else "skipped",
        "events": [],
        "initial_cost": best["objective_value"],
        "native_elite_adoptions": 0,
        "native_warm_starts": 0,
        "master_elapsed_seconds": 0.0,
        "repair_elapsed_seconds": 0.0,
        "generation_elapsed_seconds": 0.0,
        "generation_improvements": 0,
    }
    if extended:
        from .vrpddp_dense import add_dense
        from .vrpddp_neighborhood import repair_large
        from .vrpddp_pricing import add_priced

        info["dense"] = {"status": "skipped"}
        info["large_repairs"] = 0
        info["large_improvements"] = 0
        info["priced_route_uses"] = 0
        priced_sets = set()
    min_search = _MIN_SEARCH + 2e-8 * data.n * data.n
    if (
        best["objective_value"]
        and deadline - time.monotonic() >= min_search
        and vrpddp._native_solve is None
    ):
        raise ValueError("cooperative search requires the in-process Rust extension")
    dual_strategy = "dual_elite" if workers == 2 and vrpddp._native_traced is not None else None
    throughput = {"dual": 0.0, "classic": 0.0}
    duals = {}
    stall = 0
    master_available = profile != "search"
    last_master = None
    misses = 0
    while best["objective_value"] > 0 and deadline - time.monotonic() >= min_search:
        epoch_start = time.monotonic()
        epoch_cost = best["objective_value"]
        info["epochs"] += 1
        epoch = info["epochs"]
        span = max(4 * min_search, 1.65, min(10.0, limit * 0.23))
        if not standard:
            # Longer calls preserve native ILS memory and reduce warm-start overhead.
            span = max(span, min(16.0, limit * (0.50 if light else 0.35)))
        span *= 1.0 + min(stall, 3) * 0.15
        epoch_end = min(deadline, epoch_start + span)
        if deadline - epoch_end < 2 * min_search:
            epoch_end = deadline
        available = epoch_end - epoch_start
        if standard:
            master_budget, generation_budget, repair_budget = _stage_budgets(
                available,
                data.n,
                len(pool),
                epoch,
                stall,
                duals,
                master_available,
            )
        elif master_available:
            master_budget, generation_budget, repair_budget = _adaptive_budgets(
                available,
                data.n,
                len(pool),
                light,
                sum(throughput.values()),
                stall,
                epoch_cost,
                info,
                last_master,
            )
        else:
            master_budget = generation_budget = repair_budget = 0.0
        if not restricted_repair:
            repair_budget = 0.0
        dense_budget = 0.0
        if (
            extended
            and master_budget
            and info["dense"]["status"] == "skipped"
            and min(min(data.delivery), min(data.pickup)) * 8 >= data.capacity
        ):
            dense_budget = min(0.60, available * 0.09)
        reserve = master_budget + generation_budget + repair_budget + dense_budget
        search_end = epoch_end - reserve

        if dual_strategy is None:
            allocation = [("classic", 1.0)]
        else:
            total = sum(throughput.values())
            dual_share = 0.30 + 0.40 * throughput["dual"] / total if total else 0.62
            if not standard:
                dual_share = _adaptive_dual_share(throughput, light)
            elif stall:
                dual_share = 0.5 + (dual_share - 0.5) / (1 + stall)
            allocation = [("dual", dual_share), ("classic", 1.0 - dual_share)]
            if search_end - epoch_start < min_search / min(dual_share, 1.0 - dual_share):
                allocation = [("classic", 1.0)]

        phase_end = epoch_start
        for kind, share in allocation:
            phase_end += (search_end - epoch_start) * share
            if best["objective_value"] == 0:
                break
            seconds = phase_end - time.monotonic()
            if seconds < min_search:
                continue
            warm_cost, warm_source = best["objective_value"], source
            strategy = dual_strategy if kind == "dual" else "classic"
            worker_start = time.monotonic()
            result, routes, report, used = _worker(
                data,
                best,
                strategy,
                workers,
                phase_end,
                seed if not any(info["worker_calls"].values()) else rng.getrandbits(64),
                min(pool_limit, max(96, min(2048, 12 * data.n)))
                if master_available or standard
                else 0,
            )
            if kind == "dual":
                dual_strategy = used
            worker_elapsed = time.monotonic() - worker_start
            pool.extend(_columns(data, result))
            archive_end = min(epoch_end, phase_end + min(0.03, 0.1 * seconds))
            _add_native_routes(data, pool, routes, archive_end, info)
            cost = result["objective_value"]
            if cost < warm_cost:
                best, source = result, kind
            improvement = max(0, warm_cost - cost)
            if standard or warm_source != "fallback":
                effort = seconds if standard else max(min_search, worker_elapsed)
                gain = improvement / (effort * max(1, warm_cost))
                throughput[kind] = 0.6 * throughput[kind] + 0.4 * gain
            info["worker_calls"][kind] += 1
            info["worker_iterations"][kind] += report["iterations"]
            info["worker_elapsed_seconds"][kind] += worker_elapsed
            info["worker_gain"][kind] += improvement
            traces = report.get("ils_workers", [])
            adoptions = sum(trace.get("elite_adoptions", 0) for trace in traces)
            warm_starts = sum(trace.get("warm_started", False) for trace in traces)
            info["native_elite_adoptions"] += adoptions
            info["native_warm_starts"] += warm_starts
            _record(
                info,
                epoch=epoch,
                phase=kind,
                strategy=used,
                handoff=report["handoff"],
                warm_cost=warm_cost,
                warm_source=warm_source,
                cost=cost,
                seconds=seconds,
                elapsed_seconds=worker_elapsed,
                warm_starts=warm_starts,
                adoptions=adoptions,
            )

        available = epoch_end - time.monotonic()
        if dense_budget and available > dense_budget + _MIN_MASTER:
            add_dense(data, pool, time.monotonic() + dense_budget, info["dense"])
            available = epoch_end - time.monotonic()
        fresh_duals = False
        if master_budget and best["objective_value"] > 0 and available >= _MIN_MASTER:
            report = {}
            seconds = min(available, master_budget)
            master_start = time.monotonic()
            selected = pool.optimize(
                _columns(data, best),
                seconds=seconds,
                seed=master_rng.randrange(1 << 31),
                stats=report,
            )
            master_elapsed = time.monotonic() - master_start
            info["master_calls"] += 1
            info["master_elapsed_seconds"] += master_elapsed
            info["master_status"] = report.get("status", "skipped")
            info["master_lp_bound"] = report.get("lp_bound")
            master_available = info["master_status"] != "unavailable"
            fresh_duals = bool(report.get("duals"))
            duals = report.get("duals") or duals
            info["dual_rows"] = len(duals)
            candidate = _candidate(data, selected, best)
            misses = 0 if candidate is not best else misses + 1
            if candidate is not best:
                if extended:
                    info["priced_route_uses"] += sum(column in priced_sets for column in selected)
                best, source = candidate, "master"
                info["master_improvements"] += 1
                pool.extend(_columns(data, best))
            last_master = (
                epoch,
                info["native_pool_admissions"] + info["generated_columns"],
                best["objective_value"],
                misses,
            )
            _record(
                info,
                epoch=epoch,
                phase="master",
                status=info["master_status"],
                lp_bound=info["master_lp_bound"],
                cost=best["objective_value"],
                seconds=seconds,
                elapsed_seconds=master_elapsed,
            )

        available = epoch_end - time.monotonic()
        if (
            generation_budget
            and duals
            and (standard or fresh_duals)
            and best["objective_value"] > 0
            and available > 0.02
        ):
            generation_start = time.monotonic()
            generation_end = min(epoch_end, generation_start + generation_budget * 0.75)
            previous = info["generated_columns"]
            if extended:
                # Share the original generation slice between the two pricers.
                split = generation_start + 0.50 * (generation_end - generation_start)
                _generate(data, pool, duals, split, info)
                before = set(pool)
                candidate = add_priced(data, pool, duals, best, generation_end, info)
                priced_sets.intersection_update(pool)
                priced_sets.update(column for column in pool if column not in before)
                if candidate is not best:
                    best, source = candidate, "complement"
                    pool.extend(_columns(data, best))
            else:
                _generate(data, pool, duals, generation_end, info)
            # The new columns are available to the next global master. A short
            # local pass can also use them before this epoch hands off its elite.
            seconds = min(epoch_end - time.monotonic(), generation_budget * 0.25)
            if info["generated_columns"] > previous and seconds > 0.005:
                selected = pool.optimize(
                    _columns(data, best),
                    seconds=seconds,
                    seed=master_rng.randrange(1 << 31),
                    use_highs=False,
                )
                candidate = _candidate(data, selected, best)
                if candidate is not best:
                    best, source = candidate, "generation"
                    info["generation_improvements"] += 1
                    pool.extend(_columns(data, best))
            info["generation_elapsed_seconds"] += time.monotonic() - generation_start
        if (
            repair_budget
            and master_available
            and best["objective_value"] > 0
            and epoch_end - time.monotonic() >= _MIN_MASTER
        ):
            report = {}
            repair_start = time.monotonic()
            if extended and len(best["routes"]) >= 8:
                size = 8 + 4 * (info["large_repairs"] % 5)
                candidate = repair_large(
                    data, best, pool, duals, master_rng, size, epoch_end, report
                )
                info["large_repairs"] += 1
                info["large_improvements"] += int(candidate is not best)
            else:
                candidate = _repair(
                    data, best, pool, duals, master_rng, min(6, 3 + stall), epoch_end, report
                )
            repair_elapsed = time.monotonic() - repair_start
            info["repair_elapsed_seconds"] += repair_elapsed
            if report:
                status = report.get("status", "skipped")
                info["repairs"]["calls"] += 1
                info["repairs"]["optimal"] += int(status == "optimal")
                if candidate is not best:
                    best, source = candidate, "repair"
                    info["repairs"]["improvements"] += 1
                    pool.extend(_columns(data, best))
                _record(
                    info,
                    epoch=epoch,
                    phase="repair",
                    status=status,
                    routes=report["routes"],
                    cost=best["objective_value"],
                    elapsed_seconds=repair_elapsed,
                )
        stall = stall + 1 if best["objective_value"] == epoch_cost else 0

    info["pool_size"] = len(pool)
    info["cost"] = best["objective_value"]
    info["elapsed_seconds"] = time.monotonic() - started
    if stats is not None:
        stats.update(info)
    return best
