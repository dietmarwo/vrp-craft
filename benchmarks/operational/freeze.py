#!/usr/bin/env python3
"""Seal inputs, configurations and executable identities before dispatch evaluation."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import subprocess

HERE=Path(__file__).resolve().parent
ROOT=HERE.parents[1]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def relative(path):
    return str(path.resolve(strict=True).relative_to(ROOT))


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ("binary","designed","tuned","static","comparator-config","train-manifest","selection-manifest","out"):
        parser.add_argument("--"+name,type=Path,required=True)
    parser.add_argument("--artifact",type=Path,action="append",default=[])
    args=parser.parse_args()
    protocol={"preregistration":"benchmarks/operational/preregistration.md","primary_deadline_ms":1000,
              "primary_seeds":list(range(31001,31011)),"primary_stratum":"recurring",
              "secondary_deadlines_ms":[10000,60000],"secondary_seeds":[31001],
              "secondary_case":"first lexicographic ordinary recurring held-out case ID",
              "primary_candidate":"designed","primary_reference":"tuned","business_threshold":None,
              "bootstrap_series":10000,"bootstrap_seed":260223092}
    artifacts=[args.binary,args.designed,args.tuned,args.static,args.comparator_config,
               args.train_manifest,args.selection_manifest,*args.artifact,ROOT/protocol["preregistration"],
               ROOT/"benchmarks/synthetic-split.csv",ROOT/"Cargo.toml",ROOT/"build.rs",
               *sorted((ROOT/"src").rglob("*.rs"))]
    for name in ["workload.py","problem.py","worker.py","adapters.py","run.py","report.py","freeze.py"]:
        artifacts.append(HERE/name)
    manifests = []
    for path in (args.train_manifest,args.selection_manifest):
        manifest=json.loads(path.read_text())
        manifests.append(manifest)
        for day in manifest["days"]:
            for name in ("instance","previous","witness"):
                if day.get(name):
                    source=path.parent/day[name]
                    if digest(source)!=day[name+"_sha256"]:
                        raise ValueError(f"{day['case_id']}: {name} has changed")
                    artifacts.append(source)
    design_days,select_days=[x["days"] for x in manifests]
    if not design_days or not select_days or max(r["date"] for r in design_days)>=min(r["date"] for r in select_days):
        raise ValueError("training and selection must be nonempty and chronological")
    slots={}
    for slot, path in (("designed",args.designed),("tuned",args.tuned)):
        output=subprocess.check_output([args.binary.resolve(),"candidate-info",slot],text=True)
        info=dict(token.split("=",1) for token in output.split() if "=" in token)
        if info.get("candidate_sha256") != digest(path) or info.get("candidate_kind") != slot:
            raise ValueError(f"offline binary's {slot} identity differs from {path}: {info}")
        slots[slot]=info
    data={"schema":1,"protocol":protocol,"files":dict(sorted((relative(p),digest(p)) for p in set(artifacts))),
          "binary":relative(args.binary),"candidate_ids":slots,"comparator_config":relative(args.comparator_config),
          "machine":platform.machine(),"system":platform.system()}
    args.out.parent.mkdir(parents=True,exist_ok=True)
    with args.out.open("x") as fd:
        json.dump(data,fd,indent=2,sort_keys=True)
        fd.write("\n")
    print(f"{len(data['files'])} artifact hashes sealed; {digest(args.out)}")


if __name__=="__main__":
    main()
