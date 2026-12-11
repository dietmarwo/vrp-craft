#!/usr/bin/env python3
"""Import dated operator days into the fixed-fleet runner's manifest format."""
import argparse
from datetime import date, datetime
import json
from pathlib import Path
import re
import shutil
import tempfile
from zoneinfo import ZoneInfo

from problem import load, route_file
from workload import digest, validate_freeze, write_json

PARTITIONS = ("train", "selection", "held-out")
SAFE_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,100}\Z")


def instant(text):
    value = datetime.fromisoformat(text.replace("Z", "+00:00"))
    if value.tzinfo is None:
        raise ValueError(f"timestamp needs UTC offset: {text}")
    return value


def input_file(root, name):
    path = (root / name).resolve(strict=True)
    if not path.is_relative_to(root) or not path.is_file():
        raise ValueError(f"expected regular file inside source directory: {name}")
    return path


def validate_index(index):
    if index.get("schema") != 1 or not index.get("cost_unit"):
        raise ValueError("specify schema 1 and a cost unit")
    zone = ZoneInfo(index["timezone"])
    records = index["days"]
    if not records:
        raise ValueError("no days in index")
    seen, groups, chronology, series_dates = set(), {}, [], set()
    for r in records:
        key, part, series = r["case_id"], r["partition"], r["series"]
        if not SAFE_ID.fullmatch(key) or key in seen or part not in PARTITIONS:
            raise ValueError(f"invalid or duplicated case/partition {key}")
        seen.add(key)
        dt = date.fromisoformat(r["date"])
        if (series, dt) in series_dates:
            raise ValueError(f"duplicate date within series {series}, {dt}")
        series_dates.add((series,dt))
        chronology.append((dt,PARTITIONS.index(part)))
        if groups.setdefault(r["base_day"],part) != part:
            raise ValueError(f"{key}: related base days cross partitions")
        if (r["fleet_policy"] not in ("at-most","exactly") or type(r["fleet"]) is not int
                or r["fleet"] < 1 or not r["family"] or not series):
            raise ValueError(f"{key}: invalid fleet or template metadata")
        cutoff = instant(r["dispatch_cutoff"])
        if cutoff.astimezone(zone).date() != dt or instant(r["input_as_of"]) > cutoff:
            raise ValueError(f"{key}: day or availability differs from cutoff")
        if r.get("previous"):
            if date.fromisoformat(r["previous_date"]) >= dt or instant(r["previous_available_at"]) > cutoff:
                raise ValueError(f"{key}: previous plan unavailable before dispatch")
    for (_, earlier), (_, later) in zip(sorted(chronology), sorted(chronology)[1:]):
        if later < earlier:
            raise ValueError("partitions must be chronological")
    by_date = {}
    for dt, part in chronology:
        if by_date.setdefault(dt,part) != part:
            raise ValueError("one calendar day crosses partitions")


def build(source, selected, output, freeze=None):
    if output.exists():
        raise ValueError(f"output already exists: {output}")
    root = source.resolve().parent
    index = json.loads(source.read_text())
    validate_index(index)
    lock = validate_freeze(freeze) if selected == "held-out" else None
    records = [r for r in index["days"] if r["partition"] == selected]
    if not records:
        raise ValueError(f"no days in {selected}")
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        dest = Path(temp)/"bundle"
        for sub in ("instances","history"):
            (dest/sub).mkdir(parents=True,exist_ok=True)
        days = []
        history = {}
        index_by_id = {r["case_id"]:r for r in index["days"]}
        for r in sorted(records,key=lambda x:(x["date"],x["series"])):
            key = r["case_id"]
            src = input_file(root,r["instance"])
            p = load(src,r["fleet"],r["fleet_policy"]=="exactly")
            if any(row[i] or any(value < 0 or value != p.matrix[j][i] for j,value in enumerate(row))
                   for i,row in enumerate(p.matrix)):
                raise ValueError(f"{key}: shared native profile needs a nonnegative symmetric metric with a zero diagonal")
            instance = Path("instances") / (key+".vrp")
            shutil.copyfile(src,dest/instance)
            previous = prev_hash = None
            if r.get("previous"):
                file = input_file(root,r["previous"])
                routes, _ = route_file(file)
                flat = [node for route in routes for node in route]
                if len(set(flat)) != len(flat) or p.depot in flat:
                    raise ValueError(f"{key}: previous routes repeat a stop or include today's depot")
                prior_id=r["previous_case_id"]
                if not SAFE_ID.fullmatch(prior_id):
                    raise ValueError(f"{key}: unsafe previous case id")
                prior=index_by_id.get(prior_id)
                if prior is None:
                    prior={"instance":r["previous_instance"],"fleet":r["previous_fleet"],
                           "fleet_policy":r["previous_fleet_policy"],"date":r["previous_date"]}
                if prior["date"]!=r["previous_date"] or prior["fleet_policy"] not in ("at-most","exactly"):
                    raise ValueError(f"{key}: previous service date or fleet policy invalid")
                prior_src=input_file(root,prior["instance"])
                yesterday=load(prior_src,prior["fleet"],prior["fleet_policy"]=="exactly")
                external,claimed=route_file(file)
                if yesterday.check(yesterday.internal(external))!=claimed:
                    raise ValueError(f"{key}: previous objective differs from source-day check")
                prev_instance="instances/"+prior_id+"-source.vrp"
                previous="history/"+prior_id+".routes"
                prev_hash=digest(file)
                history_row=dict(case_id=prior_id,date=prior["date"],instance=prev_instance,
                                 routes=previous,available_at=r["previous_available_at"],
                                 fleet=prior["fleet"],fleet_policy=prior["fleet_policy"],
                                 instance_sha256=digest(prior_src),sha256=prev_hash)
                if history.setdefault(prior_id,history_row)!=history_row:
                    raise ValueError(f"{key}: inconsistent source-day history for {prior_id}")
                shutil.copyfile(prior_src,dest/prev_instance)
                shutil.copyfile(file,dest/previous)
            row={k:r[k] for k in ("case_id","date","series","family","partition","base_day","stratum",
                                   "fleet","fleet_policy","dispatch_cutoff","input_as_of")}
            row.update(timezone=index["timezone"], instance=str(instance), instance_sha256=digest(src),
                       changes=r.get("changes","operator supplied"), customers=len(p.ids)-1, depot=p.depot,
                       capacity=p.capacity, demand=sum(p.demands), utilization=sum(p.demands)/(p.vehicles*p.capacity),
                       previous=previous, previous_sha256=prev_hash, previous_available_at=r.get("previous_available_at"),
                       previous_case_id=r.get("previous_case_id"), witness=None, proof=None)
            days.append(row)
        manifest=dict(schema=1,profile="historical",synthetic=False,split={"partition":selected},days=days,
                      cost_unit=index["cost_unit"],history=list(history.values()),freeze=lock,source_index_sha256=digest(source))
        write_json(dest/"manifest.json",manifest)
        dest.rename(output)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("index",type=Path)
    parser.add_argument("--partition",choices=PARTITIONS,required=True)
    parser.add_argument("--output",type=Path,required=True)
    parser.add_argument("--freeze",type=Path)
    args=parser.parse_args()
    build(args.index,args.partition,args.output,args.freeze)
