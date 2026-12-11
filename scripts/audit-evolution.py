#!/usr/bin/env python3
"""Audit the archived native results against the bundled training and public inputs."""
import csv
import gzip
import hashlib
import json
from pathlib import Path
import sys

ROOT=Path(__file__).resolve().parents[1]
sys.path[:0]=[str(ROOT/"benchmarks/operational"),str(ROOT/"benchmarks/public")]
from audit import route_bytes
from problem import load
from bench import read_instance, rust_result, verify_routes


def main():
    registry={}
    for part in ("train","selection"):
        bundle=ROOT/"evidence/operational/inputs"/part
        for day in json.loads((bundle/"manifest.json").read_bytes())["days"]:
            path=bundle/day["instance"]
            if hashlib.sha256(path.read_bytes()).hexdigest()!=day["instance_sha256"]:
                raise ValueError(f"{path}: operational instance changed")
            registry[day["case_id"]]=(day["instance_sha256"],load(path,day["fleet"],day["fleet_policy"]=="exactly"))
    with (ROOT/"benchmarks/public/manifest.csv").open() as fd:
        for record in csv.DictReader(fd):
            if record["split"]=="paper_design":
                registry[record["instance"]]=(record["sha256"],(*read_instance(record),int(record["capacity"])))
    count=0
    for folder in sorted((ROOT/"evolution/evidence").iterdir()):
        if not folder.is_dir():
            continue
        checked=0
        summary=json.loads((folder/"summary.json").read_bytes())
        with gzip.open(folder/"attempts.jsonl.gz","rt") as fd:
            for line in fd:
                entry=json.loads(line)
                if entry["kind"]!="solve" or entry["result"].get("status")!="ok":
                    continue
                trial,res=entry["trial"],entry["result"]
                case=trial["case"]
                expected,model=registry[case["id"]]
                if case["instance_sha256"]!=expected:
                    raise ValueError(f"{case['id']}: incorrect input digest")
                proc=res["process"]
                data=proc["stdout"].encode()
                if hashlib.sha256(data).hexdigest()!=res["routes_sha256"]:
                    raise ValueError(f"{folder.name}: route digest changed")
                if isinstance(model,tuple):
                    routes,claim,_=rust_result(proc["stdout"],proc["stderr"])
                    cost=verify_routes(*model,routes,claim)
                    vehicles=len(routes)
                else:
                    cost,vehicles=route_bytes(data,model)
                bks=case["reference_cost"]
                score=100*(cost-bks)/bks if bks else cost
                if (vehicles!=res["vehicles"] or cost!=res["cost"] or abs(score-res["score"])>1e-8):
                    raise ValueError(f"{case['id']}: feasibility, objective or score differs")
                checked+=1
        if checked!=summary["charged"]["solver_launches"]:
            raise ValueError(f"{folder.name}: incomplete successful trial coverage ({checked})")
        count+=checked
        print(f"{folder.name}: {checked} checked route sets")
    print(f"Audited {count} campaign route sets")


if __name__=="__main__":
    main()
