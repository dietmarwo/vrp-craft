#!/usr/bin/env python3
"""Qualify vrp_craft.rich against a standalone exhaustive Python oracle."""

import argparse
from collections import Counter
from dataclasses import dataclass, replace
from functools import lru_cache
from itertools import combinations_with_replacement, permutations, product
import json
import platform
import random
from statistics import mean
from time import perf_counter

from vrp_craft import rich


WINDOWS, FLEET, ROBUST, EDGES = 1, 2, 4, 8
FEATURES = (
    (WINDOWS, "time_windows"),
    (FLEET, "heterogeneous_fleet"),
    (ROBUST, "uncertain_loads"),
    (EDGES, "required_edges"),
)
SEARCH_SEEDS = (17, 29, 43)


@dataclass
class Case:
    name: str
    features: list[str]
    seed: int
    problem: rich.Problem
    planted: list[list[rich.Visit]] | None
    forced_infeasibility: str | None


def protected_load(tasks, uncertainty, task_ids):
    nominal = sum(tasks[i].demand for i in task_ids)
    if isinstance(uncertainty, rich.Budgeted):
        deviations = sorted(
            (uncertainty.deviations[i] for i in task_ids), reverse=True
        )
        return nominal + sum(deviations[: uncertainty.gamma])
    if isinstance(uncertainty, rich.Scenarios):
        scenario_loads = [sum(row[i] for i in task_ids) for row in uncertainty.loads]
        return max([nominal, *scenario_loads])
    return nominal


def make_case(flags, sample, size=None):
    tiny = size is None
    count = 4 + sample % 4 if tiny else size
    seed = 20260419 + flags * 103 + sample * 251 + (0 if tiny else size)
    rng = random.Random(seed)
    fleet = 2 + int(bool(flags & FLEET) and sample % 2 == 1) if tiny else size // 6
    vehicle_ids = range(fleet)
    depots = [2 * count + (i if flags & FLEET else 0) for i in vehicle_ids]
    vertices = max(depots) + 1
    cost = [
        [0 if a == b else rng.randrange(20) for b in range(vertices)]
        for a in range(vertices)
    ]
    time = [
        [0 if a == b else rng.randint(1, 13) for b in range(vertices)]
        for a in range(vertices)
    ]

    # Plant a strict directed triangle inequality violation for both matrices.
    triangle = {(0, 1), (0, 2), (2, 1)}
    cost[0][1], cost[0][2], cost[2][1] = 19, 1, 1
    time[0][1], time[0][2], time[2][1] = 13, 1, 1

    tasks = []
    for task_id in range(count):
        modes = [rich.Mode(task_id, task_id, rng.randrange(9), rng.randrange(5))]
        if flags & EDGES and task_id % 2 == 0:
            opposite = count + task_id
            modes = [rich.Mode(task_id, opposite, rng.randrange(9), rng.randrange(5))]
            if task_id % 4 == 0:
                modes.append(rich.Mode(opposite, task_id, rng.randrange(9), rng.randrange(5)))
        tasks.append(rich.Task(modes, rng.randint(1, 7), 0, 10_000))

    order = list(range(count))
    rng.shuffle(order)
    planted = [[] for _ in vehicle_ids]
    for position, task_id in enumerate(order):
        vehicle_id = position % fleet
        task = tasks[task_id]
        planted[vehicle_id].append(rich.Visit(task_id, rng.randrange(len(task.modes))))
        if flags & FLEET and task_id % 3 != 0:
            eligible = [vehicle_id]
            if task_id % 3 == 2:
                eligible.append((vehicle_id + 1) % fleet)
            tasks[task_id] = replace(task, eligible=eligible)

    uncertainty = None
    if flags & ROBUST:
        if sample % 2 == 0:
            gamma = {0: 0, 2: 1, 4: count, 6: 2}[sample]
            uncertainty = rich.Budgeted(gamma, [rng.randrange(5) for _ in tasks])
        else:
            loads = [[t.demand - 1 for t in tasks]]
            loads.extend([rng.randrange(t.demand + 5) for t in tasks] for _ in range(3))
            uncertainty = rich.Scenarios(loads)

    available = set(triangle)
    shifts = []
    capacities = []
    for vehicle_id, route in enumerate(planted):
        depot = depots[vehicle_id]
        start = 2 * vehicle_id if flags & WINDOWS and flags & FLEET else 0
        clock = start
        previous = depot
        for visit in route:
            task = tasks[visit.task]
            mode = task.modes[visit.mode]
            available.add((previous, mode.entry))
            clock += time[previous][mode.entry]
            if flags & WINDOWS:
                clock += rng.randrange(5)
                slack = rng.choice((0, 1, 4)) if tiny else rng.randint(12, 35)
                tasks[visit.task] = replace(task, open=clock, close=clock + slack)
            clock += mode.duration
            previous = mode.exit
        available.add((previous, depot))
        finish = clock + time[previous][depot]
        shifts.append((start, finish if flags & WINDOWS else 10_000))
        capacity = protected_load(tasks, uncertainty, [visit.task for visit in route])
        capacity += rng.randrange(3) if tiny else rng.randint(6, 12)
        capacities.append(capacity)
    if not flags & FLEET:
        capacities = [max(capacities)] * fleet
        shifts = [(0, max(end for _, end in shifts))] * fleet

    for a in range(vertices):
        for b in range(vertices):
            if a != b and (a, b) not in available and rng.randrange(8) == 0:
                cost[a][b] = time[a][b] = -1

    vehicles = [
        rich.Vehicle(
            depots[i],
            capacities[i],
            rng.randrange(17) if flags & FLEET else 0,
            rng.randrange(4) if flags & FLEET else 1,
            *shifts[i],
        )
        for i in vehicle_ids
    ]

    forced = None
    if tiny and sample == 6:
        if flags & ROBUST:
            excessive = max(capacities) + 1
            uncertainty = rich.Budgeted(2, [excessive, *uncertainty.deviations[1:]])
            forced = "budgeted_overload"
        elif flags & WINDOWS:
            tasks[0] = replace(tasks[0], open=0, close=0)
            forced = "unreachable_window"
        elif flags & EDGES:
            for mode in tasks[0].modes:
                for other in range(vertices):
                    if other != mode.exit:
                        cost[mode.exit][other] = time[mode.exit][other] = -1
            forced = "unreachable_exit"
        else:
            tasks[0] = replace(tasks[0], demand=max(capacities) + 1)
            forced = "nominal_overload"
    if tiny and sample == 7:
        if flags & ROBUST:
            loads = [list(row) for row in uncertainty.loads]
            loads[-1][0] = max(capacities) + 1
            uncertainty = rich.Scenarios(loads)
            forced = "scenario_overload"
        elif flags & FLEET:
            tasks[0] = replace(tasks[0], eligible=[0])
            vehicles[0] = replace(vehicles[0], capacity=0)
            forced = "eligible_vehicle_overload"
        else:
            capacity = (sum(task.demand for task in tasks) - 1) // fleet
            vehicles = [replace(vehicle, capacity=capacity) for vehicle in vehicles]
            forced = "aggregate_capacity_shortfall"

    name = f"tiny-{flags:02d}-{sample}" if tiny else f"large-{size}-{sample}"
    return Case(
        name,
        [name for feature, name in FEATURES if flags & feature],
        seed,
        rich.Problem(cost, time, tasks, vehicles, uncertainty),
        planted if forced is None else None,
        forced,
    )


def route_details(problem, vehicle_id, route):
    """Recompute one route from input fields, or return None for infeasibility."""
    vehicle = problem.vehicles[vehicle_id]
    if not route:
        return rich.RouteInfo(0, 0, 0, vehicle.start, [])
    clock, previous = vehicle.start, vehicle.depot
    total = 0
    stops = []
    task_ids = []
    for task_id, mode_id in route:
        if not 0 <= task_id < len(problem.tasks):
            return None
        task = problem.tasks[task_id]
        if task.eligible and vehicle_id not in task.eligible:
            return None
        if not 0 <= mode_id < len(task.modes):
            return None
        mode = task.modes[mode_id]
        travel_time = problem.time[previous][mode.entry]
        travel_cost = problem.cost[previous][mode.entry]
        if min(travel_time, travel_cost) < 0:
            return None
        arrival = clock + travel_time
        start = max(arrival, task.open)
        if start > task.close:
            return None
        clock = start + mode.duration
        stops.append(rich.Stop(arrival, start, clock))
        previous = mode.exit
        total += travel_cost + mode.cost
        task_ids.append(task_id)
    back_time = problem.time[previous][vehicle.depot]
    back_cost = problem.cost[previous][vehicle.depot]
    finish = clock + back_time
    if min(back_time, back_cost) < 0 or finish > vehicle.end:
        return None
    load = protected_load(problem.tasks, problem.uncertainty, task_ids)
    if load > vehicle.capacity:
        return None
    return rich.RouteInfo(
        vehicle.fixed + vehicle.rate * (total + back_cost),
        sum(problem.tasks[i].demand for i in task_ids),
        load,
        finish,
        stops,
    )


def independent_audit(problem, plan):
    if len(plan) != len(problem.vehicles):
        raise ValueError("wrong number of vehicle routes")
    routes = [[(visit.task, visit.mode) for visit in route] for route in plan]
    seen = [task_id for route in routes for task_id, _ in route]
    if sorted(seen) != list(range(len(problem.tasks))):
        raise ValueError("task coverage or multiplicity differs")
    details = []
    for vehicle_id, route in enumerate(routes):
        detail = route_details(problem, vehicle_id, route)
        if detail is None:
            raise ValueError(f"vehicle {vehicle_id} has an infeasible route")
        details.append(detail)
    return rich.Audit(sum(detail.cost for detail in details), details)


def oracle(problem):
    """Enumerate complete plans via every order, vehicle split, and mode product."""
    num_tasks = len(problem.tasks)
    num_vehicles = len(problem.vehicles)
    mode_choices = [range(len(task.modes)) for task in problem.tasks]
    splits = [
        tuple(zip((0, *cuts), (*cuts, num_tasks)))
        for cuts in combinations_with_replacement(range(num_tasks + 1), num_vehicles - 1)
    ]

    @lru_cache(maxsize=None)
    def route_cost(vehicle_id, route):
        detail = route_details(problem, vehicle_id, route)
        return None if detail is None else detail.cost

    best = None
    for order in permutations(range(num_tasks)):
        for modes in product(*(mode_choices[task_id] for task_id in order)):
            visits = tuple(zip(order, modes))
            for split in splits:
                total = 0
                for vehicle_id, (left, right) in enumerate(split):
                    cost = route_cost(vehicle_id, visits[left:right])
                    if cost is None:
                        break
                    total += cost
                else:
                    if best is None or total < best:
                        best = total
    return best


def check_outcome(problem, outcome, max_work, exact, warm_cost):
    errors = []
    independent_cost = None
    if outcome.status not in {"optimal", "infeasible", "feasible", "no_incumbent"}:
        errors.append("unknown solver status")
    if outcome.stop not in {"complete", "time_limit", "work_limit", "search_exhausted"}:
        errors.append("unknown stop reason")
    if not 0 <= outcome.work <= max_work:
        errors.append("reported work is outside the configured budget")
    if outcome.improvements < 0:
        errors.append("negative improvement count")
    if not exact and outcome.status in {"optimal", "infeasible"}:
        errors.append("heuristic returned a proof status")
    has_plan = outcome.plan is not None
    if has_plan != (outcome.status in {"optimal", "feasible"}):
        errors.append("status does not match presence of a plan")
    if warm_cost is not None and not has_plan:
        errors.append("checked warm incumbent was lost")
    if not has_plan:
        if outcome.cost is not None:
            errors.append("reported a cost without a plan")
        return independent_cost, errors
    try:
        expected = independent_audit(problem, outcome.plan)
        independent_cost = expected.cost
        if outcome.cost != independent_cost:
            errors.append("reported cost differs from independent cost")
        if warm_cost is not None and independent_cost > warm_cost:
            errors.append("returned an incumbent worse than the checked warm start")
        if rich.check(problem, outcome.plan) != expected:
            errors.append("public checker disagrees with the independent plan audit")
    except (AttributeError, IndexError, TypeError, ValueError) as exc:
        errors.append(f"plan audit failed: {exc}")
    return independent_cost, errors


UNTIL_LIMIT = False


def run(problem, seed, max_work, *, exact=False, warm=None, warm_cost=None):
    start = perf_counter()
    try:
        outcome = rich.solve(
            problem, seed=seed, max_work=max_work, exact=exact, warm=warm,
            until_limit=UNTIL_LIMIT and not exact,
        )
    except (RuntimeError, TypeError, ValueError) as exc:
        return {
            "seed": seed,
            "max_work": max_work,
            "seconds": perf_counter() - start,
            "status": "error",
            "invalid": [f"solve raised {type(exc).__name__}: {exc}"],
            "independent_cost": None,
        }
    elapsed = perf_counter() - start
    checked_cost, errors = check_outcome(problem, outcome, max_work, exact, warm_cost)
    return {
        "seed": seed,
        "max_work": max_work,
        "seconds": elapsed,
        "status": outcome.status,
        "stop": outcome.stop,
        "work": outcome.work,
        "improvements": outcome.improvements,
        "cost": outcome.cost,
        "independent_cost": checked_cost,
        "invalid": errors,
    }


def describe(case):
    uncertainty = case.problem.uncertainty
    kind, gamma = "nominal", None
    if isinstance(uncertainty, rich.Budgeted):
        kind, gamma = "budgeted", uncertainty.gamma
    if isinstance(uncertainty, rich.Scenarios):
        kind = "scenarios"
    return {
        "case": case.name,
        "features": case.features,
        "instance_seed": case.seed,
        "tasks": len(case.problem.tasks),
        "vehicles": len(case.problem.vehicles),
        "uncertainty": kind,
        "gamma": gamma,
        "forced_infeasibility": case.forced_infeasibility,
    }


def qualify_tiny(case, exact_work, heuristic_work):
    start = perf_counter()
    optimum = oracle(case.problem)
    elapsed = perf_counter() - start
    generation_mismatch = (optimum is None) != (case.planted is None)
    if case.planted is not None:
        planted_cost = independent_audit(case.problem, case.planted).cost
        generation_mismatch |= optimum is None or planted_cost < optimum
    exact = run(case.problem, case.seed, exact_work, exact=True)
    heuristic = run(case.problem, case.seed, heuristic_work)
    expected_status = "infeasible" if optimum is None else "optimal"
    proof_disagreement = (
        exact["status"] != expected_status
        or exact.get("stop") != "complete"
        or (optimum is not None and exact["independent_cost"] != optimum)
    )
    heuristic_cost = heuristic["independent_cost"]
    objective_mismatch = (
        exact["independent_cost"] != optimum
        or (heuristic_cost is not None and (optimum is None or heuristic_cost < optimum))
    )
    absolute_gap = None
    relative_gap = None
    if optimum is not None and heuristic_cost is not None and heuristic_cost >= optimum:
        absolute_gap = heuristic_cost - optimum
        relative_gap = absolute_gap / max(1, abs(optimum))
    return {
        **describe(case),
        "oracle_cost": optimum,
        "oracle_seconds": elapsed,
        "generation_mismatch": generation_mismatch,
        "proof_disagreement": proof_disagreement,
        "objective_mismatch": objective_mismatch,
        "exact": exact,
        "heuristic": heuristic,
        "missing_heuristic_incumbent": optimum is not None and heuristic_cost is None,
        "absolute_gap": absolute_gap,
        "relative_gap": relative_gap,
    }


def qualify_large(case, max_work):
    warm_cost = independent_audit(case.problem, case.planted).cost
    records = []
    for seed in SEARCH_SEEDS:
        cold = run(case.problem, seed, max_work)
        warm = run(case.problem, seed, max_work, warm=case.planted, warm_cost=warm_cost)
        records.append(
            {
                **describe(case),
                "planted_cost": warm_cost,
                "heuristic": cold,
                "warm": warm,
                "missing_heuristic_incumbent": cold["independent_cost"] is None,
            }
        )
    return records


def summarize(tiny, large):
    gaps = [row["relative_gap"] for row in tiny if row["relative_gap"] is not None]
    methods = [row[method] for row in tiny for method in ("exact", "heuristic")]
    methods += [row[method] for row in large for method in ("heuristic", "warm")]
    return {
        "tiny_cases": len(tiny),
        "tiny_feasible": sum(row["oracle_cost"] is not None for row in tiny),
        "tiny_infeasible": sum(row["oracle_cost"] is None for row in tiny),
        "tiny_cases_by_feature_set": dict(
            Counter("+".join(row["features"]) or "baseline" for row in tiny)
        ),
        "tiny_forced_infeasibilities": dict(
            Counter(row["forced_infeasibility"] for row in tiny if row["forced_infeasibility"])
        ),
        "proof_disagreements": sum(row["proof_disagreement"] for row in tiny),
        "objective_mismatches": sum(row["objective_mismatch"] for row in tiny),
        "generation_mismatches": sum(row["generation_mismatch"] for row in tiny),
        "invalid_answers": sum(bool(method["invalid"]) for method in methods),
        "tiny_missing_heuristic_incumbents": sum(
            row["missing_heuristic_incumbent"] for row in tiny
        ),
        "tiny_positive_heuristic_gaps": sum(gap > 0 for gap in gaps),
        "tiny_measured_heuristic_gaps": len(gaps),
        "tiny_mean_relative_gap": mean(gaps) if gaps else None,
        "tiny_max_relative_gap": max(gaps, default=None),
        "large_seeded_runs": len(large),
        "large_missing_heuristic_incumbents": sum(
            row["missing_heuristic_incumbent"] for row in large
        ),
        "large_missing_warm_incumbents": sum(
            row["warm"]["independent_cost"] is None for row in large
        ),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exact-work", type=int, default=500_000)
    parser.add_argument("--tiny-heuristic-work", type=int, default=2_000)
    parser.add_argument("--large-work", type=int, default=30_000)
    parser.add_argument(
        "--stress", action="store_true",
        help="Run a separate 40-instance cold and warm sweep instead of the standard suite.",
    )
    parser.add_argument(
        "--until-limit", action="store_true",
        help="Let heuristic runs continue until their work limit (until_limit=True).",
    )
    args = parser.parse_args()
    global UNTIL_LIMIT
    UNTIL_LIMIT = args.until_limit
    if min(args.exact_work, args.tiny_heuristic_work, args.large_work) < 0:
        parser.error("work budgets must be nonnegative")

    start = perf_counter()
    tiny = [] if args.stress else [
        qualify_tiny(make_case(flags, sample), args.exact_work, args.tiny_heuristic_work)
        for flags in range(16)
        for sample in range(8)
    ]
    cases = (
        [(size, sample) for size in (18, 30, 42, 54, 72) for sample in range(8)]
        if args.stress else [(24, 2), (36, 3)]
    )
    large = [
        row
        for size, sample in cases
        for row in qualify_large(make_case(15, sample, size), args.large_work)
    ]
    summary = summarize(tiny, large)
    report = {
        "python": platform.python_version(),
        "until_limit": args.until_limit,
        "platform": platform.platform(),
        "seconds": perf_counter() - start,
        "summary": summary,
        "tiny": tiny,
        "large": large,
    }
    print(json.dumps(report, indent=2, allow_nan=False))
    return int(
        any(
            summary[key]
            for key in (
                "proof_disagreements",
                "objective_mismatches",
                "generation_mismatches",
                "invalid_answers",
            )
        )
    )


if __name__ == "__main__":
    raise SystemExit(main())
