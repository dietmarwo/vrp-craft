#!/usr/bin/env python3
"""Run paired CVRP public benchmarks and preserve checked routes and raw results."""

import argparse
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import signal
import subprocess
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SOLVERS = ("rust-baseline", "rust-seed", "rust-pfd", "rust-ddd", "rust-en",
           "java-baseline", "hgs", "java-seed", "java-pfd", "java-ddd", "java-en")
PROFILES = {
    "routine": (3, ("iterations", "time")),
    "paper-x": (30, ("time",)),
    "paper-ags": (10, ("time",)),
    "paper-bks": (1, ("time",)),
}
MATTER = ("setup_ms", "search_ms", "first_feasible_ms", "selector_ms", "accepted_moves",
          "repairs", "selector_fallbacks", "selector_failures", "end_to_end_ms")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def read_instance(row):
    path = HERE / row["file"]
    if sha(path) != row["sha256"]:
        raise ValueError(f"{path}: instance checksum mismatch")
    sections = {}
    fields = {}
    current = None
    for line in path.read_text().splitlines():
        line = line.strip()
        if not line or line == "EOF":
            continue
        if line.endswith("_SECTION"):
            current = line
            sections[current] = []
        elif current is None:
            if ":" not in line and "NAME" not in fields and line == row["instance"]:
                fields["NAME"] = line
                continue
            key, value = line.split(":", 1)
            fields[key.strip()] = value.strip()
        else:
            sections[current].append(line.split())
    if fields["EDGE_WEIGHT_TYPE"] != "EUC_2D":
        raise ValueError(f"{path}: expected EUC_2D")
    coords = {int(n): (float(x), float(y)) for n, x, y in sections["NODE_COORD_SECTION"]}
    demand = {int(n): int(d) for n, d in sections["DEMAND_SECTION"]}
    depot = sections["DEPOT_SECTION"]
    if (list(coords) != list(range(1, int(row["dimension"]) + 1))
            or set(coords) != set(demand) or depot != [["1"], ["-1"]]
            or len(coords) != len(sections["NODE_COORD_SECTION"])
            or len(demand) != len(sections["DEMAND_SECTION"])
            or any(not math.isfinite(value) for xy in coords.values() for value in xy)
            or demand[1] != 0 or min(demand.values()) < 0
            or int(fields["CAPACITY"]) != int(row["capacity"])):
        raise ValueError(f"{path}: coordinates, demands or depot disagree with manifest")
    return coords, demand


def verify_routes(coords, demand, capacity, routes, claim):
    """Independently check external customer IDs, capacity and rounded Euclidean cost."""
    seen = set()
    cost = 0
    for route in routes:
        if not route:
            raise ValueError("empty route")
        if any(node == 1 or node not in demand or node in seen for node in route):
            raise ValueError("unknown or repeated customer")
        if len(set(route)) != len(route):
            raise ValueError("customer repeated within route")
        seen.update(route)
        if sum(demand[node] for node in route) > capacity:
            raise ValueError("route exceeds capacity")
        a = 1
        for b in (*route, 1):
            cost += math.floor(math.dist(coords[a], coords[b]) + 0.5)
            a = b
    if seen != set(demand) - {1}:
        raise ValueError("missing customers")
    if cost != claim:
        raise ValueError(f"claimed objective {claim}, independently recomputed {cost}")
    return cost


def rust_result(stdout, stderr):
    routes = []
    cost = None
    ids = set()
    lines = stdout.splitlines()
    if not lines or lines[0] != "AILS-ROUTES 1 external-ids":
        raise ValueError("invalid native route file header")
    for line in lines[1:]:
        words = line.split()
        if len(words) >= 3 and words[0] == "route":
            ident = int(words[1])
            if ident in ids:
                raise ValueError(f"duplicate native route identifier: {ident}")
            ids.add(ident)
            routes.append(list(map(int, words[2:])))
        elif len(words) == 2 and words[0] == "cost" and cost is None:
            cost = int(words[1])
        else:
            raise ValueError(f"invalid native route line: {line}")
    metrics = {}
    for key, value in re.findall(r"([a-z_]+)=([\d.]+)", stderr):
        metrics[key] = float(value) if "." in value else int(value)
    return routes, cost, metrics


def java_result(stdout, stderr):
    result = next((line for line in stdout.splitlines() if line.startswith("result\t")), "")
    if not result:
        raise ValueError("Java returned no final route list")
    _, iterations, cost, paths = result.split("\t")
    routes = []
    for path in paths.split(";"):
        ids = list(map(int, path.split(",")))
        if len(ids) < 3 or ids[0] != 0 or ids[-1] != 0 or 0 in ids[1:-1]:
            raise ValueError(f"malformed Java route: {path}")
        routes.append([node + 1 for node in ids[1:-1]])
    metrics = {"iterations": int(iterations)}
    for line in stdout.splitlines():
        if line.startswith("metrics\t"):
            names = ("setup_ms", "first_feasible_ms", "search_ms", "selector_ms",
                     "accepted_moves", "repairs", "selector_fallbacks")
            values = line.split("\t")[1:]
            metrics.update((key, int(value) / 1e6 if key.endswith("_ms") else int(value))
                           for key, value in zip(names, values))
    claimed = float(cost)
    if not claimed.is_integer():
        raise ValueError(f"fractional Java cost on integer-cost instance: {cost}")
    if "setup_ms" in metrics and "search_ms" in metrics:
        metrics["end_to_end_ms"] = metrics["setup_ms"] + metrics["search_ms"]
        metrics["first_feasible_ms"] += metrics["setup_ms"]
    return routes, int(claimed), metrics


def hgs_result(stdout, route_path):
    result = next((line for line in stdout.splitlines() if line.startswith("benchmark\t")), "")
    if not result or not route_path.exists():
        raise ValueError("HGS returned no final route list")
    _, iterations, setup, search, first, repairs = result.split("\t")
    metrics = {"iterations": int(iterations), "setup_ms": int(setup) / 1000,
               "search_ms": int(search) / 1000, "first_feasible_ms": (int(setup) + int(first)) / 1000,
               "end_to_end_ms": (int(setup) + int(search)) / 1000, "repairs": int(repairs)}
    routes = []
    cost = None
    for line in route_path.read_text().splitlines():
        if line.startswith("Route"):
            routes.append([int(node) + 1 for node in line.split(":", 1)[1].split()])
        elif line.startswith("Cost"):
            claimed = float(line.split()[1])
            if not claimed.is_integer():
                raise ValueError(f"fractional HGS cost on integer-cost instance: {claimed}")
            cost = int(claimed)
    return routes, cost, metrics


def run_child(command, stdout, stderr, timeout, cpu):
    """Use wait4 for per-process peak RSS, pinning the process and descendants to one CPU."""
    start = time.perf_counter()
    meter = ROOT / "target/public-hgs/meter"
    measurements = stdout.with_name("process-rusage.tsv")
    measured_command = list(map(str, command))
    if meter.is_file():
        measurements.unlink(missing_ok=True)
        measured_command[:0] = [str(meter), str(measurements)]
    with stdout.open("wb") as out, stderr.open("wb") as err:
        proc = subprocess.Popen(["taskset", "-c", str(cpu), *measured_command],
                                cwd=ROOT, stdout=out, stderr=err, start_new_session=True)
        timed_out = False
        while True:
            pid, status, usage = os.wait4(proc.pid, os.WNOHANG)
            if pid:
                proc.returncode = os.waitstatus_to_exitcode(status)
                break
            if time.perf_counter() - start > timeout:
                timed_out = True
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                _, status, usage = os.wait4(proc.pid, 0)
                proc.returncode = os.waitstatus_to_exitcode(status)
                break
            time.sleep(.002)
    elapsed = (time.perf_counter() - start) * 1000
    peak = usage.ru_maxrss
    user = usage.ru_utime
    system = usage.ru_stime
    method = "wait4_harness_child"
    if meter.is_file():
        if measurements.exists():
            rss, process_user, process_system = measurements.read_text().split()
            peak, user, system = int(rss), float(process_user), float(process_system)
            method = "wait4_solver_child"
        else:
            peak, user, system = None, None, None
            method = "unavailable"
    return {
        "elapsed_ms": elapsed,
        "peak_rss_kib": peak,
        "rss_method": method,
        "user_ms": user * 1000 if user is not None else None,
        "system_ms": system * 1000 if system is not None else None,
        "returncode": proc.returncode,
        "timed_out": timed_out,
    }


def command_for(args, solver, row, budget_mode, budget, seed, solution):
    path = HERE / row["file"]
    if solver.startswith("rust-"):
        flag = "--iterations" if budget_mode == "iterations" else "--time-ms"
        return [args.rust, "solve", path, "--selector", solver[5:], flag, budget, "--seed", seed]
    if solver.startswith("java-"):
        stop = "Time" if budget_mode == "time" else "Iteration"
        limit = budget / 1000 if budget_mode == "time" else budget
        warmup = args.java_warmup if budget_mode == "time" else 0
        return ["java", f"-Xmx{args.memory_mib}m", "-XX:ActiveProcessorCount=1",
                f"-Dreplay.seed={seed}", "-jar", args.java, "-file", path, "-rounded", "true",
                "-best", "-1", "-stoppingCriterion", stop, "-limit", limit, "-selector",
                solver[5:], "-warmupIterations", warmup, "-includeSetup", "true"]
    return [args.hgs, path, solution, seed, budget_mode, budget]


def binary_for(args, solver):
    return args.rust if solver.startswith("rust-") else args.java if solver.startswith("java-") else args.hgs


def atomic_json(path, value):
    temp = path.with_suffix(".tmp")
    temp.write_text(json.dumps(value, sort_keys=True, indent=2) + "\n")
    temp.replace(path)


def scenario(mode, row, args):
    if mode == "iterations":
        return args.iterations
    if args.time_ms is not None:
        return args.time_ms
    if args.profile == "routine":
        return 200
    factor = 10 if args.profile == "paper-bks" else 3
    return factor * int(row["dimension"]) * 1000


def parse():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", choices=PROFILES, default="routine")
    parser.add_argument("--tier", choices=("routine", "X", "AGS", "all"))
    parser.add_argument("--instance", action="append", help="explicit name; repeatable")
    parser.add_argument("--solvers", help="comma-separated arms (default depends on profile)")
    parser.add_argument("--mode", choices=("iterations", "time", "both"))
    parser.add_argument("--seed", action="append", type=int)
    parser.add_argument("--iterations", type=int, default=25)
    parser.add_argument("--time-ms", type=int)
    parser.add_argument("--java-warmup", type=int, default=15)
    parser.add_argument("--memory-mib", type=int, default=2048,
                        help="serial RAM envelope and Java heap cap")
    parser.add_argument("--watchdog-seconds", type=float, default=120,
                        help="extra allowance for setup, finalization and iteration overshoot")
    parser.add_argument("--cpu", type=int, default=min(os.sched_getaffinity(0)))
    parser.add_argument("--rust", type=Path, default=ROOT / "target/release/ails-rust")
    parser.add_argument("--java", type=Path, default=ROOT / "target/java/ahd.jar")
    parser.add_argument("--hgs", type=Path, default=ROOT / "target/public-hgs/hgs")
    parser.add_argument("--out", type=Path, required=True,
                        help="run directory, resumed when trial keys match")
    args = parser.parse_args()
    default_solvers = {
        "routine": SOLVERS[:7], "paper-x": SOLVERS[:7],
        "paper-ags": ("rust-baseline", "rust-en"), "paper-bks": ("rust-en",),
    }
    args.solvers = (tuple(dict.fromkeys(args.solvers.split(","))) if args.solvers
                    else default_solvers[args.profile])
    if not args.solvers or set(args.solvers) - set(SOLVERS):
        parser.error(f"choose solvers from {', '.join(SOLVERS)}")
    if args.cpu not in os.sched_getaffinity(0):
        parser.error("--cpu must be available to current process")
    if (args.iterations < 0 or (args.time_ms is not None and args.time_ms < 0)
            or args.java_warmup < 0 or args.watchdog_seconds <= 0 or args.memory_mib <= 0
            or any(not 0 <= seed <= 2**31 - 1 for seed in args.seed or [])):
        parser.error("budgets and seeds must be nonnegative and seeds fit the HGS CLI")
    for option in ("rust", "java", "hgs", "out"):
        setattr(args, option, getattr(args, option).resolve())
    return args


def main():
    args = parse()
    n_seeds, modes = PROFILES[args.profile]
    if args.mode is not None:
        modes = ("iterations", "time") if args.mode == "both" else (args.mode,)
    seeds = sorted(set(args.seed or range(n_seeds)))
    tier = args.tier or {"routine": "routine", "paper-x": "X",
                        "paper-ags": "AGS", "paper-bks": "AGS"}[args.profile]
    with (HERE / "manifest.csv").open(newline="") as stream:
        manifest = list(csv.DictReader(stream))
    rows = [r for r in manifest if (r["instance"] in args.instance if args.instance else
            tier == "all" or r["set"] == tier or tier == "routine" and r["routine"] == "1")]
    if not rows or args.instance and set(args.instance) != {r["instance"] for r in rows}:
        raise ValueError("unknown instance requested")
    paths = {solver: binary_for(args, solver) for solver in args.solvers}
    meter = ROOT / "target/public-hgs/meter"
    rss_meter = sha(meter) if meter.is_file() else "wait4_harness_child"
    hashes = {solver: sha(path) for solver, path in paths.items()}
    args.out.mkdir(parents=True, exist_ok=True)
    metadata_path = args.out / "host.json"
    host = {"platform": platform.platform(), "cpu": args.cpu,
            "model": next((line.split(":", 1)[1].strip()
                            for line in Path("/proc/cpuinfo").read_text().splitlines()
                            if line.startswith("model name")), None)}
    if metadata_path.exists() and json.loads(metadata_path.read_text()) != host:
        raise ValueError("resume requires the same hardware and pinned CPU")
    atomic_json(metadata_path, host)
    for row in rows:
        instance = row["instance"]
        coords, demand = read_instance(row)
        for mode in modes:
            budget = scenario(mode, row, args)
            for seed in seeds:
                rotation = seed % len(args.solvers)
                for solver in (*args.solvers[rotation:], *args.solvers[:rotation]):
                    binary_hash = hashes[solver]
                    effective_warmup = args.java_warmup if solver.startswith("java-") and mode == "time" else 0
                    key = {
                        "profile": args.profile, "instance": instance, "split": row["split"],
                        "clock": "setup_and_search_wall", "rss_meter": rss_meter,
                        "instance_sha256": row["sha256"], "solver": solver, "seed": seed,
                        "budget_mode": mode, "budget": budget, "binary_sha256": binary_hash,
                        "memory_mib": args.memory_mib, "java_warmup_iterations": effective_warmup,
                        "watchdog_allowance_seconds": args.watchdog_seconds, "cpu": args.cpu,
                        "bks": int(row["bks"]), "bks_date": row["bks_date"],
                    }
                    ident = hashlib.sha256(json.dumps(key, sort_keys=True).encode()).hexdigest()[:16]
                    trial = args.out / "trials" / f"{instance}-{mode}-{seed}-{solver}-{ident}"
                    trial.mkdir(parents=True, exist_ok=True)
                    record = trial / "record.json"
                    if record.exists():
                        continue
                    check = trial / "checked.routes"
                    raw_sol = trial / "solver.sol"
                    stdout = trial / "stdout.txt"
                    stderr = trial / "stderr.txt"
                    cmd = command_for(args, solver, row, mode, budget, seed, raw_sol)
                    result = {**key, "run_id": ident, "command": list(map(str, cmd))}
                    n = int(row["dimension"])
                    # Dense upstream adapters need one n*n matrix plus working memory.
                    matrix_bytes = 8 if solver == "hgs" else 4 if solver.startswith("java-") else 0
                    if matrix_bytes and (matrix_bytes * n * n / (1024**2) + 256) > args.memory_mib:
                        result["status"] = "skipped_memory_envelope"
                    else:
                        timeout = args.watchdog_seconds + (budget / 1000 if mode == "time" else 0)
                        result.update(run_child(cmd, stdout, stderr, timeout, args.cpu))
                        result["status"] = "timeout" if result["timed_out"] else "failed"
                        out = stdout.read_text(errors="replace")
                        err = stderr.read_text(errors="replace")
                        if result["returncode"] == 3 or "status\tno_feasible_found" in out:
                            details = (err or out).splitlines()
                            result.update(status="no_feasible_found", detail=details[-1] if details else "")
                        elif result["returncode"] == 0:
                            try:
                                if solver.startswith("rust-"):
                                    routes, claim, metrics = rust_result(out, err)
                                elif solver.startswith("java-"):
                                    routes, claim, metrics = java_result(out, err)
                                else:
                                    routes, claim, metrics = hgs_result(out, raw_sol)
                                cost = verify_routes(coords, demand, int(row["capacity"]), routes, claim)
                                if mode == "iterations" and metrics.get("iterations") != budget:
                                    raise ValueError(f"executed {metrics.get('iterations')} iterations of {budget}")
                                result.update({k: metrics.get(k) for k in ("iterations", *MATTER)})
                                result.update(status="verified", cost=cost, vehicles=len(routes),
                                              gap_pct=100 * (cost / int(row["bks"]) - 1))
                                setup_ms = metrics.get("setup_ms")
                                end_to_end_ms = metrics.get("end_to_end_ms")
                                if end_to_end_ms and setup_ms is not None and end_to_end_ms > setup_ms:
                                    result["iterations_per_s"] = metrics["iterations"] * 1000 / (end_to_end_ms - setup_ms)
                                if mode == "time" and end_to_end_ms is not None:
                                    result["budget_overrun_ms"] = max(0, end_to_end_ms - budget)
                                check.write_text("AILS-ROUTES 1 external-ids\n" + "".join(
                                    f"route {i} " + " ".join(map(str, route)) + "\n"
                                    for i, route in enumerate(routes, 1)) + f"cost {cost}\n")
                                result["routes_sha256"] = sha(check)
                            except (OSError, ValueError, StopIteration, KeyError) as error:
                                result.update(status="invalid", error=str(error))
                    atomic_json(record, result)
                    print(instance, mode, seed, solver, result["status"], result.get("cost", ""), flush=True)


if __name__ == "__main__":
    main()
