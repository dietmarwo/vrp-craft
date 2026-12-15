"""Compare fixed-iteration native and PyVRP ILS runs on generated matrices."""

import argparse
from hashlib import sha256
import importlib.metadata as metadata
import json
from math import isqrt
import os
from pathlib import Path
import subprocess
import sys
from time import perf_counter, process_time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "vrpddp"))
from verify import measure


MODES = ("joint", "separate")
METHODS = ("rust", "pyvrp")
REFERENCE = "0.14.1"
OPERATORS = ("Relocate1", "Relocate2", "Swap11", "Swap21", "Swap22", "SwapTails")


def instance(case):
    if case == "small":
        capacity = 10
        delivery = [2, 6, 3, 7, 5, 8, 4, 9, 1]
        pickup = [9, 2, 5, 1, 8, 3, 7, 4, 6]
        matrix = [
            [0 if i == j else 3 + (i * j * 7 + (i + j) * 13 + abs(i - j) * 5) % 53
             for j in range(10)]
            for i in range(10)
        ]
    else:
        state = 19
        capacity = 200
        count = 200

        def random_index(high):
            nonlocal state
            mask = (1 << 64) - 1
            state ^= (state << 13) & mask
            state ^= state >> 7
            state ^= (state << 17) & mask
            return state % high

        coordinates = [(random_index(1_000), random_index(1_000)) for _ in range(count + 1)]
        matrix = [
            [isqrt((a - x) ** 2 + (b - y) ** 2) for a, b in coordinates]
            for x, y in coordinates
        ]
        delivery = [random_index(60) for _ in range(count)]
        pickup = [random_index(60) for _ in range(count)]

    return {
        "num_customers": len(delivery),
        "vehicle_capacity": capacity,
        "distance_matrix": matrix,
        "customers": [
            {"id": i, "delivery_demand": d, "pickup_demand": p}
            for i, (d, p) in enumerate(zip(delivery, pickup), 1)
        ],
    }


def packed_json(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"))


def expand_result(case, routes, cost, mode):
    n = case["num_customers"]
    customers = {row["id"]: row for row in case["customers"]}
    depot = {"node_id": 0, "customer_id": 0, "role": "depot", "delivery": 0, "pickup": 0}
    expanded, detailed = [], []
    for route in routes:
        if mode == "joint":
            path = [service for i in route for service in (i, i + n)]
        else:
            path = route.copy()
            for i in range(1, len(path)):
                if path[i - 1] == path[i] + n:
                    path[i - 1], path[i] = path[i], path[i - 1]
        details = [depot]
        for service in path:
            customer = customers[service if service <= n else service - n]
            delivery = service <= n
            details.append({
                "node_id": service,
                "customer_id": customer["id"],
                "role": "linehaul" if delivery else "backhaul",
                "delivery": customer["delivery_demand"] if delivery else 0,
                "pickup": 0 if delivery else customer["pickup_demand"],
            })
        expanded.append([0, *path, 0])
        detailed.append([*details, depot])
    return {"routes": expanded, "routes_detailed": detailed, "objective_value": cost}


def rust(case, mode, iterations, seed):
    from vrp_craft import _native, vrpddp

    stats = {}
    started, cpu_started = perf_counter(), process_time()
    result = vrpddp.solve(
        case, strategy=mode, workers=1, time_limit=None, seed=seed, iterations=iterations,
        pool_limit=0, cooperate=False, master=False, stats=stats,
    )
    elapsed, cpu = perf_counter() - started, process_time() - cpu_started
    if vrpddp.validate_solution(case, result) != result["objective_value"]:
        raise ValueError("native validation disagrees with the reported objective")
    trace, = stats["ils_workers"]
    return result, elapsed, cpu, trace, metadata.version("vrp_craft"), _native.__file__


def pyvrp(case, mode, iterations, seed):
    import numpy as np
    import pyvrp as p
    from pyvrp import _pyvrp
    from pyvrp.IteratedLocalSearch import IteratedLocalSearchCallbacks
    from pyvrp.search import LocalSearch, OPERATORS as DEFAULT_OPERATORS, compute_neighbours
    from pyvrp.stop import MaxIterations

    version = metadata.version("pyvrp")
    if version != REFERENCE:
        raise ValueError(f"expected PyVRP {REFERENCE}, found {version}")

    class Trace(IteratedLocalSearchCallbacks):
        def __init__(self):
            self.iteration = 0
            self.best_events = []

        def on_best(self, best):
            self.best_events.append((self.iteration + 1, best.distance()))

        def on_iteration(self, current, candidate, best, evaluator):
            self.iteration += 1

    class Registration(p.PenaltyManager):
        def __init__(self, data):
            super().__init__(p.PenaltyParams().midpoint_penalties(data))
            self.count = 0
            self.feasible = 0
            self.batch_feasible = 0
            self.updates = []

        def register(self, solution):
            super().register(solution)
            self.count += 1
            if solution.is_feasible():
                self.feasible += 1
                self.batch_feasible += 1
            if self.count % 500 == 0:
                self.updates.append((self.count, self.penalties()[0][0], self.batch_feasible))
                self.batch_feasible = 0

    started, cpu_started = perf_counter(), process_time()
    n = case["num_customers"]
    clients = [
        p.Client(row["id"], delivery=[row["delivery_demand"]],
                 pickup=[row["pickup_demand"] if mode == "joint" else 0])
        for row in case["customers"]
    ]
    if mode == "separate":
        clients.extend(
            p.Client(row["id"], delivery=[0], pickup=[row["pickup_demand"]])
            for row in case["customers"]
        )
    matrix = np.array(case["distance_matrix"], dtype=np.int64)
    data = p.ProblemData(
        [p.Location(0, 0) for _ in range(n + 1)], clients, [p.Depot(0)],
        [p.VehicleType(n, [case["vehicle_capacity"]])], [matrix], [matrix],
    )
    rng = p.RandomNumberGenerator(seed=seed)
    local = LocalSearch(data, rng, compute_neighbours(data))
    operators = [op(data) for op in DEFAULT_OPERATORS if op.supports(data)]
    for operator in operators:
        local.add_operator(operator)
    attempted = dict.fromkeys(OPERATORS, 0)
    accepted = dict.fromkeys(OPERATORS, 0)

    def search(solution, evaluator, exhaustive=False):
        result = local(solution, evaluator, exhaustive=exhaustive)
        for operator in operators:
            name = type(operator).__name__
            stats = operator.statistics
            attempted[name] += stats.num_evaluations
            accepted[name] += stats.num_applications
        return result

    penalties, trace = Registration(data), Trace()
    random = p.Solution.make_random(data, rng)
    initial = search(random, penalties.max_cost_evaluator(), exhaustive=True)
    if initial.is_feasible():
        trace.best_events.append((0, initial.distance()))
    algorithm = p.IteratedLocalSearch(
        data, penalties, search, initial, p.IteratedLocalSearchParams(callbacks=trace),
    )
    outcome = algorithm.run(MaxIterations(iterations), collect_stats=False, display=False)
    elapsed, cpu = perf_counter() - started, process_time() - cpu_started
    if not outcome.best.is_feasible():
        raise ValueError("PyVRP failed to find a feasible cover")
    routes = [
        [visit.idx + 1 for visit in route if visit.is_client()]
        for route in outcome.best.routes()
    ]
    result = expand_result(case, routes, outcome.cost(), mode)
    return result, elapsed, cpu, {
        "iterations": trace.iteration,
        "best_events": trace.best_events,
        "attempted_moves": list(attempted.values()),
        "accepted_moves": list(accepted.values()),
        "feasible_candidates": penalties.feasible,
        "penalty_updates": penalties.updates,
    }, version, _pyvrp.__file__


def run_worker(args):
    if args.cpu is not None:
        os.sched_setaffinity(0, {args.cpu})
    case = instance(args.case)
    method = {"rust": rust, "pyvrp": pyvrp}[args.worker]
    witness, elapsed, cpu, trace, version, extension = method(
        case, args.mode, args.iterations, args.seed,
    )
    if trace["iterations"] != args.iterations:
        raise ValueError(f"expected {args.iterations} iterations, got {trace['iterations']}")
    metrics = measure(case, witness)
    if metrics["route_count"] > case["num_customers"]:
        raise ValueError("witness uses too many vehicles")
    record = {
        "version": version,
        "extension_sha256": sha256(Path(extension).read_bytes()).hexdigest(),
        "python": sys.version.split()[0],
        "witness": witness,
        "trace": trace,
        "elapsed_seconds": elapsed,
        "process_cpu_seconds": cpu,
        "metrics": metrics,
    }
    print(packed_json(record))


def run_process(args, case, mode, method):
    setup = dict(os.environ, OMP_NUM_THREADS="1", OPENBLAS_NUM_THREADS="1",
                 MKL_NUM_THREADS="1", NUMEXPR_NUM_THREADS="1")
    interpreter = getattr(args, f"{method}_python")
    if method == "rust" and args.rust_path:
        setup["PYTHONPATH"] = str(args.rust_path.resolve())
    command = [
        interpreter, str(Path(__file__).resolve()), "--worker", method, "--case", case,
        "--mode", mode, "--iterations", str(args.iterations), "--seed", str(args.seed),
    ]
    if args.cpu is not None:
        command.extend(("--cpu", str(args.cpu)))
    started = perf_counter()
    complete = subprocess.run(command, capture_output=True, text=True, env=setup, check=False)
    elapsed = perf_counter() - started
    if complete.returncode:
        raise RuntimeError(f"{method} failed:\n{complete.stdout}\n{complete.stderr}")
    record = json.loads(complete.stdout)
    record["subprocess_seconds"] = elapsed
    return record


def differences(rust_row, reference_row):
    differences = {}
    for key in ("attempted_moves", "accepted_moves", "feasible_candidates", "penalty_updates",
                "best_events"):
        native = rust_row["trace"][key]
        reference = reference_row["trace"][key]
        if key == "best_events":
            native = [[iteration, cost] for iteration, _, cost in native]
        if native != reference:
            differences[key] = {"rust": native, "pyvrp": reference}
    if rust_row["metrics"]["cost"] != reference_row["metrics"]["cost"]:
        differences["cost"] = {
            method: result["metrics"]["cost"]
            for method, result in zip(METHODS, (rust_row, reference_row))
        }
    return differences


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=("small", "large"))
    parser.add_argument("--mode", choices=MODES)
    parser.add_argument("--iterations", type=int, default=1_000)
    parser.add_argument("--seed", type=int, default=530)
    parser.add_argument("--repeats", type=int, default=1)
    parser.add_argument("--cpu", type=int)
    parser.add_argument("--rust-python", default=sys.executable)
    parser.add_argument("--pyvrp-python", default=sys.executable)
    parser.add_argument("--rust-path", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--worker", choices=METHODS, help=argparse.SUPPRESS)
    args = parser.parse_args()

    if args.iterations < 1 or args.repeats < 1 or not 0 <= args.seed < 1 << 32:
        parser.error("positive iterations and repeats and a uint32 seed are required")
    if args.worker:
        run_worker(args)
        return
    if args.output is None:
        parser.error("--output is required")

    got_difference = False
    with args.output.open("w", encoding="utf-8") as out:
        for case in [args.case] if args.case else ("small", "large"):
            digest = sha256(packed_json(instance(case)).encode()).hexdigest()
            for mode in [args.mode] if args.mode else MODES:
                for trial in range(args.repeats):
                    order = METHODS if trial % 2 == 0 else METHODS[::-1]
                    results = {method: run_process(args, case, mode, method) for method in order}
                    mismatch = differences(results["rust"], results["pyvrp"])
                    out.write(packed_json({
                        "case": case, "case_sha256": digest, "trial": trial,
                        "mode": mode, "seed": args.seed, "iterations": args.iterations,
                        "cpu": args.cpu, "order": order, "differences": mismatch, **results,
                    }) + "\n")
                    out.flush()
                    got_difference |= bool(mismatch)

    if got_difference:
        raise SystemExit("fixed-work trajectories differ; see the output rows")


if __name__ == "__main__":
    main()
