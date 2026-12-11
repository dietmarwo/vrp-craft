#!/usr/bin/env python3
"""Replay every archived operational incumbent from route bytes and immutable day inputs."""
import argparse
from collections import Counter, defaultdict
import csv
import hashlib
import json
from pathlib import Path
import tarfile

from problem import load
from workload import digest


def require(condition, message):
    if not condition:
        raise ValueError(message)


def table(file):
    with file.open(newline="") as fd:
        return list(csv.DictReader(fd))


def route_bytes(data, p):
    lines=data.decode().splitlines()
    require(len(lines)>=2 and lines[0]=="AILS-ROUTES 1 external-ids","wrong route header")
    rows=[]
    for ix,text in enumerate(lines[1:-1],1):
        fields=text.split()
        require(len(fields)>=3 and fields[:2]==["route",str(ix)],"malformed or out-of-order route")
        rows.append(list(map(int,fields[2:])))
    claim=lines[-1].split()
    require(len(claim)==2 and claim[0]=="cost","malformed objective")
    value=p.check(p.internal(rows))
    require(value==int(claim[1]),"route objective mismatch")
    return value,len(rows)


def audit(directory):
    run=json.loads((directory/"manifest.json").read_text())
    for name in ("trials","incumbents"):
        require(digest(directory/(name+".csv"))==run[name+"_sha256"],f"{name} checksum changed")
    work=directory/"workload"
    workload=json.loads((work/"manifest.json").read_text())
    problems={}
    for d in workload["days"]:
        path=work/d["instance"]
        require(digest(path)==d["instance_sha256"],"instance changed")
        problems[d["case_id"]]=load(path,d["fleet"],d["fleet_policy"]=="exactly")
        if d["previous"]:
            require(digest(work/d["previous"])==d["previous_sha256"],"previous plan changed")
    trials=table(directory/"trials.csv")
    events=table(directory/"incumbents.csv")
    by_id={r["trial_id"]:r for r in trials}
    require(len(by_id)==len(trials)==len(run["run_order"]) and set(by_id)==set(run["run_order"]),
            "trial ledger differs from scheduled IDs")
    files={}
    by_trial=defaultdict(list)
    for event in events:
        tid=event["trial_id"]
        trial=by_id[tid]
        previous=by_trial[tid]
        require(int(event["event_index"])==len(previous),"incumbents out of order")
        observed=float(event["observed_ms"])
        verified=float(event["verified_ms"])
        require(0<=observed<=verified<=float(trial["deadline_ms"]),"late verified event")
        if previous:
            require(float(previous[-1]["verified_ms"])<=verified,"nonmonotone clock")
        previous.append(event)
        require(event["route"] not in files,"duplicate route snapshot path")
        files[event["route"]]=(event,problems[trial["case_id"]])
    def check_bytes(name,data):
        event,problem=files.pop(name)
        require(hashlib.sha256(data).hexdigest()==event["route_sha256"],f"{name}: hash mismatch")
        cost,vehicles=route_bytes(data,problem)
        require(cost==int(event["checked_cost"]) and vehicles==int(event["vehicles"]),f"{name}: metrics disagree")
    count=len(files)
    archive=directory/"trials.tar.gz"
    if archive.exists():
        with tarfile.open(archive,mode="r|gz") as reader:
            for entry in reader:
                name=entry.name.removeprefix("./")
                if name in files and entry.isfile():
                    check_bytes(name, reader.extractfile(entry).read())
    else:
        for name in list(files):
            require((directory/name).resolve().is_relative_to(directory.resolve()),"unsafe route path")
            check_bytes(name,(directory/name).read_bytes())
    require(not files,"missing archived route bytes")
    counts=Counter()
    for trial in trials:
        found=by_trial[trial["trial_id"]]
        counts[trial["status"]] += 1
        if trial["status"]=="unavailable":
            require(trial["available"].lower()=="false" and not any(trial[k] for k in (
                    "verified_cost","vehicles","route","first_feasible_ms","first_improvement_ms","bound","gap")),
                    "unavailable comparator has a scored outcome")
            continue
        if not found:
            require(not trial["verified_cost"] and not trial["route"],"plan reported without verified route")
            continue
        best=min(found,key=lambda r:int(r["checked_cost"]))
        require(trial["status"]=="feasible" and trial["route"]==best["route"] and
                trial["route_sha256"]==best["route_sha256"] and trial["verified_cost"]==best["checked_cost"] and
                trial["vehicles"]==best["vehicles"], "wrong final incumbent")
        require(abs(float(trial["first_feasible_ms"])-float(found[0]["verified_ms"]))<1e-6,
                "time to first feasibility differs")
    print(f"{directory.name}: {len(trials)} scheduled trials, {count} independently rechecked route snapshots, "
          +", ".join(f"{n} {s}" for s,n in sorted(counts.items())))
    return len(trials),count


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs",type=Path,nargs="+")
    for run_path in parser.parse_args().runs:
        audit(run_path)
