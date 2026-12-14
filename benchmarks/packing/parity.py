#!/usr/bin/env python3
"""Check constructor records or fixed-work equality against the original release."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0,str(HERE.parent / "public"))
from bench import HERE as PUBLIC, read_instance, verify_routes


def check_x(log):
    rows = {r["instance"]:r for r in csv.DictReader((PUBLIC / "manifest.csv").open()) if r["set"] == "X"}
    found = {}
    for line in log.read_text().splitlines():
        if "PACKING_X " not in line:
            continue
        r = json.loads(line.split("PACKING_X ",1)[1])
        name, fleet = r["instance"], r["fleet"]
        k = int(name.split("-k")[1])
        xy,demand = read_instance(rows[name])
        if (name,fleet) in found or r["limit"] != k or len(r["routes"]) > k or (
                fleet=="exactly" and len(r["routes"]) != k):
            raise ValueError(name)
        verify_routes(xy,demand,int(rows[name]["capacity"]),r["routes"],r["cost"])
        found[name,fleet] = r
    if set(found) != {(name,f) for name in rows for f in ("at_most","exactly")} or len(found)!=200:
        raise ValueError("missing X instance or fleet")
    for fleet in ("at_most","exactly"):
        data = [r for (name,f),r in found.items() if f==fleet]
        print(json.dumps(dict(fleet=fleet, n=len(data), retries=[r["instance"] for r in data if r["passes"]>1],
                              gap=statistics.median(100*(r["cost"]/int(rows[r["instance"]]["bks"])-1) for r in data),
                              peak={key:max(r[key] for r in data) for key in ("transitions","other_work","peak_bytes")})))


def fixed_work(base, candidate):
    models = [(PUBLIC.parent.parent/"vendor/ails-java/data/E-n22-k4.vrp",4),
              (PUBLIC/"data/X-n101-k25.vrp",25), (PUBLIC/"data/X-n106-k14.vrp",14)]
    for path,k in models:
        for threads in (1,8):
            for policy in ("--max-routes","--exact-routes"):
                for seed in (31001,31002,31003):
                    records = []
                    for solver in (base,candidate):
                        with TemporaryDirectory() as tmp:
                            stats = Path(tmp)/"worker.json"
                            events = Path(tmp)/"events"
                            cmd = [solver,"solve",path,policy,str(k),"--seed",str(seed),"--iterations","3",
                                   "--restarts","8","--selector","en","--incumbents",events]
                            if threads==8:
                                cmd += ["--threads","8","--strategy","independent","--parallel-stats",stats]
                            p = subprocess.run(cmd, capture_output=True)
                            if p.returncode not in (0,3):
                                raise ValueError(p.stderr)
                            worker = []
                            if threads==8:
                                keys = ("seed","first_checked_cost","first_checked_edges","restarts",
                                        "iterations","accepted_moves","best_cost","best_route_hash")
                                worker = [{k:w[k] for k in keys} for w in json.loads(stats.read_text())["workers"]]
                            else:
                                worker = [t for t in p.stderr.decode().split() if "=" in t and "_ms=" not in t]
                                worker += [line for line in events.read_text().splitlines() if not line.startswith("incumbent")]
                            records.append((p.returncode,hashlib.sha256(p.stdout).hexdigest(),worker))
                    if records[0] != records[1]:
                        raise ValueError((path.name,threads,policy,seed,records))
                    print(json.dumps(dict(model=path.name,threads=threads,policy=policy,seed=seed,
                                          exit=records[0][0],sha256=records[0][1],matched=True)))


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--x-log",type=Path)
    parser.add_argument("--compare",nargs=2,type=Path)
    args=parser.parse_args()
    if args.x_log:
        check_x(args.x_log)
    if args.compare:
        fixed_work(*args.compare)
    if not args.compare and not args.x_log:
        parser.error("select --x-log or --compare")
