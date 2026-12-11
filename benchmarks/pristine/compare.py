#!/usr/bin/env python3
"""Measure pristine Java AILS-II and release Rust baseline in fresh processes."""

import argparse
import csv
import json
import os
from pathlib import Path
import platform
import random
import statistics
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
PUBLIC = HERE.parent / "public"
sys.path.insert(0, str(PUBLIC))

from bench import ROOT, java_result, read_instance, run_child, rust_result, sha, verify_routes

CASES = ("X-n101-k25", "X-n420-k130", "X-n573-k30", "X-n1001-k43")
SOLVERS = ("java-pristine", "rust-baseline")
ITERATIONS = 30
REPLICATES = 3
RUST_SEEDS = (0, 1, 2)


def command(solver, tools, row, seed):
    instance = PUBLIC / row["file"]
    if solver == "java-pristine":
        return [
            "java", "-Xmx1536m", "-XX:ActiveProcessorCount=1", "-jar", tools.java,
            "-file", instance, "-rounded", "true", "-stoppingCriterion", "Iteration",
            "-limit", ITERATIONS, "-best", "-1",
        ]
    return [
        tools.rust, "solve", instance, "--iterations", ITERATIONS,
        "--seed", seed, "--selector", "baseline",
    ]


def run_trial(tools, row, coords, demand, solver, label, seed, directory):
    task = command(solver, tools, row, seed)
    prefix = directory / f"{row['instance']}-{solver}-{label}"
    stdout, stderr = prefix.with_suffix(".stdout"), prefix.with_suffix(".stderr")
    metrics_path = prefix.with_suffix(".json")
    wrapper = [tools.measure, metrics_path, *task]
    work = run_child(wrapper, stdout, stderr, 180, tools.cpu)
    if work["returncode"] != 0:
        raise RuntimeError(f"{prefix.name} failed: {work}")
    measured = json.loads(metrics_path.read_text())
    details = {
        "instance": row["instance"],
        "sha256": row["sha256"],
        "bks": int(row["bks"]),
        "solver": solver,
        "replicate": label,
        "seed": seed,
        "cpu": tools.cpu,
        "stdout": stdout.name,
        "stderr": stderr.name,
        "metrics_file": metrics_path.name,
        "returncode": work["returncode"],
        "command": ["taskset", "-c", str(tools.cpu), *map(str, task)],
        **measured,
    }
    parser = java_result if solver == "java-pristine" else rust_result
    routes, claimed, metrics = parser(stdout.read_text(), stderr.read_text())
    if metrics["iterations"] != ITERATIONS:
        raise ValueError(f"{prefix.name}: expected {ITERATIONS} iterations, got {metrics}")
    cost = verify_routes(coords, demand, int(row["capacity"]), routes, claimed)
    details.update(
        cost=cost,
        gap_pct=100 * (cost - int(row["bks"])) / int(row["bks"]),
        vehicles=len(routes),
        checked=True,
        routes=routes,
        solver_metrics=metrics,
    )
    return details


def brief(rows):
    headers = ("Instance", "Solver", "Checked costs", "Median ms [min–max]", "Median peak RSS KiB [min–max]")
    lines = ["| " + " | ".join(headers) + " |", "| " + " | ".join(["---"] * len(headers)) + " |"]
    for instance in CASES:
        for solver in SOLVERS:
            subset = [row for row in rows if row["instance"] == instance and row["solver"] == solver]
            costs = ", ".join(str(row["cost"]) for row in subset)
            times = [row["elapsed_ms"] for row in subset]
            memory = [row["peak_rss_kib"] for row in subset]
            values = (
                instance, solver, costs,
                f"{statistics.median(times):.1f} [{min(times):.1f}–{max(times):.1f}]",
                f"{statistics.median(memory):,.0f} [{min(memory):,}–{max(memory):,}]",
            )
            lines.append("| " + " | ".join(values) + " |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpu", type=int, default=8)
    parser.add_argument("--out", type=Path, default=ROOT / "evidence/pristine")
    parser.add_argument("--rust", type=Path, default=ROOT / "target/release/ails-rust")
    parser.add_argument("--java", type=Path, default=ROOT / "target/java/pristine.jar")
    tools = parser.parse_args()
    tools.out = tools.out.resolve()
    tools.rust = tools.rust.resolve(strict=True)
    tools.java = tools.java.resolve(strict=True)
    tools.out.mkdir(parents=True, exist_ok=True)
    compiler = os.environ.get("CC", "cc")
    with TemporaryDirectory(prefix="ails-pristine-") as workdir:
        tools.measure = Path(workdir) / "measure"
        subprocess.run(
            [compiler, "-O2", "-Wall", "-Wextra", "-Werror", str(HERE / "measure.c"),
             "-o", str(tools.measure)],
            check=True,
        )
        return compare(tools)


def compare(tools):
    binaries = {"java_sha256": sha(tools.java), "rust_sha256": sha(tools.rust)}
    logs = tools.out / "logs"
    logs.mkdir(exist_ok=True)
    with (PUBLIC / "manifest.csv").open(newline="") as stream:
        manifest = {row["instance"]: row for row in csv.DictReader(stream)}
    random_order = random.Random(2179)
    rows = []
    warmups = []
    print(f"CPU {tools.cpu}, {ITERATIONS} iterations, {REPLICATES} measured replicates", flush=True)
    for name in CASES:
        row = manifest[name]
        if row["routine"] != "1" or row["split"] != "independent":
            raise ValueError(f"{name}: expected frozen independent routine subset")
        coords, demand = read_instance(row)
        for solver in SOLVERS:
            warmups.append(run_trial(
                tools, row, coords, demand, solver, "warmup",
                3 if solver == "rust-baseline" else None, logs,
            ))
        for replicate, rust_seed in enumerate(RUST_SEEDS):
            order = list(SOLVERS)
            random_order.shuffle(order)
            for solver in order:
                measured = run_trial(
                    tools, row, coords, demand, solver, replicate,
                    rust_seed if solver == "rust-baseline" else None, logs,
                )
                rows.append(measured)
                print(f"{name} {solver} {replicate} {measured['cost']} "
                      f"{measured['elapsed_ms']:.1f} ms {measured['peak_rss_kib']} KiB", flush=True)
    cpu = Path("/proc/cpuinfo").read_text().splitlines()
    model = next(line.split(":", 1)[1].strip() for line in cpu if line.startswith("model name"))
    java = subprocess.run(["java", "-version"], check=True, capture_output=True, text=True)
    if binaries != {"java_sha256": sha(tools.java), "rust_sha256": sha(tools.rust)}:
        raise ValueError("solver binary changed during measurement")
    metadata = {
        "status": "complete",
        "cpu_model": model,
        "platform": platform.platform(),
        "cpu": tools.cpu,
        "iterations": ITERATIONS,
        "java_version": java.stderr.strip(),
        "rust_version": subprocess.check_output(["rustc", "--version"], text=True).strip(),
        "pristine_commit": "e631331c76f001e652af9895e27f0fd8da8698c0",
        "launcher_sha256": sha(HERE / "measure.c"),
        "rss_method": "Linux wait4 rusage for the directly launched solver process",
        **binaries,
        "manifest_sha256": sha(PUBLIC / "manifest.csv"),
        "warmups": warmups,
        "measured": rows,
    }
    (tools.out / "runs.json").write_text(json.dumps(metadata, indent=2) + "\n")
    (tools.out / "summary.md").write_text(brief(rows))
    return 0


if __name__ == "__main__":
    sys.exit(main())
