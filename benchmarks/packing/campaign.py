#!/usr/bin/env python3
"""Serially scheduled, externally checked Linux dispatch trials. See README.md."""
import argparse
import fcntl
import hashlib
import itertools
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import time
from functools import lru_cache

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(1, str(HERE.parent / "parallel8"))
sys.path.insert(1, str(HERE.parent / "operational"))
# Use the parallel8 helpers under a dedicated module name (both suites have run.py).
import importlib.util
spec = importlib.util.spec_from_file_location("parallel_runner", HERE.parent / "parallel8/run.py")
pr = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = pr
spec.loader.exec_module(pr)
from resources import hardware, pin, throttling, throttle_delta
from problem import load

clock = time.perf_counter_ns
MODES = {"P0": "off", "P1": "sweep", "P2": "moves", "P3": "routes"}


def verify(problem, data, claim):
    lines = data.decode("ascii").splitlines()
    if len(lines) < 2 or lines[0] != "AILS-ROUTES 1 external-ids" or lines[-1] != f"cost {claim}":
        raise ValueError("bad envelope or cost")
    rows = [line.split() for line in lines[1:-1]]
    if any(len(r) < 3 or r[0] != "route" or int(r[1]) < 1 for r in rows):
        raise ValueError("bad route")
    if len({int(r[1]) for r in rows}) != len(rows):
        raise ValueError("duplicate vehicle")
    routes = [list(map(int, row[2:])) for row in rows]
    if problem.check(problem.internal(routes)) != claim:
        raise ValueError("wrong cost")


@lru_cache(maxsize=4)
def cached(path, k, exact, digest):
    if pr.digest(path) != digest:
        raise ValueError(f"model changed {path}")
    return load(path, k, exact)


def schedule(cases, arms, seeds, budgets, threads, repeats, order_seed):
    rng = random.Random(order_seed)
    blocks = list(itertools.product(cases, seeds, budgets, threads, range(repeats)))
    rng.shuffle(blocks)
    trials = []
    for case, seed, ms, n, rep in blocks:
        order = list(arms)
        rng.shuffle(order)
        for arm in order:
            trials.append(dict(trial_id=f"{len(trials):06d}", case_id=case["id"], day=case["day"],
                               start=case["start"], group=case["group"], exact=case["exact"],
                               seed=seed, deadline_ms=ms, threads=n, repeat=rep, arm=arm))
    return trials


def command(binary, source, case, row, dest):
    arm, n = row["arm"], row["threads"]
    fleet = "--exact-routes" if case["exact"] else "--max-routes"
    cmd = [str(binary), "solve", str(source / case["model"]), fleet, str(case["k"]),
           "--selector", "en", "--seed", str(row["seed"]), "--restarts",
           "1000000" if arm == "B" else "8", "--time-ms", str(row["deadline_ms"] - 10),
           "--incumbents", str(dest / "events")]
    if case.get("previous"):
        cmd += ["--previous", str(source / case["previous"])]
    if n == 8:
        cmd += ["--threads", "8", "--strategy", "independent", "--parallel-stats", str(dest / "workers.json")]
    if arm == "C":
        cmd += ["--packing-fallback"]
    if arm in MODES:
        cmd += ["--initial-publication", MODES[arm]]
    return cmd


def summarize(events, deadline):
    timely = [e for e in events if e["valid"] and e["verified_ns"] < deadline * 1_000_000]
    first = timely[0] if timely else None
    best = min(timely, key=lambda e: e["cost"], default=None)
    improved = next((e for e in timely if e["cost"] < first["cost"]), None)
    def ms(e):
        return e["verified_ns"] / 1e6 if e else None
    return dict(first_ms=ms(first), first_cost=first and first["cost"], best_ms=ms(best),
                cost=best and best["cost"], improved_ms=ms(improved),
                invalid=sum(not e["valid"] for e in events), event_count=len(events),
                late=sum(e["verified_ns"] >= deadline * 1_000_000 for e in events),
                check_ms=sum(e["verified_ns"]-e["received_ns"] for e in events)/1e6)


def execute(binary, source, case, row, dest, cpus, stats_paths, trace):
    model = source / case["model"]
    problem = cached(model, case["k"], case["exact"], case["sha256"])
    if case.get("previous") and pr.digest(source / case["previous"]) != case["previous_sha256"]:
        raise ValueError("previous routes changed")
    cmd = command(binary, source, case, row, dest)
    env = dict(pr.ENV)
    env.pop("VRP_PHASE_TRACE", None)
    if trace:
        env["VRP_PHASE_TRACE"] = "1"
    before = throttling(stats_paths)
    events = []
    reader = pr.IncumbentReader(dest / "events")
    def poll():
        for raw, cost, meta in reader.read():
            received = clock()
            error = None
            try:
                verify(problem, raw, cost)
            except (ValueError, IndexError, OverflowError) as exc:
                error = str(exc)
            verified = clock()
            events.append(dict(received_ns=received-start, verified_ns=verified-start, valid=error is None,
                               error=error, cost=cost, sha256=hashlib.sha256(raw).hexdigest(), meta=meta))
    with (dest/"stdout").open("wb") as out, (dest/"stderr").open("wb") as err:
        start = clock()
        cutoff = start + row["deadline_ms"] * 1_000_000
        proc = subprocess.Popen(cmd, stdout=out, stderr=err, env=env,
                                preexec_fn=lambda: os.sched_setaffinity(0, cpus))
        killed = False
        try:
            while True:
                poll()
                pid, status, usage = os.wait4(proc.pid, os.WNOHANG)
                if pid:
                    finish = clock()
                    proc.returncode = os.waitstatus_to_exitcode(status)
                    break
                if clock() >= cutoff + 100_000_000 and not killed:
                    os.kill(proc.pid, 9)
                    killed = True
                if not reader.more:
                    time.sleep(.001)
            poll()
            while reader.more:
                poll()
        finally:
            reader.close()
            if proc.returncode is None:
                proc.kill()
                proc.wait()
    fields = {}
    packing = []
    for line in (dest/"stderr").read_text().splitlines():
        if line.startswith("status="):
            fields.update(pr.parse_fields(line))
        if line.startswith("packing "):
            packing.append(pr.parse_fields(line))
    result = summarize(events, row["deadline_ms"])
    normal = False
    if proc.returncode == 0 and finish < cutoff:
        output = (dest/"stdout").read_bytes()
        try:
            claim = int(output.splitlines()[-1].split()[1])
            verify(problem, output, claim)
            normal = clock() < cutoff
        except (IndexError, ValueError):
            raise ValueError(f"invalid final plan in {dest}")
    pr.atomic_json(dest/"observer.json", dict(command=cmd, events=events, fields=fields, packing=packing,
                                            throttling=throttle_delta(before, throttling(stats_paths))))
    return dict(**row, **result, exit=proc.returncode, killed=killed, status=fields.get("status", "error"),
                elapsed_ms=(finish-start)/1e6, normal_exit_available=normal, partial=reader.partial,
                iterations=int(fields["iterations"]) if "iterations" in fields else None,
                restarts=int(fields["restarts"]) if "restarts" in fields else None,
                peak_rss_kb=usage.ru_maxrss, cpu_s=usage.ru_utime+usage.ru_stime,
                packing_passes=sum(int(w["passes"]) for w in packing),
                reference_cost=case.get("witness_cost") or case.get("reference_cost"),
                expected_proof=case.get("proof") in ("oversized", "aggregate"))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("inputs", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--solver", type=Path, default=ROOT/"target/release/ails-rust")
    p.add_argument("--arms", nargs="+", choices=["A","B","C",*MODES], default=["A","B","C"])
    p.add_argument("--seeds", nargs="+", type=int, default=[31001,31002,31003])
    p.add_argument("--deadlines", nargs="+", type=int, default=[1000,5000])
    p.add_argument("--threads", nargs="+", type=int, choices=[1,8], default=[1,8])
    p.add_argument("--repeats", type=int, default=1)
    p.add_argument("--order-seed", type=int, default=734325)
    p.add_argument("--trace", action="store_true")
    p.add_argument("--limit", type=int, help="stop after this many total rows, resumable")
    a = p.parse_args()
    if min(a.deadlines) <= 10 or a.repeats < 1 or min(a.seeds)<0:
        p.error("invalid deadline, repeats or seed")
    for values in (a.arms, a.deadlines, a.seeds, a.threads):
        if len(values) != len(set(values)):
            p.error("duplicate treatment")
    source, output, binary = a.inputs.resolve(), a.output.resolve(), a.solver.resolve()
    manifest = source/"manifest.json"
    cases = json.loads(manifest.read_text())["cases"]
    lookup = {c["id"]:c for c in cases}
    if not cases or len(lookup) != len(cases):
        raise ValueError("empty or duplicate cases")
    rows = schedule(cases, a.arms, a.seeds, a.deadlines, a.threads, a.repeats, a.order_seed)
    host, paths = hardware()
    observer = sorted(set(host["allowed_cpus"]) - set(host["cpu_mask"]))
    if not observer:
        raise ValueError("need a separate observer CPU")
    pin([observer[0]])
    output.mkdir(parents=True, exist_ok=True)
    lock = (output/".lock").open("a")
    fcntl.flock(lock, fcntl.LOCK_EX|fcntl.LOCK_NB)
    frozen = dict(binary=pr.digest(binary), manifest=pr.digest(manifest), runner=pr.digest(Path(__file__)),
                  hardware=host, trace=a.trace, observer=observer[0], order_seed=a.order_seed,
                  schedule=rows, reserve_ms=10, poll_ms=1, cleanup_ms=100)
    path = output/"freeze.json"
    if path.exists() and json.loads(path.read_text()) != frozen:
        raise ValueError("binary, input, host or protocol changed on resume")
    pr.atomic_json(path, frozen)
    ledger = output/"trials.jsonl"
    committed = pr.journal(ledger, recover=True)
    if len(committed) > len(rows) or any(any(got[k]!=v for k,v in planned.items())
                                         for got,planned in zip(committed,rows)):
        raise ValueError("inconsistent resume ledger")
    print(f"scheduled={len(rows)} completed={len(committed)}",flush=True)
    for i,row in enumerate(rows[len(committed):a.limit],len(committed)):
        dest = output/"raw"/row["trial_id"]
        if dest.exists():
            dest.rename(dest.with_name(dest.name+f".interrupted-{time.time_ns()}"))
        dest.mkdir(parents=True)
        result = execute(binary,source,lookup[row["case_id"]],row,dest,host["cpu_mask"][:row["threads"]],paths,a.trace)
        pr.append_record(ledger,result)
        print(f'{i+1}/{len(rows)} {row["case_id"]} {row["arm"]} {result["cost"]} {result["status"]}',flush=True)
        if result["invalid"] or result["exit"] not in (0,3,4,-9):
            raise RuntimeError(f"inspect {dest}")
    lock.close()


if __name__ == "__main__":
    main()
