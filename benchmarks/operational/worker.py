#!/usr/bin/env python3
"""One cold-process operational comparator or deterministic replay/repair."""

import argparse
import json
from pathlib import Path
import time

from problem import load, route_file


def insertion(problem, route, node):
    edges = list(zip([0, *route], [*route, 0]))
    return min((problem.matrix[a][node] + problem.matrix[node][b] - problem.matrix[a][b], i)
               for i, (a, b) in enumerate(edges))


def repair(problem, previous, deadline_ns):
    """Keep usable route order, remove overload, then insert pending stops deterministically."""
    routes = [[] for _ in range(problem.vehicles)]
    demand = problem.demands
    seen = set()
    for bucket, prior in zip(routes, previous):
        for node in prior:
            if node not in seen:
                bucket.append(node)
                seen.add(node)
        load = sum(demand[node] for node in bucket)
        while load > problem.capacity:
            node = max(bucket, key=lambda n: (demand[n], n))
            bucket.remove(node)
            seen.remove(node)
            load -= demand[node]
    remaining = set(range(1, len(problem.ids))) - seen
    for node in sorted(remaining, key=lambda n: (-demand[n], n)):
        if time.perf_counter_ns() >= deadline_ns:
            return None
        possible = [(target, route) for target, route in enumerate(routes)
                    if sum(demand[stop] for stop in route) + demand[node] <= problem.capacity]
        if not possible:
            return None
        _, _, pos, target = min((int(bool(route)) if problem.exact else 0,
                                  *insertion(problem, route, node), target)
                                 for target, route in possible)
        routes[target].insert(pos, node)
    if problem.exact:
        for empty in [route for route in routes if not route]:
            candidates = [(problem.matrix[0][node] + problem.matrix[node][0], target, pos)
                          for target, route in enumerate(routes) if len(route) > 1
                          for pos, node in enumerate(route)]
            if not candidates or time.perf_counter_ns() >= deadline_ns:
                return None
            _, target, pos = min(candidates)
            empty.append(routes[target].pop(pos))
    result = [route for route in routes if route]
    try:
        problem.check(result)
    except ValueError:
        return None
    return result


def solve(args, stream):
    start_ns = time.perf_counter_ns()
    problem = load(args.instance, args.fleet, args.exact)
    previous = route_file(args.previous)[0] if args.previous else None
    projected = problem.internal(previous, project=True) if previous is not None else None
    best = None

    def observe(metrics):
        if time.perf_counter_ns() < args.deadline_ns:
            stream.write("metrics " + json.dumps({k: v for k, v in metrics.items() if v is not None},
                                                   allow_nan=False, default=str) + "\n")
            stream.flush()

    def emit(routes, *, bound=None, gap=None):
        nonlocal best
        if time.perf_counter_ns() >= args.deadline_ns:
            return None
        try:
            cost = problem.check(routes)
        except ValueError:
            return None
        if time.perf_counter_ns() >= args.deadline_ns:
            return None
        if bound is not None or gap is not None:
            observe({"bound": bound, "gap": gap})
        if best is None or cost < best:
            elapsed_ms = (time.perf_counter_ns() - start_ns) / 1e6
            stream.write(f"incumbent iteration=NA elapsed_ms={elapsed_ms:.6f}\n")
            stream.write(problem.route_text(routes, cost))
            stream.flush()
            best = cost
        return cost

    if args.arm == "reuse":
        try:
            cost = emit(problem.internal(previous))
        except ValueError:
            cost = None
        result = {"status": "solved" if cost is not None else "no_solution",
                  "reason": "previous_routes_feasible" if cost is not None else "previous_routes_infeasible",
                  "objective": cost, "warm_start": "accepted" if cost is not None else "rejected"}
    elif args.arm == "repair":
        try:
            direct_cost = emit(problem.internal(previous))
        except ValueError:
            direct_cost = None
        repaired = repair(problem, projected, args.deadline_ns) if direct_cost is None else None
        repaired_cost = emit(repaired) if repaired is not None else None
        cost = direct_cost if direct_cost is not None else repaired_cost
        result = {"status": "solved" if cost is not None else "no_solution", "objective": cost,
                  "reason": "repair_found_plan" if repaired_cost is not None else (
                      "previous_routes_feasible" if direct_cost is not None else "repair_failed"),
                  "warm_start": "repaired" if repaired_cost is not None else (
                      "accepted" if direct_cost is not None else "rejected")}
    else:
        from adapters import solve as solve_external

        result = solve_external(args.arm, matrix=problem.matrix, demands=problem.demands,
                                capacity=problem.capacity, vehicles=problem.vehicles,
                                exact=problem.exact, previous=projected, seed=args.seed,
                                deadline_ns=args.deadline_ns, emit=emit, config=json.loads(args.config),
                                archive=args.archive, observe=observe)
    observe(result)
    if result["status"] in ("unavailable", "error"):
        return 5 if result["status"] == "unavailable" else 2
    if result["status"] == "infeasible":
        return 4
    return 0 if best is not None else 3


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arm", choices=("reuse", "repair", "ortools", "gurobi"))
    parser.add_argument("instance", type=Path)
    parser.add_argument("--stream", type=Path, required=True)
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--fleet", type=int, required=True)
    parser.add_argument("--exact", action="store_true")
    parser.add_argument("--deadline-ns", type=int, required=True)
    parser.add_argument("--previous", type=Path)
    parser.add_argument("--config", default="null")
    parser.add_argument("--archive", type=Path)
    args = parser.parse_args()
    with args.stream.open("x") as stream:
        raise SystemExit(solve(args, stream))


if __name__ == "__main__":
    main()
