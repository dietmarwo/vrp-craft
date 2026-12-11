#!/usr/bin/env python3
"""Exercise Java and HGS on the broad native equal-iteration budgets."""
import argparse
import concurrent.futures
import csv
import gzip
import json
import queue
import tempfile
from pathlib import Path

from bench import HERE, ROOT, command_for, hgs_result, java_result, read_instance, run_child, sha, verify_routes


def exit_status(run, output):
    if run["timed_out"]:
        return "timeout"
    if run["returncode"] == 3 and "status\tno_feasible_found\t" in output:
        return "no_feasible_found"
    return "failed"


def trial(row, solver, args, slots, digest):
    output = args.out / f"{row['instance']}-{solver}-{args.seed}.json.gz"
    if output.exists():
        with gzip.open(output, "rt") as fd:
            prior = json.load(fd)
        if prior["binary_sha256"] != digest or prior["instance_sha256"] != row["sha256"]:
            raise ValueError(f"{output}: fingerprint changed, use fresh output")
        return prior
    budget = 30 if args.tier == "X" else 10
    record = dict(instance=row["instance"], set=row["set"], solver=solver, seed=args.seed,
                  bks=int(row["bks"]), budget=budget, instance_sha256=row["sha256"],
                  binary_sha256=digest, unit="outer iterations", memory_mib=args.memory_mib,
                  watchdog_seconds=args.watchdog)
    n = int(row["dimension"])
    if (8 if solver == "hgs" else 4) * n * n / 1048576 + 256 > args.memory_mib:
        record["status"] = "memory_envelope"
    else:
        coords, demand = read_instance(row)
        cpu = slots.get()
        try:
            with tempfile.TemporaryDirectory() as work:
                out, err, sol = (Path(work) / name for name in ("stdout", "stderr", "sol"))
                cmd = command_for(args, solver, row, "iterations", budget, args.seed, sol)
                run = run_child(cmd, out, err, args.watchdog, cpu)
                record.update(run, cpu=cpu)
                if run["returncode"] or run["timed_out"]:
                    diagnostic = (err.read_text() + out.read_text())[-1024:]
                    record.update(status=exit_status(run, diagnostic), error=diagnostic)
                else:
                    if solver == "hgs":
                        routes, cost, metrics = hgs_result(out.read_text(), sol)
                    else:
                        routes, cost, metrics = java_result(out.read_text(), err.read_text())
                    verify_routes(coords, demand, int(row["capacity"]), routes, cost)
                    if int(metrics["iterations"]) != budget:
                        raise ValueError(f"{output}: iteration mismatch")
                    record.update(status="verified", cost=cost, routes=routes, metrics=metrics)
        finally:
            slots.put(cpu)
    temp = output.with_suffix(".tmp")
    with gzip.open(temp, "wt") as fd:
        json.dump(record, fd, separators=(",", ":"))
    temp.replace(output)
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--cpus", default="0,1,2")
    parser.add_argument("--tier", choices=("X", "AGS"), required=True)
    parser.add_argument("--seed", type=int, default=17)
    parser.add_argument("--solvers", default="java-baseline,hgs")
    parser.add_argument("--watchdog", type=int, default=180)
    parser.add_argument("--memory-mib", type=int, default=2048)
    parser.add_argument("--java", type=Path, default=ROOT / "target/java/ahd.jar")
    parser.add_argument("--hgs", type=Path, default=ROOT / "target/public-hgs/hgs")
    args = parser.parse_args()
    args.java, args.hgs = args.java.resolve(), args.hgs.resolve()
    solvers = args.solvers.split(",")
    if set(solvers) - {"java-baseline", "hgs"}:
        parser.error("expected java-baseline,hgs")
    with (HERE / "manifest.csv").open() as fd:
        rows = [r for r in csv.DictReader(fd) if r["set"] == args.tier]
    args.out.mkdir(exist_ok=True, parents=True)
    slots = queue.Queue()
    cpus = list(map(int, args.cpus.split(",")))
    for cpu in cpus:
        slots.put(cpu)
    hashes = {s: sha(args.hgs if s == "hgs" else args.java) for s in solvers}
    with concurrent.futures.ThreadPoolExecutor(len(cpus)) as pool:
        futures = [pool.submit(trial, row, s, args, slots, hashes[s]) for row in rows for s in solvers]
        for j, f in enumerate(concurrent.futures.as_completed(futures), 1):
            result = f.result()
            if result["status"] != "verified" or j % 20 == 0:
                print(j, len(futures), result["instance"], result["solver"], result["status"], flush=True)


if __name__ == "__main__":
    main()
