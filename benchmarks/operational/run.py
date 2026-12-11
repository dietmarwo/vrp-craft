#!/usr/bin/env python3
"""Run pinned, randomized, fixed-fleet comparisons under a common wall deadline."""

import argparse
from concurrent.futures import ProcessPoolExecutor
import csv
from datetime import date, datetime
import fcntl
from importlib.metadata import PackageNotFoundError, version
import itertools
import json
import math
import multiprocessing
import os
from pathlib import Path
import platform
import random
import re
import resource
import shutil
import signal
import subprocess
import sys
import time

from problem import load, route_file
from workload import PROJECT, digest, validate_freeze, write_json


NATIVE = ("baseline", "seed", "pfd", "ddd", "en", "tuned", "designed")
EXTERNAL = ("ortools", "gurobi")
CONTROLS = ("reuse", "repair")
ARMS = NATIVE + EXTERNAL + CONTROLS
DEFAULT_SEEDS = tuple(range(31001, 31011))
DEFAULT_DEADLINES = (1000,)
ORDER_SEED = 702403
POLL_SECONDS = 0.001
CASE_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]*\Z")
THREAD_ENV = dict(os.environ, OMP_NUM_THREADS="1", OPENBLAS_NUM_THREADS="1", MKL_NUM_THREADS="1",
                  NUMEXPR_NUM_THREADS="1", BLIS_NUM_THREADS="1", VECLIB_MAXIMUM_THREADS="1")
INCUMBENT_FIELDS = ("trial_id", "event_index", "solver_elapsed_ms", "observed_ms", "verified_ms",
                    "checked_cost", "vehicles", "route", "route_sha256", "bound", "gap")


def fleet_flags(day):
    return ["--exact-routes" if day["fleet_policy"] == "exactly" else "--max-routes", str(day["fleet"])]


def parse_fields(text):
    return dict(word.split("=", 1) for word in text.split() if "=" in word)


def checker(binary, instance, plan, day, *, cutoff_ns=None):
    remaining = (cutoff_ns - time.perf_counter_ns()) / 1e9 if cutoff_ns else None
    if remaining is not None and remaining <= 0:
        return None, "check_deadline"
    command = [str(binary), "check", str(instance), str(plan), *fleet_flags(day)]
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=remaining, env=THREAD_ENV)
    except subprocess.TimeoutExpired:
        return None, "check_deadline"
    if cutoff_ns and time.perf_counter_ns() > cutoff_ns:
        return None, "check_deadline"
    if result.returncode:
        return None, result.stderr.strip()
    fields = parse_fields(result.stdout)
    return (int(fields["cost"]), int(fields["vehicles"])), None


def checked_copy(source, destination, expected):
    if expected is None or digest(source) != expected:
        raise ValueError(f"missing or mismatched workload checksum: {source}")
    destination.parent.mkdir(exist_ok=True, parents=True)
    if not destination.exists():
        shutil.copyfile(source, destination)
    elif digest(destination) != expected:
        raise ValueError(f"archived workload checksum mismatch: {destination}")


def child_path(root, supplied):
    relative = Path(supplied)
    if relative.is_absolute() or not relative.parts or ".." in relative.parts:
        raise ValueError(f"workload path must stay within its manifest directory: {supplied}")
    target = root / relative
    if not target.resolve().is_relative_to(root.resolve()):
        raise ValueError(f"workload path escapes through a symlink: {supplied}")
    return target


def instant(timestamp):
    result = datetime.fromisoformat(timestamp)
    if result.utcoffset() is None:
        raise ValueError(f"timestamp needs a UTC offset: {timestamp}")
    return result


def prepare_workload(manifest_path, manifest, output, binary):
    previous_data = {}
    target = output / "workload"
    target.mkdir(exist_ok=True)
    shutil.copyfile(manifest_path, target / "manifest.json")
    root = manifest_path.parent
    for row in manifest["history"]:
        instance = child_path(target, row["instance"])
        routes = child_path(target, row["routes"])
        checked_copy(child_path(root, row["instance"]), instance, row["instance_sha256"])
        checked_copy(child_path(root, row["routes"]), routes, row["sha256"])
        result, reason = checker(binary, instance, routes, row)
        if result is None:
            raise ValueError(f"previous plan for {row['case_id']} does not check against its source day: {reason}")
        case_id = row["case_id"]
        if case_id in previous_data or not CASE_ID.fullmatch(case_id):
            raise ValueError(f"duplicate or invalid source case ID {case_id}")
        previous_data[case_id] = row
    days = {}
    for row in manifest["days"]:
        day = dict(row)
        case_id = day["case_id"]
        if case_id in days or not CASE_ID.fullmatch(case_id):
            raise ValueError(f"duplicate or invalid case ID {case_id}")
        instance = child_path(target, day["instance"])
        checked_copy(child_path(root, day["instance"]), instance, day["instance_sha256"])
        cutoff = instant(day["dispatch_cutoff"]) if day.get("dispatch_cutoff") else None
        if cutoff is not None and instant(day["input_as_of"]) > cutoff:
            raise ValueError(f"current solver input arrives after dispatch cutoff for {case_id}")
        projected = None
        reference_cost = None
        if day["previous"]:
            source = previous_data[day["previous_case_id"]]
            if (source["routes"] != day["previous"] or source["sha256"] != day["previous_sha256"]
                    or date.fromisoformat(source["date"]) >= date.fromisoformat(day["date"])
                    or cutoff is None
                    or not instant(day["previous_available_at"]) == instant(source["available_at"]) <= cutoff):
                raise ValueError(f"previous-day leakage or provenance mismatch for {case_id}")
            problem = load(instance, day["fleet"], day["fleet_policy"] == "exactly")
            routes, _ = route_file(target / day["previous"])
            projected_routes = problem.internal(routes, project=True)
            kept = {problem.ids[node] for route in projected_routes for node in route}
            projected = Path("workload") / "projections" / f"{case_id}.json"
            (output / projected).parent.mkdir(exist_ok=True)
            write_json(output / projected, {"day": case_id, "previous_sha256": day["previous_sha256"],
                                            "routes": [[problem.ids[node] for node in route] for route in projected_routes],
                                            "unassigned": sorted(set(problem.ids[1:]) - kept)})
            try:
                reference_cost = problem.check(projected_routes)
            except ValueError:
                pass
        day["projection"] = str(projected) if projected else None
        day["projection_sha256"] = digest(output / projected) if projected else None
        day["warm_reference_cost"] = reference_cost
        days[case_id] = day
    return days


def select_cases(days, cases, first_recurring):
    selected = list(days.values())
    if cases:
        if missing := set(cases) - days.keys():
            raise ValueError(f"unknown cases: {', '.join(sorted(missing))}")
        selected = [days[case_id] for case_id in cases]
    if first_recurring:
        selected = [min((day for day in selected if day["stratum"] == "recurring"), key=lambda x: x["case_id"])]
    return selected


def trial_schedule(days, seeds, deadlines, arms, starts):
    order_rng = random.Random(ORDER_SEED)
    schedule = []
    for day, deadline, seed in itertools.product(days, deadlines, seeds):
        treatments = [(start, arm) for start, arm in itertools.product(starts, arms)
                      if (start != "warm" or day["previous"]) and (arm not in CONTROLS or start == "warm")]
        order_rng.shuffle(treatments)
        for order, (start, arm) in enumerate(treatments, 1):
            schedule.append({"day": day, "deadline_ms": deadline, "seed": seed, "start": start, "arm": arm,
                             "order": order, "trial_id": f"{day['case_id']}-{deadline}-{seed}-{start}-{arm}"})
    return schedule


def command_for(trial, config, instance, previous, stream, deadline_ns, trial_dir):
    day = trial["day"]
    arm = trial["arm"]
    if arm in NATIVE:
        command = [config["binaries"][arm]["path"], "solve", str(instance), *fleet_flags(day),
                   "--seed", str(trial["seed"]), "--time-ms", str(max(1, (deadline_ns - time.perf_counter_ns()) // 1_000_000 - 4)),
                   "--selector", arm, "--incumbents", str(stream)]
    else:
        command = [sys.executable, str(Path(__file__).with_name("worker.py")), arm, str(instance),
                   "--deadline-ns", str(deadline_ns), "--stream", str(stream), "--seed", str(trial["seed"]),
                   "--fleet", str(day["fleet"])]
        if day["fleet_policy"] == "exactly":
            command.append("--exact")
        if arm in EXTERNAL:
            command.extend(("--config", json.dumps(config["adapter_config"].get(arm))))
            if config["archive_models"]:
                command.extend(("--archive", str(trial_dir / "model.lp")))
    if previous:
        command.extend(("--previous", str(previous)))
    return command


class IncumbentReader:
    def __init__(self, path):
        self.path = path
        self.offset = 0
        self.buffer = b""
        self.lines = []
        self.header = {}

    def read(self):
        try:
            with self.path.open("rb") as stream:
                stream.seek(self.offset)
                incoming = stream.read()
        except FileNotFoundError:
            return
        self.offset += len(incoming)
        lines = (self.buffer + incoming).split(b"\n")
        self.buffer = lines.pop()
        for line in lines:
            decoded = line.decode()
            if decoded.startswith("metrics "):
                yield None, json.loads(decoded[len("metrics "):])
            elif decoded.startswith("incumbent "):
                self.header = parse_fields(decoded)
                self.lines = []
            elif self.header:
                self.lines.append(decoded)
                if decoded.startswith("cost "):
                    yield "\n".join(self.lines) + "\n", self.header
                    self.header = {}
                    self.lines = []


def checked_gap(cost, bound):
    if cost is None or bound is None or bound - cost > 1e-6:
        return None
    if cost == 0:
        return 0.0 if abs(bound) <= 1e-6 else None
    return max(0, cost - bound) / abs(cost)


def late_unavailability(stream):
    for raw, details in IncumbentReader(stream).read():
        if raw is None and details.get("status") == "unavailable":
            return {key: details[key] for key in ("status", "reason", "solver_version", "error", "error_code")
                    if key in details}
    return {}


def reap(process, *, block=False):
    pid, status, usage = os.wait4(process.pid, 0 if block else os.WNOHANG)
    if pid == 0:
        return None
    code = os.waitstatus_to_exitcode(status)
    process.returncode = code
    return code, usage


def terminate(process):
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    return reap(process, block=True)


def run_trial(task):
    trial, config = task
    day, arm, start = trial["day"], trial["arm"], trial["start"]
    output = Path(config["output"])
    trial_dir = output / "trials" / trial["trial_id"]
    trial_dir.mkdir()
    instance = output / "workload" / day["instance"]
    previous = output / "workload" / day["previous"] if start == "warm" else None
    stream_file = trial_dir / "stream.txt"
    stdout_file = trial_dir / "stdout.txt"
    stderr_file = trial_dir / "stderr.txt"
    reader = IncumbentReader(stream_file)
    events, errors = [], []
    metrics = {}
    peak = None
    result = None
    cut = False
    best = None
    bound = None
    clock = time.perf_counter_ns()
    cutoff = clock + trial["deadline_ms"] * 1_000_000
    command = command_for(trial, config, instance, previous, stream_file, cutoff, trial_dir)
    try:
        with stdout_file.open("wb") as stdout, stderr_file.open("wb") as stderr:
            process = subprocess.Popen(command, stdout=stdout, stderr=stderr, start_new_session=True, env=THREAD_ENV)
            try:
                while True:
                    for raw, details in reader.read():
                        observed_ns = time.perf_counter_ns()
                        if observed_ns >= cutoff:
                            break
                        if raw is None:
                            metrics.update(details)
                            candidate_bound = details.get("bound")
                            if isinstance(candidate_bound, (int, float)) and math.isfinite(candidate_bound):
                                bound = candidate_bound if bound is None else max(bound, candidate_bound)
                            continue
                        candidate = trial_dir / f"inc-{len(events) + len(errors):03d}.routes"
                        candidate.write_text(raw)
                        checked, failure = checker(config["checker"], instance, candidate, day, cutoff_ns=cutoff)
                        verified_ns = time.perf_counter_ns()
                        if checked is None or verified_ns >= cutoff:
                            errors.append({"route": str(candidate.relative_to(output)), "reason": failure or "check_deadline"})
                            continue
                        cost, vehicles = checked
                        event = {"trial_id": trial["trial_id"], "event_index": len(events),
                                 "solver_elapsed_ms": details.get("elapsed_ms"),
                                 "observed_ms": (observed_ns - clock) / 1e6,
                                 "verified_ms": (verified_ns - clock) / 1e6, "checked_cost": cost,
                                 "vehicles": vehicles, "route": str(candidate.relative_to(output)),
                                 "route_sha256": digest(candidate), "bound": bound, "gap": checked_gap(cost, bound)}
                        events.append(event)
                        if best is None or cost < best["checked_cost"]:
                            best = event
                    if result is not None:
                        break
                    result = reap(process)
                    if result is not None:
                        cut = time.perf_counter_ns() >= cutoff
                        # Read once after observing exit, since the final flush can race the first read.
                        continue
                    remaining = (cutoff - time.perf_counter_ns()) / 1e9
                    if remaining <= 0:
                        cut = True
                        result = terminate(process)
                        break
                    time.sleep(min(POLL_SECONDS, remaining))
            finally:
                if result is None:
                    terminate(process)
        exit_code, usage = result
        peak = usage.ru_maxrss
    except OSError as error:
        exit_code = 2
        metrics = {"status": "error", "reason": str(error)}
    elapsed_ms = (time.perf_counter_ns() - clock) / 1e6
    stderr = stderr_file.read_text(errors="replace").strip()
    if arm in NATIVE:
        native = parse_fields(stderr.splitlines()[-1]) if stderr else {}
        metrics.update(native)
        if exit_code == 4:
            metrics["reason"] = next((line[6:] for line in stderr.splitlines() if line.startswith("proof=")), "native_proof")
    if arm in EXTERNAL and exit_code == 5 and metrics.get("status") != "unavailable":
        metrics.update(late_unavailability(stream_file))
    available = metrics.get("status") != "unavailable" and not (arm in EXTERNAL and exit_code == 5)
    if not available:
        status = "unavailable"
        best, bound = None, None
    elif best:
        status = "feasible"
    elif (exit_code == 4 and not cut) or metrics.get("status") == "infeasible":
        status = "proven_infeasible"
    elif cut:
        status = "deadline"
    elif exit_code in (0, 3):
        status = "no_feasible_found"
    else:
        status = "error"
    reference = day["warm_reference_cost"] if start == "warm" else None
    improvement = next((event["verified_ms"] for event in events
                        if available and reference is not None and event["checked_cost"] < reference), None)
    reason = metrics.get("reason") or ("wall_deadline" if cut else "")
    row = {key: day[key] for key in ("case_id", "date", "partition", "family", "series", "base_day", "stratum",
                                     "fleet_policy", "fleet", "capacity", "customers", "utilization", "instance_sha256")}
    row.update({key: trial[key] for key in ("trial_id", "deadline_ms", "seed", "start", "arm", "order")})
    row.update({"cpu": next(iter(os.sched_getaffinity(0))), "available": available, "status": status,
                "solver_status": metrics.get("status"), "reason": reason, "exit_code": exit_code,
                "hard_cutoff": cut, "verified_cost": best["checked_cost"] if best else None,
                "vehicles": best["vehicles"] if best else None,
                "first_feasible_ms": events[0]["verified_ms"] if best else None,
                "first_improvement_ms": improvement, "wall_ms": elapsed_ms, "peak_rss_kib": peak,
                "warm_reference_cost": reference, "warm_status": metrics.get("warm_start"),
                "setup_ms": metrics.get("setup_ms"), "solver_version": metrics.get("solver_version"),
                "bound": bound, "gap": checked_gap(best["checked_cost"] if best else None, bound),
                "mip_nodes": metrics.get("mip_nodes", metrics.get("nodes")) if available else None,
                "solver_objective": metrics.get("solver_objective", metrics.get("objective")) if available else None, "iterations": metrics.get("iterations"),
                "selector_calls": metrics.get("selector_calls"), "selector_fallbacks": metrics.get("selector_fallbacks"),
                "selector_failures": metrics.get("selector_failures"),
                "route": best["route"] if best else None, "route_sha256": best["route_sha256"] if best else None,
                "previous": str(previous.relative_to(output)) if previous else None,
                "previous_sha256": day.get("previous_sha256") if previous else None,
                "projection": day.get("projection") if previous else None,
                "projection_sha256": day.get("projection_sha256") if previous else None,
                "solver_sha256": config["binaries"][arm]["sha256"] if arm in NATIVE else None,
                "instance": str(instance.relative_to(output)), "log": str(trial_dir.relative_to(output)),
                "unchecked_events": len(errors)})
    pending_record = trial_dir / "record.json.tmp"
    write_json(pending_record, {"trial": row, "command": command, "metrics": metrics,
                                "unchecked_events": errors, "incumbents": events})
    pending_record.replace(trial_dir / "record.json")
    return row, events


def load_checkpoint(output, trial):
    path = output / "trials" / trial["trial_id"] / "record.json"
    if not path.exists():
        return None
    try:
        record = json.loads(path.read_text())
    except (ValueError, OSError):
        return None
    row, events = record["trial"], record["incumbents"]
    if row["trial_id"] != trial["trial_id"] or row["instance_sha256"] != trial["day"]["instance_sha256"]:
        raise ValueError(f"mismatched trial checkpoint: {path}")
    for event in events:
        if (event["trial_id"] != trial["trial_id"] or event["verified_ms"] >= trial["deadline_ms"]
                or digest(output / event["route"]) != event["route_sha256"]):
            raise ValueError(f"invalid checked incumbent in {path}")
    return row, events


def run_block(task):
    block, config = task
    output = Path(config["output"])
    loaded = [load_checkpoint(output, trial) for trial in block] if config["resume"] else []
    if loaded and all(item is not None for item in loaded):
        return loaded
    for trial in block:
        path = output / "trials" / trial["trial_id"]
        if path.exists():
            archive = output / "interrupted"
            archive.mkdir(exist_ok=True)
            path.rename(archive / f"{path.name}-{time.time_ns()}")
    return [run_trial((trial, config)) for trial in block]


def pin(queue):
    os.sched_setaffinity(0, {queue.get()})


def write_csv(path, rows, columns=None):
    with path.open("w", newline="") as sink:
        writer = csv.DictWriter(sink, fieldnames=columns or list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def validate_frozen_evaluation(args, workload, binaries):
    if not any(day["partition"] == "held-out" for day in workload["days"]):
        return None
    freeze_ref = validate_freeze(args.freeze)
    if not workload.get("freeze") or freeze_ref["sha256"] != workload["freeze"]["sha256"]:
        raise ValueError("workload and evaluation require the same freeze")
    freeze = json.loads(args.freeze.read_text())
    files = set(freeze["files"].values())
    required = {details["sha256"] for details in binaries.values()}
    if set(args.arms) & set(EXTERNAL) and args.adapter_config is None:
        raise ValueError("held-out external comparators require a frozen --adapter-config")
    if args.adapter_config:
        comparator_hash = digest(args.adapter_config)
        if freeze.get("comparator_config") and comparator_hash != freeze["files"].get(freeze["comparator_config"]):
            raise ValueError("adapter configuration differs from the frozen comparator finalist")
        required.add(comparator_hash)
    if required - files:
        raise ValueError("held-out solver binary or adapter configuration was not included in the freeze")
    return freeze_ref


def csv_list(text):
    return tuple(part.strip() for part in text.split(",") if part.strip())


def cpu_model():
    for line in Path("/proc/cpuinfo").read_text().splitlines():
        if line.startswith("model name"):
            return line.split(":", 1)[1].strip()
    return platform.processor()


def package_versions():
    packages = {}
    for name in ("ortools", "gurobipy"):
        try:
            packages[name] = version(name)
        except PackageNotFoundError:
            packages[name] = None
    return packages


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workload", type=Path, required=True, help="generated workload manifest.json")
    parser.add_argument("--output", type=Path, required=True, help="new directory for evaluation evidence")
    parser.add_argument("--binary", type=Path, default=PROJECT / "target/release/ails-rust")
    parser.add_argument("--tuned-binary", type=Path)
    parser.add_argument("--designed-binary", type=Path)
    parser.add_argument("--adapter-config", type=Path)
    parser.add_argument("--archive-models", action="store_true", help="archive the Gurobi model in each trial")
    parser.add_argument("--freeze", type=Path)
    parser.add_argument("--resume", action="store_true", help="reuse completed blocks and rerun interrupted blocks")
    parser.add_argument("--cpus", type=lambda value: tuple(map(int, csv_list(value))))
    parser.add_argument("--jobs", type=int)
    parser.add_argument("--seeds", type=lambda value: tuple(map(int, csv_list(value))), default=DEFAULT_SEEDS)
    parser.add_argument("--deadlines-ms", type=lambda value: tuple(map(int, csv_list(value))), default=DEFAULT_DEADLINES)
    parser.add_argument("--arms", type=csv_list, default=ARMS)
    parser.add_argument("--starts", type=csv_list, default=("cold", "warm"))
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--cases", type=csv_list)
    group.add_argument("--first-recurring", action="store_true")
    parser.add_argument("--standard", action="store_true", help="1/10/60 seconds, ten paired seeds")
    args = parser.parse_args()
    available_cpus = sorted(os.sched_getaffinity(0))
    cpus = args.cpus or tuple(available_cpus[:args.jobs or 1])
    if args.jobs is not None:
        if args.jobs < 1 or args.jobs > len(cpus):
            parser.error("--jobs must be positive and no greater than the available requested CPUs")
        cpus = cpus[:args.jobs]
    if not cpus or not set(cpus) <= set(available_cpus) or len(cpus) != len(set(cpus)):
        parser.error("--cpus requires distinct CPU IDs available in the process affinity mask")
    if not args.arms or not set(args.arms) <= set(ARMS) or not args.starts or not set(args.starts) <= {"cold", "warm"}:
        parser.error("unknown arm or start")
    if args.standard:
        args.seeds = tuple(range(31001, 31011))
        args.deadlines_ms = (1000, 10000, 60000)
    if not args.seeds or min(args.seeds) < 0 or not args.deadlines_ms or min(args.deadlines_ms) < 1:
        parser.error("positive deadlines and nonnegative seeds are required")
    for values in (args.arms, args.starts, args.seeds, args.deadlines_ms, args.cases or ()):
        if len(values) != len(set(values)):
            parser.error("duplicate arm, start, seed, deadline or case")

    source = args.workload.resolve(strict=True)
    workload = json.loads(source.read_text())
    binary = args.binary.resolve(strict=True)
    binaries = {}
    for arm in set(args.arms) & set(NATIVE) | {"checker"}:
        path = (args.tuned_binary if arm == "tuned" else args.designed_binary if arm == "designed" else None) or binary
        path = path.resolve(strict=True)
        details = {"path": str(path), "sha256": digest(path)}
        if arm in ("tuned", "designed"):
            info = subprocess.run([path, "candidate-info", arm], text=True, capture_output=True, check=True)
            details["candidate"] = parse_fields(info.stdout)
        binaries[arm] = details
    freeze = validate_frozen_evaluation(args, workload, binaries)
    output = args.output.resolve()
    day_map = {row["case_id"]: row for row in workload["days"]}
    selected = select_cases(day_map, args.cases, args.first_recurring)
    schedule = trial_schedule(selected, args.seeds, args.deadlines_ms, args.arms, args.starts)
    if not schedule:
        parser.error("no eligible trials for the requested case, start and arm combination")
    config = {"binaries": binaries, "adapter_config": json.loads(args.adapter_config.read_text()) if args.adapter_config else {},
              "checker": str(binary), "output": str(output), "archive_models": args.archive_models, "resume": args.resume}
    manifest = {"schema": 1, "workload": "workload/manifest.json", "workload_sha256": digest(source),
                "freeze": freeze, "cases": [row["case_id"] for row in selected], "starts": args.starts,
                "arms": args.arms, "seeds": args.seeds, "deadlines_ms": args.deadlines_ms, "order_seed": ORDER_SEED,
                "cpus": cpus, "workers": len(cpus), "threads_per_trial": 1, "cpu_model": cpu_model(),
                "machine": platform.machine(), "system": platform.platform(), "python": platform.python_version(),
                "comparator_packages": package_versions(),
                "memory_limit_kib": (None if resource.getrlimit(resource.RLIMIT_AS)[0] < 0
                                     else resource.getrlimit(resource.RLIMIT_AS)[0] // 1024),
                "environment_thread_limits": {key: value for key, value in THREAD_ENV.items() if key.endswith("_THREADS")},
                "binary_paths": binaries, "adapter_config": config["adapter_config"],
                "adapter_config_sha256": digest(args.adapter_config) if args.adapter_config else None,
                "cold_process": True, "deadline_clock": "Linux perf_counter_ns before spawn through independent verification",
                "process_wall": "through solver exit or hard-kill wait; scoring uses verified incumbent time",
                "peak_rss": "Linux wait4 ru_maxrss in KiB; a short native process can retain the launcher's pre-exec RSS floor",
                "poll_seconds": POLL_SECONDS, "archive_models": args.archive_models,
                "block": "series-day, deadline and seed; every arm in a block shares one pinned CPU",
                "native_shutdown_reserve_ms": 4, "run_order": [trial["trial_id"] for trial in schedule],
                "source_sha256": {name: digest(Path(__file__).with_name(name))
                                  for name in ("run.py", "worker.py", "adapters.py", "problem.py", "workload.py")}}
    if not args.resume:
        output.mkdir(parents=True, exist_ok=False)
    lock = (output / ".run.lock").open("a")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        parser.error("another evaluator is using this output directory")
    if args.resume:
        previous_manifest = json.loads((output / "manifest.json").read_text())
        if any(previous_manifest.get(key) != value for key, value in json.loads(json.dumps(manifest)).items()):
            parser.error("resume command does not match the saved experiment manifest")
    else:
        write_json(output / "manifest.json", manifest)
    (output / "trials").mkdir(exist_ok=True)
    prepared = prepare_workload(source, workload, output, str(binary))
    for trial in schedule:
        trial["day"] = prepared[trial["day"]["case_id"]]
    blocks = [list(items) for _, items in itertools.groupby(
        schedule, key=lambda row: (row["day"]["case_id"], row["deadline_ms"], row["seed"]))]
    queue = multiprocessing.Queue()
    for cpu in cpus:
        queue.put(cpu)
    rows, events = [], []
    started_ns = time.perf_counter_ns()
    with ProcessPoolExecutor(max_workers=len(cpus), initializer=pin, initargs=(queue,)) as pool:
        for block in pool.map(run_block, ((block, config) for block in blocks)):
            previous_count = len(rows)
            for row, checked in block:
                rows.append(row)
                events.extend(checked)
            if len(rows) // 50 > previous_count // 50 or len(rows) == len(schedule):
                print(f"Completed {len(rows)}/{len(schedule)} trials", flush=True)
    write_csv(output / "trials.csv", rows)
    write_csv(output / "incumbents.csv", events, INCUMBENT_FIELDS)
    manifest["elapsed_seconds"] = (time.perf_counter_ns() - started_ns) / 1e9
    manifest["trials_sha256"] = digest(output / "trials.csv")
    manifest["incumbents_sha256"] = digest(output / "incumbents.csv")
    completed_manifest = output / "manifest.json.tmp"
    write_json(completed_manifest, manifest)
    completed_manifest.replace(output / "manifest.json")
    lock.close()


if __name__ == "__main__":
    main()
