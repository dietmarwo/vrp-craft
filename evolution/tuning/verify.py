#!/usr/bin/env python3
"""Recompute a tuning arm's reported objective and work from its retained routes."""

import argparse
import csv
import gzip
import hashlib
import json
import re
import subprocess
import tempfile
from collections import defaultdict
from pathlib import Path
from statistics import fmean


CHECKED_COST = re.compile(rb"verified cost=(\d+) vehicles=(\d+)\s*")
FLEET_FLAGS = {"at-most": "--max-routes", "exactly": "--exact-routes"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(content):
    return hashlib.sha256(content).hexdigest()


def key(record):
    return (record["partition"], record["ticket"], record["case_id"], int(record["seed"]))


def load_inputs(manifest_path, pinned, partition):
    manifest = json.loads(manifest_path.read_bytes())
    require(all(day["partition"] == partition for day in manifest["days"]),
            f"unexpected partition in {manifest_path}")
    days = {day["case_id"]: day for day in manifest["days"]}
    result = {}
    for record in pinned["cases"]:
        case = record["case_id"]
        day = days[case]
        expected = (record["stratum"], record["fleet_policy"], record["fleet"])
        require((day["stratum"], day["fleet_policy"], day["fleet"]) == expected,
                f"manifest {case} metadata differs from pinned values")
        path = manifest_path.parent / day["instance"]
        require(digest(path.read_bytes()) == record["instance_sha256"],
                f"instance {case} bytes differ from pinned value")
        result[case] = [path, FLEET_FLAGS[day["fleet_policy"]], str(day["fleet"])]
    return result


def recheck(binary, inputs, route, raw, row):
    route_bytes = raw["route_stdout"].encode("ascii")
    require(digest(route_bytes) == row["route_sha256"], f"{key(row)} route digest differs")
    route.write_bytes(route_bytes)
    instance, *fleet = inputs
    checked = subprocess.run([binary, "check", instance, route, *fleet], capture_output=True,
                             timeout=120)
    require(checked.returncode == int(row["checker_exit_code"]), f"{key(row)} checker exit differs")
    require(checked.stdout == raw["checker_stdout"].encode("ascii"),
            f"{key(row)} checker stdout differs")
    cost = CHECKED_COST.fullmatch(checked.stdout) if checked.returncode == 0 else None
    if cost:
        require(int(cost[1]) == int(row["checked_cost"]), f"{key(row)} checked cost differs")
        require(int(cost[2]) == int(row["vehicles"]), f"{key(row)} vehicle count differs")
        return int(cost[1])
    require(not row["checked_cost"], f"{key(row)} unexpectedly invalid route")
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/ails-rust"))
    parser.add_argument("--train", required=True, type=Path)
    parser.add_argument("--selection", required=True, type=Path)
    parser.add_argument("--arm", required=True, type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    summary = json.loads((args.arm / "summary.json").read_bytes())
    require(digest((args.arm / summary["frozen"]).read_bytes()) == summary["frozen_sha256"],
            "frozen configuration digest differs")
    archive = args.arm / "checked-routes.jsonl.gz"
    require(digest(archive.read_bytes()) == summary["route_archive_sha256"],
            "route archive digest differs")
    inputs = {partition: load_inputs(getattr(args, partition), summary[partition], partition)
              for partition in ("train", "selection")}
    with gzip.open(archive, "rt", encoding="utf-8") as stream:
        raw_rows = [json.loads(line) for line in stream]
    routes = {key(record): record for record in raw_rows}
    require(len(routes) == len(raw_rows), "duplicate records in route archive")
    with (args.arm / "trials.csv").open() as stream:
        rows = list(csv.DictReader(stream))
    ledger = {key(record): record for record in rows}
    require(len(ledger) == len(rows), "duplicate records in trial ledger")
    require(set(routes) == {key(row) for row in rows if row["checker_exit_code"]},
            "archive does not match ledger checker invocations")
    trials = {(trial["partition"], trial["ticket"]): trial for trial in summary["trials"]}
    require(len(trials) == len(summary["trials"]), "duplicate tickets in summary")
    expected = {(partition, ticket, case, seed) for partition, ticket in trials
                for case in inputs[partition] for seed in summary[partition]["seeds"]}
    require(set(ledger) == expected, "trial ledger does not cover its declared tickets, cases and seeds")

    costs = defaultdict(list)
    with tempfile.TemporaryDirectory(prefix="ails-tuning-audit-") as temp:
        route = Path(temp) / "audit.routes"
        for trial_key, record in routes.items():
            row = ledger[trial_key]
            cost = recheck(binary, inputs[row["partition"]][row["case_id"]], route, record, row)
            if cost is not None:
                costs[trial_key[:2]].append(cost)
    for ticket, trial in trials.items():
        subset = [row for trial_key, row in ledger.items() if trial_key[:2] == ticket]
        found = costs[ticket]
        missing = len(subset) - len(found)
        stats = {
            "solver_invocations": len(subset),
            "checker_invocations": sum(bool(row["checker_exit_code"]) for row in subset),
            "requested_iterations": sum(int(row["iterations_budget"]) for row in subset),
            "reported_iterations": sum(int(row["iterations"] or 0) for row in subset),
            "reported_restarts": sum(int(row["restarts"] or 0) for row in subset),
            "checked_cost_sum": sum(found),
            "mean_checked_cost": None if missing else fmean(found),
            "checked_feasible": len(found),
            "missing_checked_cost": missing,
        }
        require(all(value == trial[name] for name, value in stats.items()),
                f"{ticket} aggregate differs from rechecked routes")
        print(f"{ticket[0]:9} {ticket[1]:18} {len(found)}/{len(subset)} "
              f"checked mean={stats['mean_checked_cost']}")
    print(f"Verified {len(routes)} retained route files and {len(trials)} objective tickets")


if __name__ == "__main__":
    main()
