"""Run paired VRPDDP solver comparisons and preserve auditable JSON results."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import subprocess
import sys
import time

from generate import DEFAULT_SIZES, encoded, instance
from verify import measure


ROOT = Path(__file__).resolve().parents[2]
BRIDGE = ROOT / "python/vrp_craft/vrpddp.py"
POOL_LIMIT = 16_000
CONFIGS = {
    "serial": ["--workers", "1", "--pool-limit", "0"],
    "independent": ["--workers", "2", "--pool-limit", "0", "--no-cooperate"],
    "cooperative": ["--workers", "2", "--pool-limit", "0"],
    "pool": ["--workers", "2", "--pool-limit", str(POOL_LIMIT)],
    "master": ["--workers", "2", "--pool-limit", str(POOL_LIMIT), "--master"],
}


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def command_output(*command):
    try:
        result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=True)
    except (OSError, subprocess.CalledProcessError):
        return None
    return result.stdout.strip()


def read_if_present(path):
    try:
        return Path(path).read_text(encoding="utf-8").strip()
    except OSError:
        return None


def provenance(binary, allowed, selected):
    source = [ROOT / "Cargo.toml", ROOT / "src" / "lib.rs", ROOT / "src/bin/vrpddp.rs", BRIDGE]
    source.extend((ROOT / "src/vrpddp").glob("*.rs"))
    source.extend(Path(__file__).resolve().parent.glob("*.py"))
    source.append(ROOT / "tests/vrpddp.rs")
    return {
        "started_utc": datetime.now(timezone.utc).isoformat(),
        "commit": command_output("git", "rev-parse", "HEAD"),
        "git_status": command_output("git", "status", "--porcelain"),
        "rustc": command_output("rustc", "--version", "--verbose"),
        "cargo": command_output("cargo", "--version"),
        "python": sys.version,
        "platform": platform.platform(),
        "processor": next((line.partition(":")[2].strip() for line in
                           (read_if_present("/proc/cpuinfo") or "").splitlines()
                           if line.startswith("model name")), None),
        "process_cpu_affinity": selected,
        "original_cpu_affinity": allowed,
        "cgroup_cpu_max": read_if_present("/sys/fs/cgroup/cpu.max"),
        "binary": str(binary),
        "binary_sha256": sha256(binary),
        "source_sha256": {str(path.relative_to(ROOT)): sha256(path)
                          for path in sorted(source) if path.is_file()},
        "configurations": CONFIGS,
    }


def run_solver(command, time_limit, grace):
    started = time.perf_counter()
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, start_new_session=True) as process:
        try:
            stdout, stderr = process.communicate(timeout=time_limit + grace)
            timed_out = False
        except subprocess.TimeoutExpired:
            timed_out = True
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            stdout, stderr = process.communicate()
    wall = time.perf_counter() - started
    return {
        "wall_seconds": wall,
        "within_requested_budget": wall <= time_limit,
        "timed_out": timed_out,
        "returncode": process.returncode,
        "stdout": stdout,
        "stderr": stderr,
    }


def run_one(args, target, case, input_seed, solver_seed, config, budget):
    source, data, regime, size = case
    run_dir = target / f"{regime}-{input_seed}-{solver_seed}-{budget:g}-{config}"
    run_dir.mkdir()
    solution_path = run_dir / "solution.json"
    stats_path = run_dir / "stats.json"
    command = [sys.executable, str(BRIDGE), "--instance", str(source), "--output",
               str(solution_path), "--stats", str(stats_path), "--binary", str(args.binary),
               "--seed", str(solver_seed), "--time-limit", str(budget), *CONFIGS[config]]
    if args.iterations is not None:
        command.extend(["--iterations", str(args.iterations)])
    result = {
        "regime": regime, "customers": size, "instance_seed": input_seed,
        "instance_sha256": sha256(source), "solver_seed": solver_seed,
        "config": config, "time_limit": budget, "iterations_per_worker": args.iterations,
        "command": command,
    }
    try:
        result.update(run_solver(command, budget, args.process_grace))
        if result["timed_out"] or result["returncode"] != 0:
            raise ValueError("subprocess timed out" if result["timed_out"] else "subprocess failed")
        result.update(measure(data, json.loads(solution_path.read_text(encoding="utf-8"))))
        stats = json.loads(stats_path.read_text(encoding="utf-8"))
        if stats["cost"] != result["cost"]:
            raise ValueError("solver stats and checked objective differ")
        result["stats"] = stats
        result["error"] = None
    except (OSError, ValueError, KeyError, TypeError) as exc:
        result["error"] = str(exc)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/vrpddp")
    parser.add_argument("--output", type=Path, required=True, help="new output directory")
    parser.add_argument("--case", choices=DEFAULT_SIZES, action="append")
    parser.add_argument("--size", type=int, help="override the customer count for each selected case")
    parser.add_argument("--instance-seed", type=int, action="append")
    parser.add_argument("--seed", type=int, action="append")
    parser.add_argument("--config", choices=CONFIGS, action="append")
    parser.add_argument("--time-limit", type=float, action="append")
    parser.add_argument("--iterations", type=int, help="optional fixed-work cap per worker")
    parser.add_argument("--cpu-count", type=int, default=2)
    parser.add_argument("--process-grace", type=float, default=1.0)
    args = parser.parse_args()
    if args.iterations is not None and args.iterations < 0:
        parser.error("--iterations must be nonnegative")
    if args.size is not None and args.size < 1:
        parser.error("--size must be positive")
    if args.cpu_count < 1 or not 0 <= args.process_grace < float("inf"):
        parser.error("CPU count must be positive and process grace must be finite and nonnegative")
    budgets = list(dict.fromkeys(args.time_limit or [10.0]))
    if any(not 0 < budget < float("inf") for budget in budgets):
        parser.error("time limits must be finite and positive")
    args.binary = args.binary.resolve()
    if not args.binary.is_file() or not os.access(args.binary, os.X_OK):
        parser.error(f"solver binary is not executable: {args.binary}")

    allowed, selected = None, None
    if hasattr(os, "sched_getaffinity"):
        allowed = sorted(os.sched_getaffinity(0))
        selected = allowed[:args.cpu_count]
        os.sched_setaffinity(0, selected)

    target = args.output.resolve()
    target.mkdir(parents=True)
    (target / "manifest.json").write_text(encoded(provenance(args.binary, allowed, selected)),
                                          encoding="utf-8")
    regimes = dict.fromkeys(args.case or DEFAULT_SIZES)
    input_seeds = dict.fromkeys(args.instance_seed or [9187])
    solver_seeds = dict.fromkeys(args.seed or [41, 59, 83])
    configs = dict.fromkeys(args.config or ["serial", "independent", "cooperative"])
    failures = 0
    with (target / "runs.jsonl").open("w", encoding="utf-8") as records:
        for regime in regimes:
            for input_seed in input_seeds:
                size = DEFAULT_SIZES[regime] if args.size is None else args.size
                data = instance(regime, size, input_seed)
                source = target / f"{regime}-{input_seed}.json"
                source.write_text(encoded(data), encoding="utf-8")
                case = source, data, regime, size
                for solver_seed in solver_seeds:
                    for budget in budgets:
                        for config in configs:
                            result = run_one(args, target, case, input_seed, solver_seed, config, budget)
                            records.write(encoded(result))
                            records.flush()
                            label = f"{regime} instance={input_seed} seed={solver_seed} {config}"
                            if result["error"] is None:
                                print(f"{label} {result['wall_seconds']:.3f}s/{budget:g}s "
                                      f"cost={result['cost']} routes={result['route_count']} "
                                      f"split={result['split_fraction']:.1%}", flush=True)
                            else:
                                failures += 1
                                print(f"{label} error={result['error']}", file=sys.stderr, flush=True)
    return int(failures != 0)


if __name__ == "__main__":
    sys.exit(main())
