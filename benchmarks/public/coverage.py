#!/usr/bin/env python3
"""Verify all native policies against the public corpus at a short fixed-work budget."""
import argparse
import concurrent.futures
import csv
import gzip
import io
import json
import os
from pathlib import Path
import queue
import random
import statistics
import tempfile

from bench import HERE, ROOT, read_instance, run_child, sha, verify_routes

POLICIES = ("baseline", "seed", "pfd", "ddd", "en")
FIELDS = ("selector", "cost", "vehicles", "iterations", "accepted_moves", "repairs",
          "failed_repairs", "selector_calls", "selector_fallbacks", "setup_ms",
          "first_feasible_ms", "shared_initial_ms", "branch_ms", "selector_ms", "routes")


def parse_case(stdout, row, budget, seed):
    coords, demands = read_instance(row)
    if len(stdout.splitlines()) != len(POLICIES):
        raise ValueError(f"{row['instance']}: expected five policy outputs")
    arms = []
    for line, policy in zip(stdout.splitlines(), POLICIES):
        values = line.split("\t")
        if len(values) != len(FIELDS):
            raise ValueError(f"{row['instance']}: unexpected benchmark record")
        arm = dict(zip(FIELDS, values))
        for key in FIELDS[1:9]:
            arm[key] = int(arm[key])
        for key in FIELDS[9:-1]:
            arm[key] = float(arm[key])
        if arm["selector"] != policy or arm["iterations"] != budget:
            raise ValueError(f"{row['instance']}: wrong selector or iteration count")
        routes = [list(map(int, route.split(","))) for route in arm["routes"].split(";")]
        verify_routes(coords, demands, int(row["capacity"]), routes, arm["cost"])
        if arm["vehicles"] != len(routes):
            raise ValueError(f"{row['instance']}: route count mismatch")
        arm["gap_percent"] = 100.0 * (arm["cost"] / float(row["bks"]) - 1.0)
        arms.append(arm)
    return dict(instance=row["instance"], instance_sha256=row["sha256"], seed=seed,
                set=row["set"], split=row["split"], bks=int(row["bks"]), arms=arms)


def case_job(row, seed, budget, args, slots, binary_hash):
    path = args.output / f"{row['instance']}.{seed}.{budget}.json.gz"
    if path.exists():
        with gzip.open(path, "rt") as fd:
            record = json.load(fd)
        if record["binary_sha256"] != binary_hash or record["instance_sha256"] != row["sha256"]:
            raise ValueError(f"{path}: incompatible run fingerprint; use a fresh output directory")
        return record
    cpu = slots.get()
    try:
        with tempfile.TemporaryDirectory() as work:
            out, err = (Path(work) / x for x in ("out", "err"))
            run = run_child([args.binary, HERE / row["file"], str(seed), str(budget)],
                            out, err, args.timeout, cpu)
            if run["returncode"] or run["timed_out"]:
                raise RuntimeError(f"{row['instance']} {seed}: {run}: {err.read_text()[-2048:]}")
            record = parse_case(out.read_text(), row, budget, seed)
            record.update(process=run, cpu=cpu, binary_sha256=binary_hash)
    finally:
        slots.put(cpu)
    temp = path.with_suffix(".tmp")
    with temp.open("wb") as fd, gzip.GzipFile(fileobj=fd, mode="wb", mtime=0) as compressed:
        compressed.write(json.dumps(record, separators=(",", ":")).encode())
    temp.replace(path)
    return record


def interval(day_diffs):
    rng = random.Random(351004)
    n = len(day_diffs)
    samples = sorted(statistics.mean(rng.choices(day_diffs, k=n)) for _ in range(4000))
    return statistics.mean(day_diffs), samples[100], samples[3899]


def report(records, output):
    rows = []
    for record in records:
        for arm in record["arms"]:
            row = {k: v for k, v in arm.items() if k != "routes"}
            row.update({k: record[k] for k in ("instance", "seed", "set", "split", "bks")})
            row["five_arm_peak_rss_kib"] = record["process"]["peak_rss_kib"]
            rows.append(row)
    rows.sort(key=lambda r: (r["set"],r["instance"],r["seed"],r["selector"]))
    with (output / "native-coverage.csv").open("w") as fd:
        writer=csv.DictWriter(fd, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)
    lines = ["# Native equal-work corpus results", "",
             f"{len(records)} instance/seed groups, {len(rows)} independently validated route plans. "
             "Every group shares the cold construction, repair and initial local optimum. "
             "Each arm starts with fresh search state and its own deterministic random streams. "
             "The stored RSS is the process peak for the five arms together. Shared and branch times are recorded separately.", "",
             "| Set | Policy | Instances | Mean gap to pinned BKS | Paired cost improvement over baseline, % (95% interval) | Raw selector fallbacks / calls |",
             "|---|---|---:|---:|---:|---:|"]
    for group in ("X", "AGS", "paper_design", "independent"):
        subset = [r for r in rows if group in (r["set"],r["split"])]
        if not subset:
            continue
        baseline={(r["instance"],r["seed"]):r["cost"] for r in subset if r["selector"]=="baseline"}
        for name in POLICIES:
            arms=[r for r in subset if r["selector"]==name]
            changes={}
            for r in arms:
                b=baseline[r["instance"],r["seed"]]
                changes.setdefault(r["instance"],[]).append(100*(b-r["cost"])/b)
            avg,lo,hi=interval([statistics.mean(v) for v in changes.values()])
            rate=f"{sum(r['selector_fallbacks'] for r in arms)} / {sum(r['selector_calls'] for r in arms)}" if name!="baseline" else "—"
            gap=statistics.mean(r["gap_percent"] for r in arms)
            lines.append(f"| {group} | {name} | {len(changes)} | {gap:.4f}% | {avg:+.4f} [{lo:+.4f}, {hi:+.4f}] | {rate} |")
    lines += ["", "Positive paired improvement means lower route cost. Replicates are averaged within "
              "instance before a deterministic 4,000-sample paired instance bootstrap. X includes both "
              "paper-design and independent subsets. AGS contains ten instances. The June 2026 BKS "
              "values and rounding rules are in manifest.csv. These short runs do not reproduce the "
              "paper’s long time budgets. The JSON gzip files include every route for independent audit."]
    (output / "native-coverage.md").write_text("\n".join(lines)+"\n")


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/corpus_case")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--seeds", default="17,31")
    parser.add_argument("--x-iters", type=int, default=30)
    parser.add_argument("--ags-iters", type=int, default=10)
    parser.add_argument("--cpus", default=",".join(str(c) for c in sorted(os.sched_getaffinity(0))[:3]))
    parser.add_argument("--tier", choices=("all","X","AGS"), default="all")
    parser.add_argument("--timeout", type=int, default=1200)
    args=parser.parse_args()
    args.binary=args.binary.resolve()
    binary_hash=sha(args.binary)
    args.output.mkdir(parents=True,exist_ok=True)
    with (HERE/"manifest.csv").open() as fd:
        manifest=[r for r in csv.DictReader(fd) if args.tier in ("all",r["set"])]
    seeds=list(map(int,args.seeds.split(",")))
    cpus=list(map(int,args.cpus.split(",")))
    slots=queue.Queue()
    for c in cpus: slots.put(c)
    jobs=[(row,seed,args.x_iters if row["set"]=="X" else args.ags_iters) for row in manifest for seed in seeds]
    jobs.sort(key=lambda j: -int(j[0]["dimension"]))
    with concurrent.futures.ThreadPoolExecutor(len(cpus)) as pool:
        futures=[pool.submit(case_job,*j,args,slots,binary_hash) for j in jobs]
        records=[]
        for future in concurrent.futures.as_completed(futures):
            records.append(future.result())
            if len(records)%20==0:print(f"{len(records)}/{len(futures)} groups checked",flush=True)
    report(records,args.output)
    print(f"{len(records)} groups verified, {len(records)*len(POLICIES)} routesets.")

if __name__=="__main__":
    main()
