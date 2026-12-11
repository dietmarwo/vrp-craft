#!/usr/bin/env python3
"""Select optional comparator configurations on the validation partition."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from hashlib import sha256
import json
import os
from pathlib import Path
import random
from statistics import mean
import subprocess
import sys
from time import perf_counter_ns

from adapters import CONFIGS, DEFAULT_CONFIG


WORKER = Path(__file__).with_name("worker.py")
ADAPTER = Path(__file__).with_name("adapters.py")


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, allow_nan=False, sort_keys=True) + "\n")


def execute(args, case, arm, config, start, cpu):
    case_dir = args.output / "trials" / case["case_id"]
    case_dir.mkdir(parents=True, exist_ok=True)
    stream = case_dir / f"{arm}-{config}-{start}.txt"
    instance = args.manifest.parent / case["instance"]
    expected_hash = case["instance_sha256"]
    if digest(instance) != expected_hash:
        raise ValueError(f"mismatched instance hash on {instance}")
    pinned = ["taskset", "-c", str(cpu)]
    command = [*pinned, sys.executable, str(WORKER), arm, str(instance),
               "--stream", str(stream), "--fleet", str(case["fleet"]),
               "--seed", str(args.seed), "--config", json.dumps(config)]
    exact = case["fleet_policy"] == "exactly"
    if exact:
        command.append("--exact")
    if start == "warm":
        previous = args.manifest.parent / case["previous"]
        if digest(previous) != case["previous_sha256"]:
            raise ValueError(f"mismatched previous-plan hash on {previous}")
        command.extend(("--previous", str(previous)))
    started = perf_counter_ns()
    deadline = started + args.deadline_ms * 1_000_000
    process = subprocess.Popen([*command, "--deadline-ns", str(deadline)],
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    cutoff = False
    try:
        _, stderr = process.communicate(timeout=max(0, (deadline - perf_counter_ns()) / 1e9))
    except subprocess.TimeoutExpired:
        cutoff = True
        process.kill()
        _, stderr = process.communicate()
    elapsed_ms = (perf_counter_ns() - started) / 1e6
    if stderr:
        stream.with_suffix(".stderr.txt").write_text(stderr)
    if not cutoff and process.returncode not in (0, 3, 4, 5):
        raise RuntimeError(f"worker error for {case['case_id']} {arm} {config} {start}: {stderr}")

    route_start = None
    objectives = []
    metadata = {}
    route_path = stream.with_suffix(".routes")
    for line in stream.read_text().splitlines() if stream.exists() else []:
        if line.startswith("metrics "):
            metadata.update(json.loads(line.removeprefix("metrics ")))
        elif line.startswith("AILS-ROUTES "):
            route_start = [line]
        elif route_start is not None:
            route_start.append(line)
            if line.startswith("cost "):
                route_path.write_text("\n".join(route_start) + "\n")
                flag = "--exact-routes" if exact else "--max-routes"
                result = subprocess.run([*pinned, str(args.checker), "check", str(instance),
                                         str(route_path), flag, str(case["fleet"])],
                                        text=True, capture_output=True, check=True)
                cost = int(line.split()[1])
                if f"cost={cost}" not in result.stdout.split():
                    raise RuntimeError(f"route objective mismatch for {route_path}")
                objectives.append(cost)
                route_start = None
    status = metadata.get("status")
    if status == "error":
        raise RuntimeError(f"adapter error for {stream}: {metadata}")
    if status is None:
        status = "solved" if objectives else "no_solution"
    return {"case_id": case["case_id"], "stratum": case["stratum"], "customers": case["customers"],
            "arm": arm, "config": config, "start": start, "cpu": cpu, "process_ms": elapsed_ms,
            "stream": str(stream.relative_to(args.output)), "cutoff": cutoff,
            "status": status, "cost": min(objectives) if objectives and status != "unavailable" else None,
            "checked_incumbents": len(objectives), "solver": metadata}


def run_cpu(args, rows, cpu):
    results = []
    for case in rows:
        block = [(arm, config, start) for arm, choices in CONFIGS.items() for config in choices
                 for start in (("cold", "warm") if case["previous"] else ("cold",))]
        random.Random(f"{args.seed}:{case['case_id']}").shuffle(block)
        for arm, config, start in block:
            results.append(execute(args, case, arm, config, start, cpu))
    return results


def select(trials):
    finalists = {}
    scores = {}
    for arm, configs in CONFIGS.items():
        rows = [row for row in trials if row["arm"] == arm and row["stratum"] != "infeasible"]
        by_config = {config: {(row["case_id"], row["start"]): row for row in rows
                              if row["config"] == config and row["status"] != "unavailable"}
                     for config in configs}
        available = set.intersection(*(set(rows) for rows in by_config.values()))
        matched = sorted(pair for pair in available
                         if all(rows[pair]["cost"] is not None for rows in by_config.values()))
        best_cost = {pair: min(rows[pair]["cost"] for rows in by_config.values()) for pair in matched}
        scores[arm] = {}
        for config, outcomes in by_config.items():
            relative = [100 * (outcomes[pair]["cost"] - best_cost[pair]) / max(1, best_cost[pair])
                        for pair in matched]
            scores[arm][config] = {"eligible_matched": len(available), "feasible": sum(
                outcomes[pair]["cost"] is not None for pair in available),
                "unavailable": sum(row["config"] == config and row["status"] == "unavailable" for row in rows),
                "cost_matched": len(matched), "mean_percent_above_best": mean(relative) if relative else None}
        if not available:
            finalists[arm] = DEFAULT_CONFIG[arm]
            continue
        finalists[arm] = min(configs, key=lambda config: (
            -scores[arm][config]["feasible"], scores[arm][config]["mean_percent_above_best"] or 0))
    return finalists, scores


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--checker", type=Path, required=True)
    parser.add_argument("--cpus", default=str(min(os.sched_getaffinity(0))))
    parser.add_argument("--deadline-ms", type=int, default=1000)
    parser.add_argument("--seed", type=int, default=10001)
    args = parser.parse_args()
    cpus = [int(cpu) for cpu in args.cpus.split(",")]
    if len(set(cpus)) != len(cpus) or not set(cpus) <= os.sched_getaffinity(0):
        parser.error("--cpus requires unique logical CPUs in the current affinity")
    manifest = json.loads(args.manifest.read_text())
    days = manifest["days"]
    if manifest["split"]["partition"] != "selection" or any(day["partition"] != "selection" for day in days):
        parser.error("configuration tuning requires the selection partition")
    args.output.mkdir(parents=True, exist_ok=False)
    started = datetime.now(timezone.utc).isoformat()
    print(f"Starting comparator configuration validation at {started}", flush=True)
    with ThreadPoolExecutor(max_workers=len(cpus)) as executor:
        pending = [executor.submit(run_cpu, args, days[i::len(cpus)], cpu) for i, cpu in enumerate(cpus)]
        trials = [trial for worker in pending for trial in worker.result()]
    finalist, scores = select(trials)
    write_json(args.output / "trials.json", trials)
    write_json(args.output / "selection.json", {
        "started_at": started, "finished_at": datetime.now(timezone.utc).isoformat(),
        "scope": "synthetic selection, both eligible starts, common pinned CPU within case",
        "deadline_ms": args.deadline_ms, "seed": args.seed, "cpus": cpus,
        "manifest_sha256": digest(args.manifest), "worker_sha256": digest(WORKER),
        "checker_sha256": digest(args.checker), "adapter_sha256": digest(ADAPTER),
        "versions": {arm: sorted({row["solver"]["solver_version"] for row in trials
                                  if row["arm"] == arm and row["solver"].get("solver_version")})
                     for arm in CONFIGS},
        "scores": scores, "trial_count": len(trials), "status_counts": Counter(row["status"] for row in trials),
        "process_hours": {arm: sum(row["process_ms"] for row in trials if row["arm"] == arm) / 3_600_000
                          for arm in CONFIGS},
        "rank_rule": "Max checked feasibility on common available case/start pairs excluding proved "
                     "infeasibility, then min mean percent above best cost on mutually feasible pairs, "
                     "then predeclared config order. Use the default when no trials are available.",
        "finalists": finalist,
    })
    write_json(args.output / "finalists.json", finalist)
    print(json.dumps(finalist), flush=True)


if __name__ == "__main__":
    main()
