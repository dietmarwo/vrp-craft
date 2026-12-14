#!/usr/bin/env python3
"""Replay persisted streams with both checkers, including late events."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

from campaign import pr, cached, verify, summarize


def require(condition, message):
    if not condition:
        raise ValueError(message)


def audit(source, run, binary=None, partial=False):
    frozen = json.loads((run/"freeze.json").read_text())
    manifest = source/"manifest.json"
    require(pr.digest(manifest) == frozen["manifest"], "changed input manifest")
    cases = {c["id"]: c for c in json.loads(manifest.read_text())["cases"]}
    rows = pr.journal(run/"trials.jsonl")
    schedule = frozen["schedule"]
    require(len(rows) <= len(schedule) and (partial or len(rows) == len(schedule)), "incomplete journal")
    unique = set()
    checked = late = fragments = finals = 0
    with tempfile.TemporaryDirectory() as temp:
        candidate = Path(temp)/"plan.routes"
        for row, planned in zip(rows, schedule):
            tid = planned["trial_id"]
            require(all(row[k] == v for k, v in planned.items()), f"wrong trial {tid}")
            case = cases[row["case_id"]]
            path = source/case["model"]
            problem = cached(path, case["k"], case["exact"], case["sha256"])
            if case.get("previous"):
                require(pr.digest(source/case["previous"]) == case["previous_sha256"], f"wrong prior {tid}")
            def recheck(data, cost):
                sha = hashlib.sha256(data).hexdigest()
                key = (case["sha256"], case["exact"], case["k"], sha)
                verify(problem, data, cost)
                if binary and key not in unique:
                    candidate.write_bytes(data)
                    subprocess.run([binary, "check", path, candidate,
                                    "--exact-routes" if case["exact"] else "--max-routes", str(case["k"])],
                                   check=True, stdout=subprocess.DEVNULL)
                unique.add(key)
                return sha
            dest = run/"raw"/tid
            obs = json.loads((dest/"observer.json").read_text())
            events = obs["events"]
            reader = pr.IncumbentReader(dest/"events")
            n = last = 0
            try:
                while True:
                    for data, cost, meta in reader.read():
                        require(n < len(events), f"missing event {tid}")
                        event = events[n]
                        require(last <= event["received_ns"] <= event["verified_ns"], f"bad clock {tid}")
                        last = event["verified_ns"]
                        require(event["valid"] and cost == event["cost"] and meta == event["meta"] and
                                recheck(data, cost) == event["sha256"], f"event mismatch {tid}/{n}")
                        n += 1
                    if not reader.more:
                        break
                require(reader.partial == row["partial"], f"partial event mismatch {tid}")
                fragments += int(reader.partial)
            finally:
                reader.close()
            require(n == len(events), f"extra event {tid}")
            require(all(row[k] == v for k,v in summarize(events,row["deadline_ms"]).items()), f"scoring {tid}")
            require(row["group"] != "impossible" or not n, f"impossible event {tid}")
            require(row["exit"] in (0,3,4,-9), f"unexpected exit {tid}")
            if row["exit"] == 4:
                require(case.get("proof") in ("aggregate", "oversized"), f"unexpected proof {tid}")
            if row["exit"] == 0:
                raw = (dest/"stdout").read_bytes()
                recheck(raw, int(raw.splitlines()[-1].split()[1]))
                finals += 1
            checked += n
            late += row["late"]
    summary = dict(trials=len(rows), scheduled=len(schedule), complete_events=checked, late=late,
                   fragments=fragments, checked_final_outputs=finals, unique_plans=len(unique),
                   native_checker_sha256=pr.digest(binary) if binary else None, journal_sha256=pr.digest(run/"trials.jsonl"))
    pr.atomic_json(run/"audit.json",summary)
    return summary


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("inputs", type=Path)
    p.add_argument("run", type=Path)
    p.add_argument("--solver", type=Path, help="also use the native checker for every distinct plan")
    p.add_argument("--partial", action="store_true")
    args = p.parse_args()
    print(json.dumps(audit(args.inputs, args.run, args.solver, args.partial)))
