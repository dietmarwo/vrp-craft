#!/usr/bin/env python3
"""Secondary fleet/load and exact-bound summaries from completed operational trials."""
import argparse
from collections import defaultdict
import csv
from pathlib import Path
from statistics import median
import sys
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from report import compare, feasible, finite, read_rows, write_csv


def summarize(rows, out):
    groups=defaultdict(list)
    for r in rows:
        load=float(r["utilization"])
        groups["fleet_size",r["fleet"]].append(r)
        band="under_80pct" if load<.8 else "80_to_under_95pct" if load<.95 else "95pct_or_more"
        groups["load_band",band].append(r)
    result=[]
    for (attribute,bucket),subset in groups.items():
        pairs,_=compare(subset,"designed")
        for r in pairs:
            if r["fleet_policy"]=="all" and r["reference"] in ("tuned","ortools","gurobi","reuse","repair"):
                result.append(dict(group=attribute,level=bucket,**r))
    write_csv(out/"fleet-and-load.csv",result)
    mip=defaultdict(list)
    for r in rows:
        if r["arm"]=="gurobi":
            mip[r["stratum"],r["start"],r["deadline_ms"]].append(r)
    result=[]
    for (s,start,ms),group in sorted(mip.items()):
        ok=[r for r in group if feasible(r)]
        bounded=[r for r in ok if finite(r["bound"]) is not None]
        matched=sum(abs(float(r["verified_cost"])-float(r["bound"]))<=1e-6 for r in bounded)
        gaps=[100*(float(r["verified_cost"])-float(r["bound"]))/float(r["verified_cost"])
              for r in bounded if float(r["verified_cost"])>0]
        result.append(dict(stratum=s,start=start,deadline_ms=ms,total=len(group),feasible=len(ok),
                           with_bound=len(bounded),matching_integral_objective_and_bound=matched,
                           proven_infeasible=sum(r["status"]=="proven_infeasible" for r in group),
                           unavailable=sum(r["status"]=="unavailable" for r in group),
                           median_checked_gap_pct=median(gaps) if gaps else None))
    write_csv(out/"gurobi-bounds.csv",result)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trials",nargs="+",type=Path)
    parser.add_argument("--out",type=Path,required=True)
    args=parser.parse_args()
    args.out.mkdir(exist_ok=True,parents=True)
    summarize(read_rows(args.trials),args.out)
