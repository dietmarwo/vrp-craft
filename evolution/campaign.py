#!/usr/bin/env python3
"""Run an offline AILS selector campaign from recorded model responses."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import csv
from decimal import Decimal, DecimalException
import fcntl
import json
import math
import os
from pathlib import Path
import platform
import queue
import random
import shutil
import statistics
import sys
import time

from worker import (ROOT, PUBLIC, atomic_json, atomic_write, build, digest,
                    identity, run, sha, solve)
from bench import read_instance

OPERATIONAL = ROOT / "benchmarks" / "operational"
sys.path.insert(0, str(OPERATIONAL))
from problem import load as load_problem

HERE = Path(__file__).resolve().parent
BOOTSTRAP = HERE / "bootstrap" / "seed.ails"
OPERATORS = {
    "independent": "Invent a selector with an independent design.",
    "inspired": "Create a distinct selector inspired by the recorded parents.",
    "modify": "Make a structural modification to the single recorded parent.",
    "parameters": "Vary numeric literals while retaining the parent's strategy, anchor and expression structure.",
}
GRAMMAR = """Return AILS-CANDIDATE 1, then kind=designed, strategy=rank|greedy,
anchor=random|demand|depot and score=WHITESPACE SEPARATED REVERSE POLISH EXPRESSION.
Scores rank from high to low, tied by customer ID. Select exactly the ruin quota.
Features: demand depot anchor last saving successor same_route step noise.
Operators: + - * / min max abs log1p sqrt. Rank scores once; greedy rescores
remaining eligible customers after each choice. All intermediate values must be finite.
"""
DESIGN_NAMES = ("X-n251-k28", "X-n256-k16", "X-n275-k28", "X-n359-k29", "X-n411-k19",
                "X-n459-k26", "X-n561-k42", "X-n613-k62", "X-n701-k44", "X-n783-k48")


def load_json(path):
    return json.loads(path.read_text())


def unique(items, label):
    if len(set(items)) != len(items):
        raise ValueError(f"duplicate {label}")
    return items


def parse_profile(path):
    config = load_json(path)
    for key in ("population", "generations", "slots_per_operator", "finalists"):
        if type(config[key]) is not int or config[key] < 1:
            raise ValueError(f"{key} must be a positive integer")
    for key in ("train_seeds", "validation_seeds"):
        seeds = config[key]
        if not seeds or any(type(seed) is not int or not 0 <= seed < 2**64 for seed in seeds):
            raise ValueError(f"{key} must contain unsigned 64-bit seeds")
        unique(seeds, key)
    if set(config["train_seeds"]) & set(config["validation_seeds"]):
        raise ValueError("finalists require fresh validation seeds")
    mode = config["budget"]["mode"]
    if mode not in ("iterations", "time_ms", "milliseconds_per_node"):
        raise ValueError(f"unknown budget mode {mode}")
    if type(config["budget"]["amount"]) is not int or config["budget"]["amount"] <= 0:
        raise ValueError("budget amount must be a positive integer")
    early = config.get("early_probability")
    if early is not None:
        if not 0 <= early <= 0.9:
            raise ValueError("early_probability must be in [0,0.9]")
        if config["dataset"] != "public-paper-design":
            raise ValueError("Appendix B.3 requires an objective with percentage gaps")
    for key in ("proposal_calls", "judge_calls", "build_attempts", "compile_seconds",
                "solver_launches", "solver_core_hours"):
        value = config["limits"][key]
        if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
            raise ValueError(f"{key} budget must be finite and nonnegative")
    return config


def public_rows():
    with (PUBLIC / "manifest.csv").open(newline="") as manifest:
        rows = [row for row in csv.DictReader(manifest) if row["split"] == "paper_design"]
    if {row["instance"] for row in rows} != set(DESIGN_NAMES):
        raise ValueError("pinned CVRPLIB Appendix B.2 instances have changed")
    return [{**row, "id": row["instance"], "reference_cost": int(row["bks"]),
             "path": PUBLIC / row["file"], "fleet": None, "fleet_policy": "flexible",
             "previous": None, "partition": "paper_design"} for row in rows]


def operational_rows(manifest, partition, config):
    rows = []
    for day in load_json(manifest)["days"]:
        if day["partition"] != partition:
            raise ValueError(f"{manifest}: unexpected partition {day['partition']}")
        if day["stratum"] not in config.get("strata", ["recurring", "unchanged", "stress"]):
            continue
        instance = (manifest.parent / day["instance"]).resolve()
        if "EDGE_WEIGHT_TYPE : EUC_2D" not in instance.read_text():
            raise ValueError(f"{instance}: this profile requires rounded EUC_2D")
        instance_hash = sha(instance)
        if instance_hash != day["instance_sha256"]:
            raise ValueError(f"{instance}: checksum differs from manifest")
        if day["fleet_policy"] not in ("exactly", "at-most") or int(day["fleet"]) <= 0:
            raise ValueError(f"invalid fleet policy in {day['case_id']}")
        problem = load_problem(instance, day["fleet"], day["fleet_policy"] == "exactly")
        if problem.depot != day["depot"] or problem.capacity != day["capacity"]:
            raise ValueError(f"{instance}: depot or capacity differs from manifest")
        previous = day.get("previous") if config.get("start", "cold") == "warm" else None
        previous = (manifest.parent / previous).resolve() if previous else None
        if previous is not None and sha(previous) != day["previous_sha256"]:
            raise ValueError(f"{previous}: previous plan checksum differs from manifest")
        rows.append({**day, "id": day["case_id"], "path": instance,
                     "sha256": instance_hash, "dimension": len(problem.ids), "reference_cost": None,
                     "previous": previous, "problem": problem})
    return rows


def cases(config, manifest, partition):
    if config["dataset"] == "public-paper-design":
        rows = public_rows()
    elif config["dataset"] == "operational-rounded-euc" and manifest is not None:
        rows = operational_rows(manifest, partition, config)
    else:
        raise ValueError("supply the operational manifest for this profile")
    unique([row["id"] for row in rows], "case IDs")
    if not rows:
        raise ValueError(f"no eligible cases for {partition}")
    for row in rows:
        if "problem" not in row:
            row["coords"], row["demand"] = read_instance(row)
        row["capacity"] = int(row["capacity"])
        budget = config["budget"]
        row["limit"] = budget["amount"]
        if budget["mode"] == "milliseconds_per_node":
            row["limit"] *= int(row["dimension"])
        row["restarts"] = config.get("restarts", 8)
    return rows


def case_identity(case):
    return {"id": case["id"], "instance_sha256": case["sha256"],
            "previous_sha256": sha(case["previous"]) if case["previous"] else None,
            "partition": case["partition"], "fleet": case["fleet"],
            "fleet_policy": case["fleet_policy"], "restarts": case["restarts"],
            "limit": case["limit"], "reference_cost": case["reference_cost"],
            "distance": "rounded EUC_2D", "matrix_identity": "determined by instance bytes"}


def engine_sources():
    return [ROOT / f for f in ("Cargo.toml", "Cargo.lock", "build.rs")] + sorted(
        (ROOT / "src").rglob("*.rs"))


def snapshot_engine(path):
    files = [(source.relative_to(ROOT), source.read_bytes()) for source in engine_sources()]
    revision = identity({str(name): digest(data) for name, data in files})
    for name, data in files:
        target = path / name
        target.parent.mkdir(parents=True, exist_ok=True)
        if not target.exists():
            atomic_write(target, data)
        elif target.read_bytes() != data:
            raise ValueError(f"engine snapshot mismatch for {name}; use a distinct campaign directory")
    return revision


def harness_revision():
    harness = [Path(__file__), HERE / "worker.py", PUBLIC / "bench.py", OPERATIONAL / "problem.py"]
    return identity({str(path.relative_to(ROOT)): sha(path) for path in harness})


def load_replay(path):
    replay = {}
    if path is not None and path.exists():
        for line in path.read_text().splitlines():
            if not line.strip():
                continue
            item = json.loads(line)
            if type(item["slot"]) is not int or item["slot"] < 0 or item["slot"] in replay:
                raise ValueError("replay slot must be a unique, nonnegative integer")
            replay[item["slot"]] = item
    return replay


def replay_candidate(item, request, directory):
    for key in ("operator", "parents", "sample_seed"):
        if key in item and item[key] != request[key]:
            raise ValueError(f"replay slot {item['slot']} disagrees with requested {key}")
    for key in ("model", "version", "prompt"):
        if not isinstance(item[key], str) or not item[key].strip():
            raise ValueError(f"replay slot {item['slot']} requires recorded {key}")
    if not isinstance(item["usage"], dict):
        raise ValueError("recorded model usage must be an object")
    if type(item["sample_seed"]) is not int:
        raise ValueError("recorded sample_seed must be an integer")
    path = (directory / item["source"]).resolve()
    if not path.is_relative_to(directory):
        raise ValueError("candidate source must be within the replay directory")
    data = path.read_bytes()
    declared = item.get("response", {}).get("source_sha256")
    if declared is not None and declared != digest(data):
        raise ValueError(f"replay slot {item['slot']} source hash differs from recorded response")
    return data


def source_shape(source):
    """Canonical DSL identity, ignoring comment, field order and literal spelling."""
    try:
        lines = [line.strip() for line in source.decode().splitlines()
                 if line.strip() and not line.lstrip().startswith("#")]
        if not lines or lines[0] != "AILS-CANDIDATE 1":
            return None
        values = {}
        for line in lines[1:]:
            key, value = (part.strip() for part in line.split("=", 1))
            if key in values:
                return None
            values[key] = value
        if set(values) != {"kind", "strategy", "anchor", "score"}:
            return None
        def normalize(token):
            try:
                value = Decimal(token)
                if value.is_finite():
                    return value.normalize().to_eng_string() if value else "0"
            except DecimalException:
                pass
            return token
        values["score"] = " ".join(normalize(token) for token in values["score"].split())
        return values
    except (UnicodeError, ValueError):
        return None


def judge_decision(records):
    if len(records) != 3:
        raise ValueError("Vote-3 needs exactly three recorded judges")
    for record in records:
        if record["decision"] not in ("evaluate", "reject"):
            raise ValueError("recorded judge decision must be evaluate or reject")
        if any(not isinstance(record[key], str) or not record[key].strip()
               for key in ("model", "version", "prompt")):
            raise ValueError("each judge requires a recorded model, version and prompt")
        if not isinstance(record["usage"], dict) or type(record["sample_seed"]) is not int:
            raise ValueError("each judge requires usage and sample-seed provenance")
    unique([record["sample_seed"] for record in records], "judge sample seeds")
    tally = sum(record["decision"] == "reject" for record in records)
    return {"judgments": records, "reject_votes": tally, "reject": tally >= 2}


def early_decision(partial, threshold, minimum, draw):
    if minimum is None or threshold is None or partial <= threshold:
        return {"probability": 0.0, "draw": None, "reject": False}
    gap_fraction = partial / 100
    probability = min(minimum + 0.1, max(minimum, gap_fraction))
    return {"probability": probability, "draw": draw, "reject": draw < probability}


def rank(row):
    return row["score"], row["candidate_id"]


def parents_for(population, operator, rng):
    count = min(len(population), 2 if operator == "inspired" else int(operator != "independent"))
    pool = sorted(population, key=rank)
    parents = []
    for _ in range(count):
        index = rng.choices(range(len(pool)), weights=range(len(pool), 0, -1), k=1)[0]
        parents.append(pool.pop(index))
    return parents


class Ledger:
    def __init__(self, path):
        self.path = path
        self.attempts = []
        for file in sorted(path.glob("*.json")):
            attempt = load_json(file)
            if attempt["state"] == "started":
                attempt["state"] = "interrupted"
                atomic_json(file, attempt)
            self.attempts.append(attempt)
        self.completed = {attempt["key"]: attempt["result"] for attempt in self.attempts
                          if attempt["state"] == "completed"}
        self.work = Counter()
        for attempt in self.attempts:
            self.charge(attempt)

    def charge(self, attempt):
        kind = attempt["kind"]
        if kind == "build":
            self.work["build_attempts"] += 1
            self.work["compile_seconds"] += (attempt["result"]["compiler"]["wall_seconds"]
                                              if attempt["state"] == "completed"
                                              else attempt["reserved_seconds"])
        elif kind == "solve":
            self.work["solver_launches"] += 1
            self.work["solver_core_hours"] += (attempt["result"]["process"]["cpu_seconds"]
                                               if attempt["state"] == "completed"
                                               else attempt["reserved_seconds"]) / 3600
            self.work[f"{attempt['phase']}_launches"] += 1
        else:
            self.work["proposal_calls"] += 1
            self.work["judge_calls"] += attempt["judge_calls"]

    def start(self, key, kind, seconds=0, **extra):
        attempt = {"key": key, "kind": kind, "reserved_seconds": seconds, "state": "started",
                   "number": len(self.attempts), **extra}
        atomic_json(self.file(attempt), attempt)
        self.attempts.append(attempt)
        self.charge(attempt)
        return attempt

    def record_proposal(self, key, result, judge_calls):
        attempt = {"key": key, "kind": "proposal", "judge_calls": judge_calls,
                   "number": len(self.attempts), "state": "completed", "result": result}
        atomic_json(self.file(attempt), attempt)
        self.attempts.append(attempt)
        self.completed[key] = result
        self.charge(attempt)

    def file(self, attempt):
        return self.path / f"{attempt['number']:08d}.json"

    def finish(self, attempt, result):
        seconds = attempt["reserved_seconds"]
        if attempt["kind"] == "build":
            self.work["compile_seconds"] += result["compiler"]["wall_seconds"] - seconds
        if attempt["kind"] == "solve":
            self.work["solver_core_hours"] += (result["process"]["cpu_seconds"] - seconds) / 3600
        attempt.update(state="completed", result=result)
        atomic_json(self.file(attempt), attempt)
        self.completed[attempt["key"]] = result
        return result


class BudgetExhausted(Exception):
    pass


class Campaign:
    def __init__(self, args, config, train, validation):
        self.args = args
        self.config = config
        self.root = args.out
        self.train = train
        self.validation = validation
        for name in ("attempts", "requests", "sources", "binaries", "frozen"):
            (self.root / name).mkdir(exist_ok=True)
        self.ledger = Ledger(self.root / "attempts")
        self.cpus = args.cpus
        self.pool = ThreadPoolExecutor(max_workers=len(self.cpus))
        self.free_cpus = queue.Queue()
        for cpu in self.cpus:
            self.free_cpus.put(cpu)
        rustc = run(["rustc", "--version", "--verbose"], 10, self.cpus[0])
        cargo = run(["cargo", "--version"], 10, self.cpus[0])
        if any(result["returncode"] != 0 for result in (rustc, cargo)):
            raise ValueError("a working Rust and Cargo toolchain is required")
        self.environment = {"engine": snapshot_engine(self.root / "engine"),
                            "harness": harness_revision(), "rustc": rustc["stdout"].strip(),
                            "cargo": cargo["stdout"].strip(), "platform": platform.platform(),
                            "cpus": list(self.cpus), "build_flags": ["--offline", "--locked", "--release"],
                            "rustflags": "", "provider_access": "offline replay mailbox"}
        self.protocol = {"profile": config, "environment": self.environment,
                         "bootstrap_sha256": sha(BOOTSTRAP),
                         "train": list(map(case_identity, train)),
                         "validation": list(map(case_identity, validation))}
        self.protocol_key = identity(self.protocol)
        protocol = self.root / "protocol.json"
        if protocol.exists() and load_json(protocol) != self.protocol:
            raise ValueError("protocol or runtime changed; use a distinct campaign output directory")
        atomic_json(protocol, self.protocol)
        self.statuses = []
        self.seen = {}
        self.start = time.monotonic()

    def limit(self, name, extra):
        if self.ledger.work[name] + extra > self.config["limits"][name] + 1e-10:
            raise BudgetExhausted(f"{name} exhausted")

    def binary(self, source_hash):
        return self.root / "binaries" / source_hash

    def source(self, source_hash):
        return self.root / "sources" / f"{source_hash}.ails"

    def compile(self, source_hash):
        key = identity({"build": source_hash, "toolchain": self.environment})
        cached = self.ledger.completed.get(key)
        if cached is not None:
            if cached["status"] == "ok" and sha(self.binary(source_hash)) != cached["binary_sha256"]:
                raise ValueError(f"cached binary hash mismatch for {source_hash}")
            return cached
        self.limit("build_attempts", 1)
        remaining = self.config["limits"]["compile_seconds"] - self.ledger.work["compile_seconds"]
        timeout = min(self.config.get("build_timeout_seconds", 120), remaining)
        if timeout <= 0:
            raise BudgetExhausted("compile_seconds exhausted")
        attempt = self.ledger.start(key, "build", timeout, candidate_sha256=source_hash)
        result = build(self.source(source_hash), self.root, source_hash, self.cpus[0], timeout)
        return self.ledger.finish(attempt, result)

    def reserve_trial(self, source_hash, binary_hash, case, seed, phase):
        trial = {"candidate_sha256": source_hash, "binary_sha256": binary_hash,
                 "engine": self.environment["engine"], "profile": self.protocol_key,
                 "case": case_identity(case), "seed": seed, "budget_mode": self.config["budget"]["mode"]}
        key = identity(trial)
        cached = self.ledger.completed.get(key)
        if cached is not None:
            return key, cached, None
        self.limit("solver_launches", 1)
        expected = 0 if self.config["budget"]["mode"] == "iterations" else case["limit"] / 1000
        timeout = expected + self.config.get("watchdog_seconds", 15)
        self.limit("solver_core_hours", timeout / 3600)
        attempt = self.ledger.start(key, "solve", timeout, phase=phase, trial=trial)
        return key, None, attempt

    def solve_on_core(self, source_hash, case, seed, timeout):
        cpu = self.free_cpus.get()
        try:
            return solve(self.binary(source_hash), case, seed, self.config["budget"], cpu, timeout)
        finally:
            self.free_cpus.put(cpu)

    def batch(self, source_hash, binary_hash, cases_and_seeds, phase):
        outcomes = []
        # Reserve one worker wave at a time and finish every submitted process before budget exit.
        for offset in range(0, len(cases_and_seeds), len(self.cpus)):
            wave = cases_and_seeds[offset:offset + len(self.cpus)]
            pending = []
            try:
                for case, seed in wave:
                    key, cached, attempt = self.reserve_trial(source_hash, binary_hash, case, seed, phase)
                    request = None if cached is not None else self.pool.submit(
                        self.solve_on_core, source_hash, case, seed, attempt["reserved_seconds"])
                    pending.append((key, cached, attempt, request))
            finally:
                for key, cached, attempt, request in pending:
                    result = cached if request is None else self.ledger.finish(attempt, request.result())
                    outcomes.append({"key": key, "status": result["status"], "score": result.get("score")})
        return outcomes

    def evaluate(self, source_hash, phase, threshold=None, slot=None):
        build_result = self.compile(source_hash)
        if build_result["status"] != "ok":
            return {"status": build_result["status"], "score": None, "trials": []}
        binary_hash = build_result["binary_sha256"]
        validation = phase == "validation"
        cases = self.validation if validation else self.train
        seeds = self.config["validation_seeds" if validation else "train_seeds"]
        minimum = self.config.get("early_probability")
        details = []
        if phase != "train" or threshold is None or minimum is None:
            pairs = [(case, seed) for case in cases for seed in seeds]
            results = self.batch(source_hash, binary_hash, pairs, phase)
        else:
            results = []
            early_rng = random.Random(self.config["sample_seed"] + slot + (1 << 64))
            for i, case in enumerate(cases):
                observed = self.batch(source_hash, binary_hash, [(case, seed) for seed in seeds], phase)
                results.extend(observed)
                if any(row["status"] != "ok" for row in observed):
                    break
                partial = statistics.fmean(row["score"] for row in observed)
                decision = early_decision(partial, threshold, minimum, early_rng.random())
                decision.update({"case_id": case["id"], "partial_score": partial,
                                 "prefix_mean": statistics.fmean(row["score"] for row in results),
                                 "worst_population_score": threshold,
                                 "seed_scores": [row["score"] for row in observed]})
                details.append(decision)
                if decision["reject"] and i + 1 < len(cases):
                    return {"status": "early_rejected", "score": None, "trials": results,
                            "early_stop": details}
        failures = Counter(row["status"] for row in results if row["status"] != "ok")
        return {"status": "rejected_trial" if failures else "ok", "failures": dict(failures),
                "score": None if failures else statistics.fmean(row["score"] for row in results),
                "trials": results, "early_stop": details}

    def save_source(self, data):
        source_hash = digest(data)
        path = self.source(source_hash)
        if not path.exists():
            atomic_write(path, data)
        elif sha(path) != source_hash:
            raise ValueError(f"cached source hash mismatch for {path.name}")
        return source_hash

    def request(self, slot, generation, operator, population):
        seed = self.config["sample_seed"] + slot
        parents = parents_for(population, operator, random.Random(seed))
        parent_context = [dict(candidate_id=row["candidate_id"], candidate_sha256=row["candidate_sha256"],
                               score=row["score"], source=self.source(row["candidate_sha256"]).read_text())
                          for row in parents]
        task = f"Design a capacitated vehicle routing ruin selector in the native AILS interface. {OPERATORS[operator]}"
        prompt = "\n".join([task, GRAMMAR, "Parent sources and checked training scores:",
                            json.dumps(parent_context, indent=2)])
        return dict(slot=slot, generation=generation, operator=operator,
                    sample_seed=seed, parents=[row["candidate_id"] for row in parents],
                    parent_context=parent_context, prompt=prompt)

    def proposal(self, request, item, threshold):
        slot = request["slot"]
        data = replay_candidate(item, request, self.args.replay.parent)
        source_hash = self.save_source(data)
        shape = source_shape(data)
        canonical_hash = identity(shape) if shape is not None else source_hash
        response = {"recorded_response": item, "request": request,
                    "candidate_sha256": source_hash, "canonical_sha256": canonical_hash}
        if self.config.get("vote3", False):
            response["vote"] = judge_decision(item.get("judges", []))
        key = f"proposal:{slot}"
        cached = self.ledger.completed.get(key)
        if cached is not None and cached != response:
            raise ValueError(f"recorded replay response changed for consumed slot {slot}")
        if cached is None:
            judge_calls = 3 if "vote" in response else 0
            self.limit("proposal_calls", 1)
            self.limit("judge_calls", judge_calls)
            self.ledger.record_proposal(key, response, judge_calls)
        row = dict(candidate_id=source_hash, candidate_sha256=source_hash, slot=slot,
                   operator=request["operator"], parents=request["parents"],
                   worst_population_score=threshold, vote=response.get("vote"))
        if canonical_hash in self.seen:
            return dict(row, status="duplicate", duplicate_of=self.seen[canonical_hash], score=None)
        self.seen[canonical_hash] = source_hash
        if response.get("vote", {}).get("reject", False):
            return dict(row, status="vote_rejected", score=None)
        return {**row, **self.evaluate(source_hash, "train", threshold, slot)}

    def summary(self, status, population, history, **details):
        data = {"status": status, "profile_sha256": self.protocol_key, "population": population,
                "history": history, "counts": dict(Counter(row["status"] for row in self.statuses)),
                "charged": dict(self.ledger.work), "limits": self.config["limits"],
                "attempt_outcomes": dict(Counter(
                    row["result"]["status"] if row["kind"] != "proposal" and row["state"] == "completed"
                    else row["state"] for row in self.ledger.attempts)),
                "workers": len(self.cpus), "wall_seconds_this_invocation": time.monotonic() - self.start,
                **details}
        atomic_json(self.root / "summary.json", data)
        print(json.dumps({key: data[key] for key in ("status", "counts", "charged", "workers")},
                         sort_keys=True), flush=True)
        return data

    def freeze(self, winner):
        source_hash = winner["candidate_sha256"]
        output = self.root / "frozen"
        source = output / "designed.ails"
        atomic_write(source, self.source(source_hash).read_bytes())
        binary = output / "ails-rust"
        atomic_write(binary, self.binary(source_hash).read_bytes())
        binary.chmod(0o755)
        metadata = {"profile_sha256": self.protocol_key, "candidate_id": winner["candidate_id"],
                    "candidate_sha256": sha(source), "binary_sha256": sha(binary),
                    "validation_score": winner["score"], "train_score": winner["train_score"],
                    "model_access": "disabled for native build and dispatch"}
        atomic_json(output / "manifest.json", metadata)
        return metadata

    def campaign(self, replay):
        history = []
        population = []
        try:
            data = BOOTSTRAP.read_bytes()
            source_hash = self.save_source(data)
            self.seen[identity(source_shape(data))] = source_hash
            bootstrap = {"candidate_id": "seed-design", "candidate_sha256": source_hash,
                         "operator": "manual_bootstrap", **self.evaluate(source_hash, "bootstrap")}
            if bootstrap["status"] != "ok":
                self.summary("bootstrap_failed", [], history, bootstrap=bootstrap)
                return 2
            population = [bootstrap]
            self.statuses = [bootstrap]
            group_size = len(OPERATORS) * self.config["slots_per_operator"]
            for generation in range(self.config["generations"]):
                operators = list(OPERATORS) * self.config["slots_per_operator"]
                requests = [self.request(generation * group_size + i, generation, operator, population)
                            for i, operator in enumerate(operators)]
                for request in requests:
                    atomic_json(self.root / "requests" / f"{request['slot']:04d}.json", request)
                missing = [request["slot"] for request in requests if request["slot"] not in replay]
                if missing or (self.args.stop_after_generation is not None
                               and generation >= self.args.stop_after_generation):
                    self.summary("awaiting_responses" if missing else "paused", population, history,
                                 bootstrap=bootstrap, next_generation=generation, missing_slots=missing)
                    return 0
                threshold = (population[-1]["score"] if len(population) == self.config["population"]
                             else None)
                candidates = [self.proposal(request, replay[request["slot"]], threshold)
                              for request in requests]
                self.statuses.extend(candidates)
                population = sorted([*population, *(row for row in candidates if row["status"] == "ok")],
                                    key=rank)[:self.config["population"]]
                history.append(dict(generation=generation, threshold=threshold, proposals=candidates,
                                    survivors=[{"candidate_id": row["candidate_id"], "score": row["score"]}
                                               for row in population]))
                print(f"generation {generation + 1} finished: "
                      f"{sum(row['status'] == 'ok' for row in candidates)}/{len(candidates)} valid proposals",
                      flush=True)
            screened = [row for row in self.statuses if row["status"] in {"vote_rejected", "early_rejected"}]
            screened.sort(key=lambda row: identity([self.config["sample_seed"], row["candidate_id"]]))
            audit = []
            for row in screened[:self.config.get("audit_sample", 0)]:
                audited = self.evaluate(row["candidate_sha256"], "audit")
                cutoff = row["worst_population_score"]
                audit.append(dict(row, audit=audited, beats_original_threshold=(
                    audited["score"] < cutoff if audited["score"] is not None and cutoff is not None else None)))
            design_survivors = (row for row in population if row["candidate_id"] != "seed-design")
            finalists = []
            for row in list(design_survivors)[:self.config["finalists"]]:
                validation = self.evaluate(row["candidate_sha256"], "validation")
                finalists.append({**row, "train_score": row["score"], **validation})
            eligible = sorted((row for row in finalists if row["status"] == "ok"), key=rank)
            if eligible:
                self.summary("complete", population, history, bootstrap=bootstrap,
                             finalists=finalists, screened_audit=audit, frozen=self.freeze(eligible[0]))
                return 0
            self.summary("no_valid_finalist", population, history, bootstrap=bootstrap,
                         finalists=finalists, screened_audit=audit)
            return 2
        except BudgetExhausted as error:
            self.summary("budget_exhausted", population, history, problem=str(error))
            return 3
        finally:
            self.pool.shutdown(wait=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", type=Path, required=True)
    parser.add_argument("--train-manifest", type=Path)
    parser.add_argument("--validation-manifest", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--replay", type=Path, help="append model responses to this JSONL mailbox")
    parser.add_argument("--workers", type=int, default=8)
    parser.add_argument("--cpus", type=lambda value: list(map(int, value.split(","))))
    parser.add_argument("--stop-after-generation", type=int)
    parser.add_argument("--plan", action="store_true", help="print scheduled requirements without solving")
    args = parser.parse_args()
    try:
        profile = parse_profile(args.profile)
        train = cases(profile, args.train_manifest, "train")
        validation = cases(profile, args.validation_manifest, "selection")
        if profile["dataset"] == "operational-rounded-euc":
            if {case["sha256"] for case in train} & {case["sha256"] for case in validation}:
                raise ValueError("operational training and selection contain identical instance bytes")
        if args.plan:
            seeds = profile["train_seeds"]
            count = len(OPERATORS) * profile["slots_per_operator"] * profile["generations"]
            duration = (None if profile["budget"]["mode"] == "iterations"
                        else len(seeds) * sum(row["limit"] for row in train) / 3_600_000)
            print(json.dumps({"proposals": count, "train_runs_per_candidate": len(train) * len(seeds),
                              "training_core_hours_per_candidate": duration,
                              "max_proposal_training_core_hours": duration * count if duration else None,
                              "train": list(map(case_identity, train)),
                              "validation": list(map(case_identity, validation))}, indent=2))
            return 0
        if args.out is None:
            parser.error("--out is required unless using --plan")
        available = sorted(os.sched_getaffinity(0))
        if args.workers < 1:
            raise ValueError("workers must be positive")
        if args.cpus is None:
            args.cpus = available[:args.workers]
        if not args.cpus or len(args.cpus) > args.workers or not set(args.cpus) <= set(available):
            raise ValueError("requested CPU assignment is incompatible with workers or process affinity")
        unique(args.cpus, "CPUs")
        args.out = args.out.resolve()
        if args.replay is not None:
            args.replay = args.replay.resolve()
        replay = load_replay(args.replay)
        args.out.mkdir(exist_ok=True, parents=True)
        with (args.out / "runner.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return Campaign(args, profile, train, validation).campaign(replay)
    except (OSError, ValueError, KeyError) as error:
        print(f"campaign: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
