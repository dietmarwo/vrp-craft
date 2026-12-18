"""Run paired fixed-region repair on saved incumbent panels."""

import argparse
from array import array
import hashlib
import itertools
import json
import os
from pathlib import Path
import resource
import statistics
import subprocess
import sys
import time

from vrp_craft import __version__ as vrp_version
from vrp_craft import vrpddp

ARMS = ("R0", "R1", "R2", "RR", "R2N")
BUDGETS = (50, 200, 500)
WORK = {50: 75_000, 200: 300_000, 500: 750_000}


def compact(value):
    return json.dumps(value, separators=(",", ":"))


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read(path):
    raw = path.read_bytes()
    return json.loads(raw), sha(raw)


def append(file, obj):
    file.write(compact(obj) + "\n")
    file.flush()


def checked_routes(instance, rows, cost):
    """Walk the raw service sequences independently before depot wrapping."""
    n = instance["num_customers"]
    q = instance["vehicle_capacity"]
    matrix = instance["distance_matrix"]
    orders = {c["id"]: (c["delivery_demand"], c["pickup_demand"]) for c in instance["customers"]}
    visited, computed, wrapped, details = set(), 0, [], []
    for row in rows:
        if not row or any(type(x) is not int or x < 1 or x > 2 * n for x in row):
            raise ValueError("invalid raw service route")
        load = sum(orders[x][0] for x in row if x <= n)
        if not 0 <= load <= q:
            raise ValueError("invalid initial load")
        prior = 0
        details_row = [{"node_id": 0, "role": "depot", "customer_id": 0, "delivery": 0, "pickup": 0}]
        for x in row:
            if x in visited or prior == x + n:
                raise ValueError("duplicate service or immediate pickup–delivery")
            visited.add(x)
            loc = (x - 1) % n + 1
            previous = (prior - 1) % n + 1 if prior else 0
            d, p = orders[loc]
            drop, collect = (d, 0) if x <= n else (0, p)
            load += collect - drop
            if not 0 <= load <= q:
                raise ValueError("invalid prefix load")
            computed += matrix[previous][loc]
            details_row.append({"node_id": x, "role": "linehaul" if x <= n else "backhaul",
                                "customer_id": loc, "delivery": drop, "pickup": collect})
            prior = x
        computed += matrix[(prior - 1) % n + 1][0]
        wrapped.append([0, *row, 0])
        details.append([*details_row, details_row[0]])
    if len(visited) != 2 * n or computed != cost:
        raise ValueError("coverage or declared cost mismatch")
    answer = {"objective_value": cost, "routes": wrapped, "routes_detailed": details}
    if vrpddp.validate_solution(instance, answer) != computed:
        raise ValueError("vrpddp.validate_solution disagrees")
    return answer


def encoded(instance, incumbent):
    customers = sorted(instance["customers"], key=lambda c: c["id"])
    routes = incumbent["routes"]
    words = array("q", [instance["num_customers"], instance["vehicle_capacity"],
                        incumbent["objective_value"]])
    words.extend(c["delivery_demand"] for c in customers)
    words.extend(c["pickup_demand"] for c in customers)
    words.extend(itertools.chain.from_iterable(instance["distance_matrix"]))
    words.append(len(routes))
    for row in routes:
        words.append(len(row) - 2)
        words.extend(row[1:-1])
    if sys.byteorder != "little":
        words.byteswap()
    return words.tobytes()


def resources():
    own = resource.getrusage(resource.RUSAGE_SELF)
    child = resource.getrusage(resource.RUSAGE_CHILDREN)
    return (own.ru_utime + own.ru_stime + child.ru_utime + child.ru_stime,
            own.ru_maxrss, child.ru_maxrss)


class InvalidAnswer(ValueError):
    def __init__(self, detail, raw):
        super().__init__(detail)
        self.raw = raw


def invoke(binary, arm, instance, incumbent, method, budget, reserve_ns, seed):
    limit_ns = budget * 1_000_000
    work = WORK[budget] if method == "fixed" else 0
    baseline = {"objective_value": incumbent["objective_value"], "routes": incumbent["routes"]}
    cpu_start, _, _ = resources()
    started_wall = time.time_ns()
    started = time.perf_counter_ns()
    data = encoded(instance, incumbent)
    native_ns = 0 if work else max(1, limit_ns - reserve_ns - (time.perf_counter_ns() - started))
    run = None
    status = "process_timeout"
    timeout = None if work else max(0.001, (limit_ns - (time.perf_counter_ns() - started)) / 1e9)
    try:
        run = subprocess.run([str(binary), arm, str(native_ns), str(work), str(seed)],
                             input=data, capture_output=True, timeout=timeout, check=True)
    except subprocess.TimeoutExpired:
        pass
    except subprocess.CalledProcessError as failure:
        raise InvalidAnswer("native repair failed", {
            "returncode": failure.returncode,
            "stderr": failure.stderr.decode(errors="replace"),
            "stdout": failure.stdout.decode(errors="replace"),
        }) from failure

    try:
        raw = json.loads(run.stdout) if run is not None else None
    except ValueError as failure:
        raise InvalidAnswer("malformed native witness", {
            "stdout": run.stdout.decode(errors="replace"), "stderr": run.stderr.decode(errors="replace"),
        }) from failure
    if raw is not None and raw["stop"] == "invalid":
        raise InvalidAnswer("Rust reported a cost, feasibility or coverage discrepancy", raw)
    validation_ns = 0
    answer = baseline
    if raw is not None:
        validation_started = time.perf_counter_ns()
        try:
            answer = checked_routes(instance, raw["routes"], raw["cost"])
            if answer["objective_value"] > baseline["objective_value"]:
                raise ValueError("the checked operator discarded a better incumbent")
        except ValueError as failure:
            raise InvalidAnswer(str(failure), raw) from failure
        validation_ns = time.perf_counter_ns() - validation_started
        status = raw["stop"]
    elapsed_ns = time.perf_counter_ns() - started
    if method == "timed" and (elapsed_ns > limit_ns or status in {"time", "process_timeout"}):
        if status in {"completed", "admission"}:
            status = "validation_deadline"
        answer = baseline
    process_cpu, own_hwm, children_hwm = resources()
    return {
        "action": status, "wall_ns": elapsed_ns, "validation_ns": validation_ns,
        "cpu_s": process_cpu - cpu_start, "start_unix_ns": started_wall,
        "end_unix_ns": time.time_ns(), "children_hwm_kib_cumulative": children_hwm,
        "parent_hwm_kib_cumulative": own_hwm, "max_active_children": 1,
        "native_limit_ns": native_ns, "work_limit": work or None,
        "validation_reserve_ns": reserve_ns, "checked": True,
        "output": {"objective_value": answer["objective_value"], "routes": answer["routes"]},
        "native": raw,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--panel", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--method", choices=("fixed", "timed"), required=True)
    parser.add_argument("--modes", default="gross,net")
    parser.add_argument("--budgets", default="50,200,500")
    parser.add_argument("--arms", default=",".join(ARMS))
    parser.add_argument("--cases")
    parser.add_argument("--repeat", type=int, default=0)
    parser.add_argument("--counterbalance", action="store_true",
                        help="alternate mode order by case and reverse the primary arm order")
    parser.add_argument("--seed", type=int, default=530)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()

    binary = args.binary.resolve()
    binary_sha = sha(binary.read_bytes())
    modes = args.modes.split(",")
    arms = args.arms.split(",")
    cases = [path for path in sorted(args.panel.iterdir()) if path.is_dir()]
    if args.cases:
        names = set(args.cases.split(","))
        cases = [p for p in cases if p.name in names]
        if len(cases) != len(names):
            raise ValueError("a selected case is absent")
    budgets = [int(i) for i in args.budgets.split(",")]
    if not cases:
        parser.error("the panel contains no selected case directories")
    if set(modes) - {"gross", "net", "archived"} or ("archived" in modes and len(modes) != 1):
        parser.error("select gross and/or net, or archived as a separate diagnostic")
    if set(arms) - set(ARMS) or set(budgets) - set(BUDGETS):
        parser.error("unrecognized arm or budget")
    for path in cases:
        for mode in modes:
            names = {"archived": ("old.json",), "gross": ("full.json",),
                     "net": tuple(f"short{b}.json" for b in budgets)}[mode]
            for name in ("input.json", *names):
                if not (path / name).is_file():
                    raise FileNotFoundError(path / name)

    with args.output.open("x") as ledger:
        for case_index, path in enumerate(cases):
            instance, instance_sha = read(path / "input.json")

            def solution(name):
                row, digest = read(path / name)
                return row.get("solution", row), digest

            full, full_sha = solution("old.json" if modes == ["archived"] else "full.json")
            mode_order = list(enumerate(modes))
            if args.counterbalance and (case_index + args.repeat) % 2:
                mode_order.reverse()
            for mode_index, mode in mode_order:
                for budget_index, budget in enumerate(budgets):
                    source = {"archived": "old.json", "gross": "full.json",
                              "net": f"short{budget}.json"}[mode]
                    incumbent, incumbent_sha = solution(source)
                    if any(
                        len(route) < 3 or type(route[0]) is not int or type(route[-1]) is not int
                        or route[0] != 0 or route[-1] != 0 for route in incumbent["routes"]
                    ):
                        raise ValueError(f"{path.name}: saved route has invalid depot endpoints")
                    sizes = sorted((len(route) - 2 for route in incumbent["routes"]), reverse=True)
                    eligible = len(sizes) >= 2 and sum(sizes[:2]) >= 6
                    samples = []
                    for _ in range(3):
                        before = time.perf_counter_ns()
                        checked_routes(instance, [r[1:-1] for r in incumbent["routes"]],
                                       incumbent["objective_value"])
                        samples.append(time.perf_counter_ns() - before)
                    reserve_ns = int(statistics.median(samples) * 1.25) + 1_500_000
                    if args.counterbalance:
                        offset = (case_index + mode_index + BUDGETS.index(budget)) % len(arms)
                    else:
                        offset = (case_index + mode_index + budget_index + args.repeat) % len(arms)
                    order = arms[offset:] + arms[:offset]
                    if (case_index + mode_index + args.repeat) % 2:
                        order.reverse()
                    for order_index, arm in enumerate(order):
                        try:
                            data = invoke(binary, arm, instance, incumbent, args.method, budget,
                                          reserve_ns, args.seed)
                        except InvalidAnswer as failure:
                            append(ledger, {
                                "case": path.name, "arm": arm, "mode": mode,
                                "budget_ms": budget, "method": args.method, "checked": False,
                                "input_sha256": instance_sha, "incumbent_sha256": incumbent_sha,
                                "failure": str(failure), "raw": failure.raw,
                            })
                            raise
                        append(ledger, {
                            "case": path.name, "budget_ms": budget, "mode": mode,
                            "method": args.method, "repeat": args.repeat, "arm": arm,
                            "order": order_index, "seed": args.seed, "cpu": sorted(os.sched_getaffinity(0)),
                            "release": vrp_version, "python": sys.version.split()[0],
                            "branch": "separate", "threads": 1, "binary_sha256": binary_sha,
                            "input_sha256": instance_sha, "full_sha256": full_sha,
                            "incumbent_sha256": incumbent_sha,
                            "output_route_sha256": sha(compact(data["output"]["routes"]).encode()),
                            "baseline_cost": full["objective_value"],
                            "input_cost": incumbent["objective_value"],
                            "eligible": arm == "R0" or eligible,
                            "validator_calibration_ns": samples,
                            "size": instance["num_customers"],
                            "layout": "clustered" if instance.get("clustered") else "uniform",
                            "load": path.name[1] if len(path.name) > 1 and path.name[1] in "LM" else "unspecified",
                            **data,
                        })
            print(path.name, flush=True)


if __name__ == "__main__":
    main()
