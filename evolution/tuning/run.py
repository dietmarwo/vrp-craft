#!/usr/bin/env python3
"""Select a published static control, then tune only that selector's constants."""

import argparse
import csv
import gzip
import hashlib
import importlib.metadata
import json
import re
import resource
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path
from statistics import fmean


STATIC_SELECTORS = ("seed", "pfd", "ddd", "en")
TRAIN_SEEDS = (10101, 10102)
SELECTION_SEEDS = (20101, 20102)
SCORING_STRATA = frozenset(("recurring", "unchanged", "stress"))
FAILURE_SCORE = 1e16
FLEET_FLAGS = {"at-most": "--max-routes", "exactly": "--exact-routes"}
CHECKED_OBJECTIVE = re.compile(r"verified cost=(\d+) vehicles=(\d+)\s*")


@dataclass(frozen=True)
class Parameter:
    name: str
    default: float
    lower: float
    upper: float
    power_of_two: bool = False

    def render(self, value):
        if self.power_of_two:
            value = 2 ** round(value)
        return format(value, ".12g")

    def describe(self):
        return {
            "name": self.name,
            "default": self.default,
            "optimizer_bounds": [self.lower, self.upper],
            "transform": "2 ** round(x)" if self.power_of_two else "identity",
        }


PARAMETERS = {
    "seed": (Parameter("walk_threshold", 0.5, 0.05, 0.95),),
    "pfd": (
        Parameter("walk_threshold", 0.8, 0.05, 0.95),
        Parameter("initial_frequency", 0.5, 0.08, 2.0),
        Parameter("rank_decay", 1.0, 0.2, 3.0),
    ),
    "ddd": (
        Parameter("shell_step", 1, -1, 5, True),
        Parameter("shell_decay", 0.9, 0.75, 0.999),
        Parameter("demand_weight", 1, 0.05, 3),
        Parameter("noise_weight", 1, 0.01, 2),
        Parameter("distance_offset", 1, 0.25, 8),
    ),
    "en": (Parameter("shell_step", 2, -1, 6, True),),
}

LEDGER_FIELDS = (
    "partition", "ticket", "selector", "parameters", "case_id", "stratum", "seed",
    "iterations_budget", "restart_budget", "iterations", "restarts", "selector_calls",
    "selector_fallbacks", "repairs", "failed_repairs", "status", "exit_code",
    "checker_exit_code", "checked_cost", "vehicles", "solve_wall_s", "check_wall_s",
    "first_feasible_ms", "search_ms", "end_to_end_ms", "route_sha256", "diagnostic",
)


def digest(content):
    return hashlib.sha256(content).hexdigest()


def file_digest(path):
    return digest(path.read_bytes())


def cpu_seconds(who):
    usage = resource.getrusage(who)
    return usage.ru_utime + usage.ru_stime


def write_json(path, data):
    path.write_text(json.dumps(data, indent=2, allow_nan=False) + "\n")


def load_days(path, partition, limit):
    content = json.loads(path.read_bytes())
    days = content["days"]
    if not days or any(day["partition"] != partition for day in days):
        raise ValueError(f"{path} does not contain only {partition} days")
    cases = [day for day in days if day["stratum"] in SCORING_STRATA][:limit]
    if not cases or len({case["case_id"] for case in cases}) != len(cases):
        raise ValueError(f"{path} must have nonempty scoring strata and unique IDs")
    for case in cases:
        case["instance_path"] = (path.parent / case["instance"]).resolve(strict=True)
        case["fleet_flag"] = FLEET_FLAGS[case["fleet_policy"]]
    return cases


def solve_case(binary, partition, ticket, selector, parameters, case, seed, iterations, restarts):
    fleet = [case["fleet_flag"], str(case["fleet"])]
    instance = case["instance_path"]
    assignments = param_text(parameters)
    solve = [binary, "solve", instance, "--selector", selector, "--seed", str(seed),
             "--iterations", str(iterations), "--restarts", str(restarts), *fleet]
    if parameters:
        solve.extend(["--selector-params", assignments])
    start = time.monotonic()
    result = subprocess.run(solve, capture_output=True, timeout=120)
    elapsed = time.monotonic() - start
    diagnostic = result.stderr.decode(errors="replace").strip()
    fields = dict(re.findall(r"\b([a-z_]+)=([^\s]+)", diagnostic))
    row = {key: fields.get(key) for key in LEDGER_FIELDS}
    row.update(
        partition=partition, ticket=ticket, selector=selector, parameters=assignments,
        case_id=case["case_id"], stratum=case["stratum"], seed=seed,
        iterations_budget=iterations, restart_budget=restarts,
        exit_code=result.returncode, solve_wall_s=round(elapsed, 6), diagnostic=diagnostic,
    )
    if result.returncode not in (0, 3, 4):
        raise RuntimeError(f"{ticket}/{case['case_id']}/{seed} solve failed: {diagnostic}")
    if result.returncode != 0:
        return row, None
    with tempfile.TemporaryDirectory(prefix="ails-checked-route-") as temp:
        route = Path(temp) / "result.routes"
        route.write_bytes(result.stdout)
        start = time.monotonic()
        checker = subprocess.run([binary, "check", instance, route, *fleet],
                                 capture_output=True, timeout=120)
        elapsed = time.monotonic() - start
    checked = CHECKED_OBJECTIVE.fullmatch(checker.stdout.decode(errors="replace"))
    row.update(checker_exit_code=checker.returncode, check_wall_s=round(elapsed, 6),
               route_sha256=digest(result.stdout))
    if checker.returncode == 0 and checked:
        row.update(checked_cost=int(checked[1]), vehicles=int(checked[2]))
    else:
        row.update(status="checker_failed",
                   diagnostic=diagnostic + "\n" + checker.stderr.decode(errors="replace").strip())
    raw = {
        "ticket": ticket,
        "partition": partition,
        "case_id": case["case_id"],
        "seed": seed,
        "route_stdout": result.stdout.decode("ascii"),
        "checker_stdout": checker.stdout.decode("ascii"),
        "checker_stderr": checker.stderr.decode(errors="replace"),
    }
    return row, raw


class Ledger:
    def __init__(self, path, args, partitions, executor, stream, route_stream):
        self.path = path
        self.args = args
        self.partitions = partitions
        self.executor = executor
        self.stream = stream
        self.route_stream = route_stream
        self.writer = csv.DictWriter(stream, fieldnames=LEDGER_FIELDS)
        self.writer.writeheader()
        self.trials = []

    def evaluate(self, ticket, partition, selector, parameters):
        seeds = TRAIN_SEEDS if partition == "train" else SELECTION_SEEDS
        children_start = cpu_seconds(resource.RUSAGE_CHILDREN)
        start = time.monotonic()
        futures = [
            self.executor.submit(solve_case, self.args.binary, partition, ticket, selector,
                                 parameters, case, seed, self.args.iterations, self.args.restarts)
            for case in self.partitions[partition] for seed in seeds
        ]
        completed = [future.result() for future in futures]
        elapsed = time.monotonic() - start
        children_cpu = cpu_seconds(resource.RUSAGE_CHILDREN) - children_start
        rows = [row for row, _ in completed]
        self.writer.writerows(rows)
        self.stream.flush()
        for _, record in completed:
            if record is not None:
                self.route_stream.write(json.dumps(record, separators=(",", ":")) + "\n")
        costs = [row["checked_cost"] for row in rows if row["checked_cost"] is not None]
        missing = len(rows) - len(costs)
        trial = {
            "ticket": ticket,
            "partition": partition,
            "selector": selector,
            "parameters": parameters,
            "solver_invocations": len(rows),
            "checker_invocations": sum(row["checker_exit_code"] is not None for row in rows),
            "requested_iterations": self.args.iterations * len(rows),
            "reported_iterations": sum(int(row["iterations"] or 0) for row in rows),
            "reported_restarts": sum(int(row["restarts"] or 0) for row in rows),
            "selector_calls": sum(int(row["selector_calls"] or 0) for row in rows),
            "selector_fallbacks": sum(int(row["selector_fallbacks"] or 0) for row in rows),
            "elapsed_seconds": round(elapsed, 6),
            "native_child_cpu_seconds": round(children_cpu, 6),
            "solve_process_wall_seconds_sum": round(sum(row["solve_wall_s"] or 0 for row in rows), 6),
            "check_process_wall_seconds_sum": round(sum(row["check_wall_s"] or 0 for row in rows), 6),
            "checked_feasible": len(costs),
            "missing_checked_cost": missing,
            "checked_cost_sum": sum(costs),
            "mean_checked_cost": None if missing else fmean(costs),
            "optimizer_fitness": FAILURE_SCORE + missing * 100 if missing else fmean(costs),
        }
        self.trials.append(trial)
        print(f"{partition} {ticket} {selector} {param_text(parameters)} "
              f"checked {len(costs)}/{len(rows)} mean={trial['mean_checked_cost']}", flush=True)
        return trial


def param_text(parameters):
    return ",".join(f"{key}={value}" for key, value in parameters.items())


def ranked_complete(trials):
    return sorted((trial for trial in trials if trial["missing_checked_cost"] == 0),
                  key=lambda trial: (trial["checked_cost_sum"], trial["ticket"]))


def describe_manifest(path, cases, seeds):
    return {
        "manifest_sha256": file_digest(path),
        "seeds": list(seeds),
        "cases": [{
            "case_id": case["case_id"],
            "stratum": case["stratum"],
            "fleet_policy": case["fleet_policy"],
            "fleet": case["fleet"],
            "instance_sha256": file_digest(case["instance_path"]),
        } for case in cases],
    }


def run_static(ledger):
    training = [ledger.evaluate(f"static-{index:02}", "train", selector, {})
                for index, selector in enumerate(STATIC_SELECTORS)]
    rankings = ranked_complete(training)
    if not rankings:
        raise RuntimeError("no published selector passed training feasibility")
    training_winner = rankings[0]
    validation = ledger.evaluate("static-confirm", "selection", training_winner["selector"], {})
    if validation["missing_checked_cost"]:
        raise RuntimeError("published training winner did not pass fresh validation feasibility")
    freeze_path = ledger.path / "frozen-static.json"
    write_json(freeze_path, {
        "selector": training_winner["selector"],
        "parameters": {},
        "training_ticket": training_winner["ticket"],
        "validation_ticket": validation["ticket"],
    })
    return {
        "training_ranking": [trial["selector"] for trial in rankings],
        "selected": training_winner["selector"],
        "frozen": freeze_path.name,
        "frozen_sha256": file_digest(freeze_path),
    }


def run_tuning(ledger, static_config):
    import numpy as np
    from fcmaes.bitecpp import minimize
    from scipy.optimize import Bounds

    args = ledger.args
    frozen = json.loads(static_config.read_bytes())
    selector = frozen["selector"]
    space = PARAMETERS[selector]
    version = importlib.metadata.version("fcmaes")
    if version != "2.3.0":
        raise RuntimeError(f"the recorded API requires fcmaes 2.3.0, found {version}")
    origin = {parameter.name: format(parameter.default, ".12g") for parameter in space}
    training = [ledger.evaluate("tune-00-origin", "train", selector, origin)]
    trace = []
    failures = []

    def objective(point):
        ticket = f"tune-{len(trace) + 1:02}"
        parameters = {parameter.name: parameter.render(value)
                      for parameter, value in zip(space, point, strict=True)}
        trace.append({"ticket": ticket, "point": list(map(float, point)), "native": parameters})
        try:
            trial = ledger.evaluate(ticket, "train", selector, parameters)
        except Exception as error:
            failures.append(error)
            return FAILURE_SCORE
        training.append(trial)
        return trial["optimizer_fitness"]

    callback_start = time.monotonic()
    result = minimize(
        objective,
        Bounds([parameter.lower for parameter in space], [parameter.upper for parameter in space]),
        max_evaluations=args.optimizer_evals,
        rg=np.random.default_rng(args.optimizer_seed),
    )
    callback_seconds = round(time.monotonic() - callback_start, 6)
    if failures:
        raise RuntimeError("native solver callback failed") from failures[0]
    if not result.success or result.nfev != args.optimizer_evals or len(trace) != args.optimizer_evals:
        raise RuntimeError(f"BiteOpt did not deliver the complete evaluation budget: {result}")

    finalists = []
    seen = set()
    for trial in ranked_complete(training):
        key = tuple(trial["parameters"].items())
        if key not in seen:
            seen.add(key)
            finalists.append(trial)
        if len(finalists) == args.finalists:
            break
    if len(finalists) != args.finalists:
        raise RuntimeError("insufficient distinct complete configurations for fresh validation")
    validation = [ledger.evaluate(f"validation-{index:02}", "selection", selector, trial["parameters"])
                  for index, trial in enumerate(finalists, 1)]
    ranked = ranked_complete(validation)
    if not ranked:
        raise RuntimeError("no tuned finalist passed fresh validation feasibility")
    selected = ranked[0]
    freeze_path = ledger.path / "frozen-tuned.ails"
    freeze_path.write_text("AILS-CANDIDATE 1\nkind=tuned\nbase=" + selector + "\n" + "".join(
        f"{name}={value}\n" for name, value in selected["parameters"].items()
    ))
    return {
        "optimizer": "fcmaes.bitecpp BiteOpt",
        "fcmaes_version": version,
        "optimizer_seed": args.optimizer_seed,
        "optimizer_seconds_including_callbacks": callback_seconds,
        "optimizer_reported_evals": int(result.nfev),
        "optimizer_reported_best": {"point": list(map(float, result.x)), "fitness": float(result.fun)},
        "search_space": [parameter.describe() for parameter in space],
        "optimizer_trace": trace,
        "finalists": [{"training_ticket": train["ticket"], "validation_ticket": valid["ticket"]}
                      for train, valid in zip(finalists, validation, strict=True)],
        "frozen_static_source_sha256": file_digest(static_config),
        "selected": selected,
        "frozen": freeze_path.name,
        "frozen_sha256": file_digest(freeze_path),
    }


def record_arm(path, args, partitions, operation):
    path.mkdir(parents=True, exist_ok=False)
    start = time.monotonic()
    driver_start = cpu_seconds(resource.RUSAGE_SELF)
    children_start = cpu_seconds(resource.RUSAGE_CHILDREN)
    routes = path / "checked-routes.jsonl.gz"
    with (
        ThreadPoolExecutor(max_workers=args.workers) as executor,
        (path / "trials.csv").open("w") as stream,
        gzip.open(routes, "wt", encoding="utf-8") as route_stream,
    ):
        ledger = Ledger(path, args, partitions, executor, stream, route_stream)
        summary = operation(ledger)
    elapsed = time.monotonic() - start
    driver_cpu = cpu_seconds(resource.RUSAGE_SELF) - driver_start
    children_cpu = cpu_seconds(resource.RUSAGE_CHILDREN) - children_start
    summary.update({
        "schema": 1,
        "iterations_per_solve": args.iterations,
        "restart_limit_per_solve": args.restarts,
        "parallel_solver_slots": args.workers,
        "start_policy": "cold",
        "score": "mean independently checked integer cost, after complete feasibility gate",
        "native_binary_sha256": file_digest(args.binary),
        "runner_sha256": file_digest(Path(__file__)),
        "route_archive_sha256": file_digest(routes),
        "train": describe_manifest(args.train, partitions["train"], TRAIN_SEEDS),
        "selection": describe_manifest(args.selection, partitions["selection"], SELECTION_SEEDS),
        "trials": ledger.trials,
        "elapsed_seconds": round(elapsed, 6),
        "driver_cpu_seconds": round(driver_cpu, 6),
        "native_child_cpu_seconds": round(children_cpu, 6),
        "total_accounted_cpu_seconds": round(driver_cpu + children_cpu, 6),
        "solve_process_wall_seconds_sum": round(sum(trial["solve_process_wall_seconds_sum"]
                                                      for trial in ledger.trials), 6),
        "check_process_wall_seconds_sum": round(sum(trial["check_process_wall_seconds_sum"]
                                                      for trial in ledger.trials), 6),
    })
    for partition in ("train", "selection"):
        trials = [trial for trial in ledger.trials if trial["partition"] == partition]
        summary[partition]["work"] = {
            "configurations_evaluated": len(trials),
            **{name: sum(trial[name] for trial in trials) for name in (
                "solver_invocations", "checker_invocations", "requested_iterations",
                "reported_iterations", "reported_restarts", "selector_calls", "selector_fallbacks",
            )},
        }
    write_json(path / "summary.json", summary)
    return path / summary["frozen"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/ails-rust"))
    parser.add_argument("--train", required=True, type=Path)
    parser.add_argument("--selection", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--stage", choices=("static", "tune", "both"), default="both")
    parser.add_argument("--static-config", type=Path)
    parser.add_argument("--iterations", type=int, default=120)
    parser.add_argument("--restarts", type=int, default=8)
    parser.add_argument("--optimizer-evals", type=int, default=8)
    parser.add_argument("--optimizer-seed", type=int, default=41331)
    parser.add_argument("--finalists", type=int, default=3)
    parser.add_argument("--workers", type=int, default=2)
    parser.add_argument("--limit-cases", type=int, help="limit each partition for a smoke run")
    args = parser.parse_args()
    if min(args.iterations, args.restarts, args.workers, args.optimizer_evals, args.finalists) < 1:
        parser.error("budgets must be positive")
    if args.limit_cases is not None and args.limit_cases < 1:
        parser.error("--limit-cases must be positive")
    if (args.stage == "tune") != (args.static_config is not None):
        parser.error("--static-config is required for --stage tune only")
    if args.finalists > 1 + args.optimizer_evals:
        parser.error("more finalists than eligible training configurations")
    args.binary = args.binary.resolve(strict=True)
    partitions = {key: load_days(getattr(args, key), key, args.limit_cases)
                  for key in ("train", "selection")}
    static_config = args.static_config
    if args.stage in ("static", "both"):
        static_config = record_arm(args.output / "published-static", args, partitions, run_static)
    if args.stage in ("tune", "both"):
        record_arm(args.output / "parameter-only", args, partitions,
                   lambda ledger: run_tuning(ledger, static_config))


if __name__ == "__main__":
    main()
