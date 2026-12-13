#!/usr/bin/env python3
"""Verify a parallel-eight run ledger and independently recheck every scored route."""

import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass
from decimal import Decimal
import hashlib
import json
import math
from pathlib import Path
import random
import re
import struct
import sys

sys.path.append(str(Path(__file__).resolve().parents[1] / "operational"))
from problem import Problem  # noqa: E402


STATUSES = {"feasible", "no_plan", "proof", "fatal"}
ARMS = {"P8", "I8", "D8", "H8", "F8", "C8"}
HASH = re.compile(r"[0-9a-f]{64}")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def finite(value):
    return type(value) in (int, float) and math.isfinite(value)


def unique_object(pairs):
    values = dict(pairs)
    require(len(values) == len(pairs), "duplicate JSON key")
    return values


def json_record(data):
    return json.loads(data, object_pairs_hook=unique_object)


def records(data, path, allow_partial=False):
    rows = []
    for index, line in enumerate(data.splitlines(keepends=True), 1):
        if not line.endswith(b"\n"):
            require(allow_partial, f"{path}:{index}: incomplete record")
            break
        try:
            row = json_record(line)
            require(type(row) is dict, "expected a JSON object")
        except ValueError as error:
            raise ValueError(f"{path}:{index}: {error}") from error
        rows.append(row)
    return rows


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def local_path(root, name):
    path = Path(name)
    require(not path.is_absolute() and path.parts and ".." not in path.parts,
            f"expected a local evidence path: {name}")
    path = (root / path).resolve()
    require(path.is_relative_to(root.resolve()), f"evidence path escapes its root: {name}")
    return path


def checked_hash(path, expected):
    require(isinstance(expected, str) and HASH.fullmatch(expected), f"{path}: malformed checksum")
    require(digest(path) == expected, f"{path}: checksum mismatch")


@dataclass
class Run:
    directory: Path
    settings: dict
    manifest_path: Path
    workload: dict
    cases: dict
    blocks: dict
    all_trials: list
    complete_trials: list
    completed_blocks: set
    unfinished_attempts: list

    @property
    def missing_blocks(self):
        return set(self.blocks) - self.completed_blocks


def read_run(directory, *, manifest_path=None, allow_incomplete=False):
    directory = directory.resolve()
    settings = json_record((directory / "settings.json").read_bytes())
    require(settings["schema"] == 1, "unsupported runner settings schema")
    manifest_path = manifest_path or local_path(directory, settings["manifest_path"])
    checked_hash(manifest_path, settings["manifest_sha256"])
    manifest = json_record(manifest_path.read_bytes())
    require(manifest["schema"] == 1 and manifest["phase"] == settings["phase"],
            "manifest schema or phase differs from settings")
    cases = {case["id"]: case for case in manifest["cases"]}
    require(cases and len(cases) == len(manifest["cases"]), "missing or repeated workload cases")
    seeds = manifest["seeds"]
    require(seeds and len(set(seeds)) == len(seeds)
            and all(type(seed) is int and 0 <= seed < 2**64 for seed in seeds), "invalid manifest seeds")
    filters = settings.get("filters", {})
    chosen = set(filters.get("cases") or ())
    groups = set(filters.get("groups") or ())
    filter_seeds = filters.get("seeds") or seeds
    filter_deadlines = filters.get("deadlines_ms")
    require(chosen <= cases.keys() and groups <= {case["group"] for case in cases.values()},
            "settings contain unknown case or group filters")
    require(len(set(filter_seeds)) == len(filter_seeds)
            and all(type(seed) is int and 0 <= seed < 2**64 for seed in filter_seeds), "invalid seed filter")
    if filter_deadlines is not None:
        require(len(set(filter_deadlines)) == len(filter_deadlines)
                and all(type(ms) is int and ms > 0 for ms in filter_deadlines), "invalid deadline filter")
    expected = {}
    for case_id, case in cases.items():
        require(case["fleet"] in {"exact", "at-most"} and type(case["k"]) is int and case["k"] >= 0
                and type(case["rounding"]) is bool, f"{case_id}: invalid fleet or rounding")
        require(case["start"] in {"cold", "warm"} and (case["start"] == "warm") == bool(case["previous"]),
                f"{case_id}: previous route disagrees with start mode")
        deadlines = case["deadlines_ms"]
        require(deadlines and len(set(deadlines)) == len(deadlines)
                and all(type(ms) is int and ms > 0 for ms in deadlines), f"{case_id}: invalid deadlines")
        if (chosen and case_id not in chosen) or (groups and case["group"] not in groups):
            continue
        for ms in filter_deadlines or deadlines:
            for seed in filter_seeds:
                expected[f"{case_id}-{ms}-{seed}"] = (case_id, ms, seed)
    arms = settings["arms"]
    require(arms and len(set(arms)) == len(arms) and set(arms) <= ARMS, "invalid run arms")
    mask = settings["cpu_mask"]
    require(len(mask) == len(set(mask)) == 8 and all(type(cpu) is int and cpu >= 0 for cpu in mask)
            and settings["hardware"]["cpu_mask"] == mask, "invalid eight-CPU allocation")
    blocks = {}
    require(expected, "no scheduled blocks")
    order = random.Random(settings["order_seed"])
    for index, block in enumerate(settings["blocks"]):
        block_id = block["block_id"]
        require(block_id in expected and block_id not in blocks, f"unexpected or duplicated block {block_id}")
        block_arms = list(arms)
        order.shuffle(block_arms)
        require((block["case_id"], block["deadline_ms"], block["seed"]) == expected[block_id]
                and block["arms"] == block_arms and block["launch_rotation"] == index % 8
                and block["portfolio_rotation"] == (index % 7 if settings["rotate_portfolio"] else 0),
                f"{block_id}: block does not match manifest and recorded randomization")
        blocks[block_id] = block
    require(list(blocks) == list(expected), "settings omit or reorder scheduled blocks")

    trial_path, ledger_path = directory / "trials.jsonl", directory / "ledger.jsonl"
    if allow_incomplete:
        # Take both snapshots while the ledger is stable when inspecting a running campaign.
        for _ in range(5):
            ledger_data = ledger_path.read_bytes() if ledger_path.exists() else b""
            trial_data = trial_path.read_bytes() if trial_path.exists() else b""
            if ledger_data == (ledger_path.read_bytes() if ledger_path.exists() else b""):
                break
        else:
            raise ValueError("run ledger changed during inspection, retry the report")
    else:
        ledger_data, trial_data = ledger_path.read_bytes(), trial_path.read_bytes()
    trials = records(trial_data, trial_path, allow_incomplete)
    ledger = records(ledger_data, ledger_path, allow_incomplete)
    complete, finished, unfinished = reconcile(settings, cases, blocks, trials, ledger)
    require(allow_incomplete or len(finished) == len(blocks),
            f"incomplete campaign: {len(finished)}/{len(blocks)} blocks finished")
    return Run(directory, settings, manifest_path, manifest, cases, blocks, trials, complete, finished, unfinished)


def reconcile(settings, cases, blocks, trials, ledger):
    by_attempt = defaultdict(list)
    seen = set()
    for trial in trials:
        trial_id = trial["trial_id"]
        block = blocks[trial["block_id"]]
        attempt, arm = trial["block_attempt"], trial["arm"]
        require(type(attempt) is int and attempt >= 0 and arm in block["arms"],
                f"{trial_id}: invalid attempt or arm")
        require(trial_id not in seen and trial_id == f"{block['block_id']}-a{attempt:03d}-{arm}",
                f"unexpected or duplicated trial ID {trial_id}")
        seen.add(trial_id)
        require(trial["phase"] == settings["phase"] and trial["seed"] == block["seed"]
                and trial["deadline_ms"] == block["deadline_ms"] and trial["case"] == cases[block["case_id"]]
                and trial["case_id"] == block["case_id"] and trial["order"] == block["arms"].index(arm) + 1
                and trial["cpu_mask"] == settings["cpu_mask"], f"{trial_id}: trial settings drifted")
        require(trial["status"] in STATUSES, f"{trial_id}: unknown trial status")
        by_attempt[block["block_id"], attempt].append(trial)

    pending = None
    interrupted = []
    finished = set()
    attempts = {}
    begun = set()
    complete = []
    in_order = iter(blocks)
    expected_block = next(in_order, None)
    observed_trial_order = []
    for row in ledger:
        action = row["event"]
        if action == "resume":
            declared = [(r["block_id"], r["block_attempt"]) for r in row["previous_interrupted"]]
            # A resume can describe earlier interruptions along with the latest open attempt.
            require(len(set(declared)) == len(declared) and set(declared) <= (set(interrupted) | {pending})
                    and (pending is None or pending in declared), "resume ledger omits or invents an interrupted attempt")
            if pending is not None:
                interrupted.append(pending)
                pending = None
            continue
        block_id, attempt = key = row["block_id"], row["block_attempt"]
        require(block_id == expected_block and block_id not in finished, f"{block_id}: unexpected block order")
        block = blocks[block_id]
        require(row["arms"] == block["arms"], f"{block_id}: ledger arm order differs from settings")
        group = by_attempt[key]
        trial_ids = [trial["trial_id"] for trial in group]
        if action == "block_begin":
            require(pending is None and key not in begun, f"{block_id}: overlapping block attempts")
            require(type(attempt) is int and attempt == attempts.get(block_id, 1),
                    f"{block_id}: nonsequential block attempts")
            require([trial["arm"] for trial in group] == block["arms"][:len(group)],
                    f"{block_id}: unexpected trial execution order")
            if row.get("trial_ids"):
                scheduled = [f"{block_id}-a{attempt:03d}-{arm}" for arm in block["arms"]]
                require(row["trial_ids"] == scheduled, f"{block_id}: wrong planned trial IDs")
            attempts[block_id] = attempt + 1
            begun.add(key)
            pending = key
            observed_trial_order.extend(trial_ids)
        elif action == "block_end":
            require(pending == key and row["trial_ids"] == trial_ids and len(trial_ids) == len(block["arms"]),
                    f"{block_id}: completed block has missing trials or mismatched IDs")
            finished.add(block_id)
            complete.extend(group)
            pending = None
            expected_block = next(in_order, None)
        else:
            raise ValueError(f"unrecognized ledger operation {action!r}")
    if pending is not None:
        interrupted.append(pending)
    require({key for key, group in by_attempt.items() if group} <= begun, "trial lacks a ledger attempt")
    require(observed_trial_order == [row["trial_id"] for row in trials], "trial rows are out of ledger order")
    return complete, finished, interrupted


class CoordinateMatrix:
    """Calculate only the arcs used by audited routes."""

    def __init__(self, points, rounded, polar):
        self.points = points
        self.rounded = rounded
        self.polar = polar

    def __getitem__(self, i):
        return CoordinateRow(self, i)

    def distance(self, i, j):
        if i == j:
            return 0
        x1, y1 = self.points[min(i, j)]
        x2, y2 = self.points[max(i, j)]
        if self.polar:
            lat1, lat2, longitude = map(math.radians, (x1, x2, y2 - y1))
            cosine = math.cos(lat1) * math.cos(lat2) * math.cos(longitude) + math.sin(lat1) * math.sin(lat2)
            return math.floor(math.acos(max(-1, min(1, cosine))) * 6_378_100 + 0.5)
        dx, dy = x1 - x2, y1 - y2
        distance = math.sqrt(dx * dx + dy * dy)
        if self.rounded:
            return math.floor(distance + 0.5)
        # The reference stores each unrounded Euclidean arc as binary32.
        return struct.unpack("f", struct.pack("f", distance))[0]


@dataclass
class CoordinateRow:
    matrix: CoordinateMatrix
    index: int

    def __getitem__(self, column):
        return self.matrix.distance(self.index, column)


def load_problem(path, case):
    headers, sections = {}, {}
    section = None
    for raw in path.read_bytes().splitlines():
        line = raw.strip()
        if line.split(b":", 1)[0].strip() == b"COMMENT":
            continue
        line = line.decode()
        if not line or line == "EOF":
            continue
        if line.endswith("_SECTION"):
            require(line not in sections, f"{path}: duplicate section {line}")
            section = sections.setdefault(line, [])
        elif section is not None:
            section.append(line.split())
        else:
            key, separator, value = line.partition(":")
            if separator:
                headers[key.strip()] = value.strip()
    demands = {int(node): int(demand) for node, demand in sections["DEMAND_SECTION"]}
    depot, end = [int(token) for row in sections["DEPOT_SECTION"] for token in row]
    require(end == -1 and demands.get(depot) == 0
            and len(demands) == int(headers["DIMENSION"]) == len(sections["DEMAND_SECTION"])
            and all(node > 0 and demand >= 0 for node, demand in demands.items()), f"{path}: invalid demands or depot")
    ids = (depot, *sorted(demands.keys() - {depot}))
    kind = headers["EDGE_WEIGHT_TYPE"]
    if kind in {"EUC_2D", "COORD_POLAR"}:
        points = {int(node): (float(x), float(y)) for node, x, y in sections["NODE_COORD_SECTION"]}
        require(points.keys() == demands.keys() and len(points) == len(sections["NODE_COORD_SECTION"])
                and all(math.isfinite(value) for point in points.values() for value in point), f"{path}: invalid coordinates")
        rounded = case["rounding"] or kind == "COORD_POLAR"
        matrix = CoordinateMatrix(tuple(points[node] for node in ids), rounded, kind == "COORD_POLAR")
    else:
        require(kind == "EXPLICIT", f"{path}: unsupported metric {kind}")
        tokens = [token for row in sections["EDGE_WEIGHT_SECTION"] for token in row]
        try:
            # Decimal-form integers are accepted by the native explicit parser.
            values = [Decimal(token) for token in tokens]
            rounded = all(value.is_finite() and 0 <= value < 2**64 and value == value.to_integral_value()
                          for value in values)
            values = [int(value) if rounded else float(value) for value in values]
        except ArithmeticError as error:
            raise ValueError(f"{path}: invalid explicit weights") from error
        require(all(finite(value) and value >= 0 for value in values), f"{path}: invalid explicit weights")
        n = len(ids)
        kind = headers["EDGE_WEIGHT_FORMAT"]
        if kind == "FULL_MATRIX":
            require(len(values) == n * n, f"{path}: invalid full matrix length")
            data = [values[start:start + n] for start in range(0, len(values), n)]
        else:
            require(kind == "LOWER_ROW" and len(values) == n * (n - 1) // 2, f"{path}: invalid matrix format or length")
            data = [[0] * n for _ in range(n)]
            weights = iter(values)
            for i in range(n):
                for j in range(i):
                    data[i][j] = data[j][i] = next(weights)
        order = {node: i for i, node in enumerate(sorted(ids))}
        matrix = [[data[order[a]][order[b]] for b in ids] for a in ids]
    capacity = int(headers["CAPACITY"])
    require(capacity > 0, f"{path}: invalid capacity")
    return Problem(ids, matrix, tuple(demands[node] for node in ids), capacity, case["k"], case["fleet"] == "exact"), rounded


def match_cost(expected, claim, integer):
    if not finite(claim) or claim < 0:
        return False
    if integer:
        return type(claim) is int and expected == claim
    return abs(expected - claim) <= max(1e-6, 1e-9 * max(expected, claim))


def check_routes(data, problem, integer):
    lines = data.decode().splitlines()
    require(len(lines) >= 2 and lines[0] == "AILS-ROUTES 1 external-ids", "invalid route header")
    routes = []
    for i, line in enumerate(lines[1:-1], 1):
        fields = line.split()
        require(len(fields) >= 3 and fields[:2] == ["route", str(i)], "invalid route row or vehicle index")
        routes.append(list(map(int, fields[2:])))
    claim = lines[-1].split()
    require(len(claim) == 2 and claim[0] == "cost", "invalid cost row")
    reported = int(claim[1]) if integer else float(claim[1])
    expected = problem.check(problem.internal(routes))
    require(match_cost(expected, reported, integer), f"route cost {reported} differs from independently checked {expected}")
    return expected, reported, len(routes)


def direct_proof(problem):
    customers = len(problem.ids) - 1
    limit = problem.vehicles
    if limit == 0 and customers:
        return f"NoVehicles {{ customers: {customers} }}"
    if problem.exact and customers < limit:
        return f"NotEnoughCustomers {{ customers: {customers}, required_routes: {limit} }}"
    for node, demand in zip(problem.ids[1:], problem.demands[1:]):
        if demand > problem.capacity:
            return f"CustomerDemand {{ customer: {node}, demand: {demand}, capacity: {problem.capacity} }}"
    demand = sum(problem.demands)
    capacity = problem.capacity * limit
    if demand > capacity:
        return f"TotalDemand {{ demand: {demand}, fleet_capacity: {capacity} }}"
    return None


def stream_matches(path, events):
    """Find each checked record in the complete records written by its solver."""
    remaining = {row["route_sha256"]: row for row in events}
    header = None
    route = []
    with path.open("rb") as stream:
        for line in stream:
            if not line.endswith(b"\n"):
                break
            if line.startswith(b"incumbent "):
                header = dict(word.split("=", 1) for word in line.decode("ascii").split()[1:] if "=" in word)
                route.clear()
            elif header is not None:
                route.append(line)
                if line.startswith(b"cost "):
                    key = hashlib.sha256(b"".join(route)).hexdigest()
                    if key in remaining:
                        event = remaining.pop(key)
                        require(event["solver_event"] == header, f"{path}: checked event differs from source stream")
                        if not remaining:
                            return
                    header = None
    require(not remaining, f"{path}: missing complete records for {len(remaining)} checker entries")


def validate_seed_schedule(trial, block):
    # Verify deterministic SplitMix64 and the disjoint five-state reservations.
    mask64, mask48 = (1 << 64) - 1, (1 << 48) - 1
    step = 0x9E3779B97F4A7C15
    seeds = trial["worker_seeds"]
    require(len(seeds) == 8 and all(type(seed) is int and 0 <= seed <= mask64 for seed in seeds)
            and seeds[0] == trial["seed"], "invalid worker seeds")
    reserved = {(seeds[0] + offset) & mask48 for offset in range(5)}
    for i, recorded in enumerate(seeds[1:], 1):
        state = (seeds[0] + i * step) & mask64
        while True:
            value = ((state ^ (state >> 30)) * 0xBF58476D1CE4E5B9) & mask64
            value = ((value ^ (value >> 27)) * 0x94D049BB133111EB) & mask64
            value ^= value >> 31
            states = {(value + offset) & mask48 for offset in range(5)}
            if states.isdisjoint(reserved):
                require(recorded == value, f"worker {i} seed differs from SplitMix64 v1")
                reserved.update(states)
                break
            state = (state + 8 * step) & mask64
    rotation = block["launch_rotation"]
    launch = [(rotation + i) % 8 for i in range(8)] if trial["arm"] == "P8" else [0]
    require(trial["launch_order"] == launch, "worker launch order differs from its block rotation")


def check_trial(run, trial, problem, integer, used_files):
    status = trial["status"]
    deadline = trial["deadline_ms"]
    case = trial["case"]
    require(trial["model"] == str(Path("workload") / case["instance"])
            and trial["previous"] == (str(Path("workload") / case["previous"]) if case["previous"] else None),
            "trial model or previous route differs from manifest")
    validate_seed_schedule(trial, run.blocks[trial["block_id"]])
    elapsed = trial["elapsed_ms"]
    require(finite(elapsed) and elapsed >= 0 and trial["shutdown_overrun_ms"] == max(0, elapsed - deadline),
            "invalid elapsed time or shutdown overrun")
    checker_hash = run.settings["checker_sha256"]
    check_path = local_path(run.directory, trial["check_log_path"])
    checks = records(check_path.read_bytes(), check_path)
    successful = []
    prior_end = 0
    attempted = defaultdict(list)
    prior_cost = math.inf
    for event in checks:
        path = local_path(run.directory, event["route_path"])
        require(path not in used_files, f"{path}: route snapshot reused")
        used_files.add(path)
        data = path.read_bytes()
        require(hashlib.sha256(data).hexdigest() == event["route_sha256"], f"{path}: route checksum mismatch")
        visible, began, ended = (event[k] for k in ("visible_ms", "check_started_ms", "check_finished_ms"))
        decision = event.get("check_decided_ms", event["verified_ms"] if event["verified_ms"] is not None else ended)
        require(all(finite(value) for value in (visible, began, ended, decision))
                and 0 <= visible <= began <= ended <= decision <= elapsed and prior_end <= began and visible < deadline,
                f"{path}: invalid observer timestamps")
        prior_end = decision
        attempted[event["stream_worker"]].append(event)
        require(event["checker_sha256"] == checker_hash, f"{path}: checker binary drifted")
        kind = event["status"]
        require(kind in {"verified", "late", "invalid"}, f"{path}: unknown check status {kind}")
        parent_killed_checker = event.get("checker_parent_killed", False)
        require(type(parent_killed_checker) is bool
                and (not parent_killed_checker or kind == "late" and event["returncode"] == -9),
                f"{path}: inconsistent checker kill metadata")
        if kind == "invalid":
            require(status == "fatal", f"{path}: checker failure did not invalidate the trial")
        if kind == "late":
            require(decision >= deadline, f"{path}: on-time check labeled late")
        if kind != "verified":
            require(event["verified_ms"] is None, f"{path}: unverified route has a verification timestamp")
            continue
        verified = event["verified_ms"]
        require(finite(verified) and ended <= verified <= decision and verified < deadline,
                f"{path}: accepted late route")
        require(event["returncode"] == 0 and not event["stderr"].strip(), f"{path}: unsuccessful checker accepted")
        cost, claim, vehicles = check_routes(data, problem, integer)
        require(match_cost(cost, event["cost"], integer) and event["claimed_cost"] == claim
                and event["vehicles"] == vehicles, f"{path}: checked metrics differ from route bytes")
        output = re.fullmatch(r"verified cost=(\S+) vehicles=(\d+)", event["stdout"].strip())
        require(output is not None and int(output[2]) == vehicles
                and (int(output[1]) if integer else float(output[1])) == event["cost"],
                f"{path}: checker output differs from recorded metrics")
        require(event["cost"] < prior_cost, f"{path}: scored route did not improve on the previous record")
        prior_cost = event["cost"]
        successful.append(event)
    metrics = trial["checker"]
    require(metrics["checks"] == len(checks) and metrics["verified_checks"] == len(successful)
            and metrics["pending_peak"] in {0, 1}, "checker counts or pending queue differ from observer log")
    sample = trial["resource"]
    require(0 <= sample["max_solver_threads"] <= 8 and 0 <= sample["threads_with_cpu_ticks"] <= 8
            and 0 <= sample["affinity_verified_threads"] <= 8
            and 0 <= sample["affinity_verified_checker_threads"] <= len(checks),
            "resource evidence violates the eight-thread or checker limit")
    workers = trial["workers"]
    proof = direct_proof(problem)
    timely_proofs = 0
    parent_killed = 0
    fatal_worker = False
    stream_workers = set()
    require(len(workers) == (8 if trial["arm"] == "P8" else 1), "missing solver worker records")
    for worker in workers:
        stream_worker = worker["stream_worker"]
        require(type(stream_worker) is int and stream_worker not in stream_workers
                and 0 <= stream_worker < (8 if trial["arm"] == "P8" else 1), "invalid stream worker index")
        stream_workers.add(stream_worker)
        require(worker["seed"] == trial["worker_seeds"][stream_worker], "worker seed differs from the trial schedule")
        exit_code = worker["exit_code"]
        killed = worker["parent_killed"]
        observed = worker["observed_exit_ms"]
        started = worker["launch_ms"]
        if exit_code is None:
            require(observed is None and started is None and not killed and stream_worker not in attempted
                    and (worker["budget_ms"] is None or status == "fatal"), "unreaped or unlaunched worker has results")
            continue
        require(finite(observed) and finite(started) and 0 <= started <= observed <= elapsed, "invalid worker exit time")
        require(type(killed) is bool and type(exit_code) is int, "invalid worker exit metadata")
        if killed:
            require(exit_code < 0, "parent kill recorded with a normal worker exit")
            parent_killed += 1
        if exit_code not in {0, 3, 4} and not killed:
            fatal_worker = True
        for name in ("stdout_path", "stderr_path"):
            require(local_path(run.directory, worker[name]).is_file(), f"missing worker {name}")
        stderr = local_path(run.directory, worker["stderr_path"]).read_text(errors="replace")
        proof_lines = [line.removeprefix("proof=") for line in stderr.splitlines() if line.startswith("proof=")]
        require(proof_lines == ([worker["proof"]] if worker["proof"] else []), "worker proof contradicts stderr")
        if exit_code == 4:
            require(proof is not None and worker["proof"] == proof, "invalid infeasibility proof")
            timely_proofs += observed < deadline
        else:
            require(not proof_lines or killed, "worker emitted proof with an unexpected exit code")
        if attempted[stream_worker]:
            stream_matches(local_path(run.directory, worker["stream_path"]), attempted[stream_worker])
            require(started <= min(event["visible_ms"] for event in attempted[stream_worker]),
                    "route visible before its solver process started")
    for event in checks:
        require(event["stream_worker"] in stream_workers, "checked route references an unknown worker")
        source = event["source_worker"]
        header = event["solver_event"]
        require(type(source) is int and 0 <= source < 8
                and source == int(header.get("worker_id", header.get("worker", event["stream_worker"]))),
                "checked route references an invalid source worker")
    require(trial["parent_killed"] is bool(parent_killed) and trial["parent_killed_processes"] == parent_killed,
            "parent kill count differs from worker exits")
    require(not fatal_worker or status == "fatal", "solver error did not invalidate the trial")
    require(status != "fatal" or trial["reason"], "fatal trial lacks a reason")
    expected_status = "feasible" if successful else "proof" if timely_proofs else "no_plan"
    require(status == "fatal" or status == expected_status, f"{status} outcome contradicts observer ({expected_status})")
    require(trial["proof"] == (proof if status == "proof" else None), "trial proof differs from independently verified proof")
    require(trial["verified"] == (successful if status != "fatal" else []), "scored events differ from check log")
    if status == "feasible":
        best = min(successful, key=lambda event: event["cost"])
        require(trial["best_cost"] == best["cost"] and trial["best_route_path"] == best["route_path"]
                and trial["best_route_sha256"] == best["route_sha256"]
                and trial["best_verified_ms"] == best["verified_ms"]
                and trial["first_verified_ms"] == successful[0]["verified_ms"],
                "trial winner or first verification differs from check log")
    else:
        require(all(trial[key] is None for key in
                    ("best_cost", "best_route_path", "best_route_sha256", "best_verified_ms", "first_verified_ms")),
                "unsuccessful trial has a scored outcome")
    return len(successful), len(trial["verified"])


def audit(run, *, reference=None, candidate=None, checker=None):
    for name, override in (("reference", reference), ("candidate", candidate), ("checker", checker)):
        filename = run.settings[f"{name}_path"]
        value = run.settings[f"{name}_sha256"]
        if name == "candidate" and not (set(run.settings["arms"]) - {"P8"}) and filename is None:
            require(value is None, "unexpected candidate checksum")
            continue
        require(filename is not None, f"missing {name} binary path")
        checked_hash(override or (run.directory / filename), value)
    sources = run.settings["source_files"]
    encoded_sources = json.dumps(sources, ensure_ascii=False, sort_keys=True, allow_nan=False).encode()
    require(sources and all(HASH.fullmatch(value) for value in sources.values())
            and hashlib.sha256(encoded_sources).hexdigest() == run.settings["source_sha256"],
            "recorded source hashes do not match their identity")
    models, hashes = {}, {}
    for key, case in run.cases.items():
        root = run.manifest_path.parent
        instance = local_path(root, case["instance"])
        for kind in ("instance", "previous"):
            path, expected = case[kind], case[f"{kind}_sha256"]
            if path is None:
                require(expected is None, f"{key}: unexpected {kind} checksum")
                continue
            path = local_path(root, path)
            if path not in hashes:
                hashes[path] = digest(path)
            require(hashes[path] == expected, f"{path}: workload checksum mismatch")
        model_key = instance, case["fleet"], case["k"], case["rounding"]
        if model_key not in models:
            models[model_key] = load_problem(instance, case)
        models[key] = models[model_key]
    paths = set()
    rechecked = scored = 0
    for trial in run.all_trials:
        try:
            checked, counted = check_trial(run, trial, *models[trial["case"]["id"]], paths)
            rechecked += checked
            scored += counted
        except (KeyError, TypeError, ValueError, OSError) as error:
            raise ValueError(f"{trial['trial_id']}: {error}") from error
    counts = Counter(trial["status"] for trial in run.complete_trials)
    fatal = [trial["trial_id"] for trial in run.all_trials if trial["status"] == "fatal"]
    return dict(blocks=len(run.completed_blocks), missing_blocks=len(run.missing_blocks),
                trials=len(run.all_trials), rechecked_routes=rechecked, scored_routes=scored,
                statuses=dict(sorted(counts.items())), fatal_trial_ids=fatal)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--allow-incomplete", action="store_true")
    for key in ("manifest", "reference", "candidate", "checker"):
        parser.add_argument(f"--{key}", type=Path, help=f"relocated {key} file with the original hash")
    args = parser.parse_args()
    try:
        run = read_run(args.run, manifest_path=args.manifest, allow_incomplete=args.allow_incomplete)
        result = audit(run, reference=args.reference, candidate=args.candidate, checker=args.checker)
    except (KeyError, OSError, TypeError, ValueError) as error:
        parser.exit(1, f"audit failed: {error}\n")
    print(json.dumps(result, sort_keys=True))
    return 1 if result["fatal_trial_ids"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
