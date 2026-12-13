#!/usr/bin/env python3
"""Run sequential, paired eight-thread dispatch trials under a parent deadline."""

import argparse
from dataclasses import dataclass
from datetime import date, datetime
import fcntl
import hashlib
import itertools
import json
import math
import os
from pathlib import Path
import random
import re
import shutil
import signal
import subprocess
import sys
import time

from resources import (ResourceSampler, cpu_list, hardware, pin, throttle_delta,
                       throttling, verify_affinity)


PROJECT = Path(__file__).resolve().parents[2]
REFERENCE_COMMIT = "be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92"
ARMS = {"P8": None, "I8": "independent", "D8": "diverse", "H8": "portfolio",
        "F8": "portfolio-alternate", "C8": "cooperative"}
THREAD_LIMITS = {key: "1" for key in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS",
                 "NUMEXPR_NUM_THREADS", "BLIS_NUM_THREADS", "VECLIB_MAXIMUM_THREADS")}
ENV = dict(os.environ, **THREAD_LIMITS)
CASE_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]*\Z")
ORDER_SEED = 702403
RESERVE_MS = 4
POLL_SECONDS = 0.001
READ_BYTES = 256 * 1024
UINT64 = (1 << 64) - 1
LOW48 = (1 << 48) - 1
GAMMA = 0x9E3779B97F4A7C15
INTERRUPTED = False


def digest(path):
    with Path(path).open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def json_text(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, allow_nan=False)


def atomic_json(path, value):
    temp = path.with_suffix(".tmp")
    with temp.open("w", encoding="utf-8") as handle:
        handle.write(json_text(value) + "\n")
        handle.flush()
        os.fsync(handle.fileno())
    temp.replace(path)


def append_record(path, value):
    with path.open("a", encoding="utf-8") as handle:
        handle.write(json_text(value) + "\n")
        handle.flush()
        os.fsync(handle.fileno())


def journal(path, recover=False):
    if not path.exists():
        return []
    text = path.read_bytes()
    committed, sep, tail = text.rpartition(b"\n")
    if tail:
        if not recover:
            raise ValueError(f"incomplete journal record: {path}")
        saved = path.with_suffix(f".{time.time_ns()}.partial")
        saved.write_bytes(tail)
        with path.open("r+b") as handle:
            handle.truncate(len(committed) + len(sep))
            os.fsync(handle.fileno())
    return [json.loads(line) for line in committed.splitlines()]


def worker_seeds(master):
    seeds = [master]
    occupied = {(master + offset) & LOW48 for offset in range(5)}
    for worker in range(1, 8):
        state = (master + worker * GAMMA) & UINT64
        while True:
            value = ((state ^ (state >> 30)) * 0xBF58476D1CE4E5B9) & UINT64
            value = ((value ^ (value >> 27)) * 0x94D049BB133111EB) & UINT64
            value ^= value >> 31
            offsets = {(value + offset) & LOW48 for offset in range(5)}
            if offsets.isdisjoint(occupied):
                seeds.append(value)
                occupied.update(offsets)
                break
            state = (state + 8 * GAMMA) & UINT64
    return seeds


def child_path(root, supplied):
    relative = Path(supplied)
    if relative.is_absolute() or not relative.parts or ".." in relative.parts:
        raise ValueError(f"workload path must stay in its manifest directory: {supplied}")
    target = root / relative
    if not target.resolve().is_relative_to(root.resolve()):
        raise ValueError(f"workload path escapes through a symlink: {supplied}")
    return target


def integer(value, lo=0, hi=UINT64):
    if type(value) is not int or not lo <= value <= hi:
        raise ValueError(f"expected integer in [{lo}, {hi}], got {value!r}")
    return value


def unique_ints(values, lo=0):
    if not isinstance(values, list) or not values:
        raise ValueError("expected a nonempty list of integers")
    typed = [integer(value, lo) for value in values]
    if len(set(typed)) != len(typed):
        raise ValueError(f"duplicate values in {typed}")
    return typed


def record_input(root, files, name, checksum):
    absolute = child_path(root, name)
    if name not in files:
        files[name] = digest(absolute)
    if files[name] != checksum:
        raise ValueError(f"workload checksum mismatch: {absolute}")


def instant(text):
    timestamp = datetime.fromisoformat(text)
    if timestamp.utcoffset() is None:
        raise ValueError(f"workload time requires a UTC offset: {text}")
    return timestamp


def load_workload(path):
    manifest = json.loads(path.read_text())
    if manifest["schema"] != 1 or not CASE_ID.fullmatch(manifest["phase"]):
        raise ValueError(f"unsupported workload manifest: {path}")
    unique_ints(manifest["seeds"])
    files = {}
    history = {}
    for source in manifest.get("history", []):
        source_id = source["case_id"]
        if not CASE_ID.fullmatch(source_id) or source_id in history:
            raise ValueError(f"invalid or duplicate historical case ID: {source_id}")
        history[source_id] = source
        record_input(path.parent, files, source["instance"], source["instance_sha256"])
        record_input(path.parent, files, source["routes"], source["sha256"])
    ids = set()
    for case in manifest["cases"]:
        case_id = case["id"]
        if not CASE_ID.fullmatch(case_id) or case_id in ids:
            raise ValueError(f"invalid or duplicate case ID: {case_id}")
        ids.add(case_id)
        unique_ints(case["deadlines_ms"], 1)
        integer(case["k"])
        if case["fleet"] not in ("exact", "at-most") or type(case["rounding"]) is not bool:
            raise ValueError(f"invalid fleet or rounding policy for {case_id}")
        if case["start"] not in ("warm", "cold") or (case["start"] == "warm") != bool(case["previous"]):
            raise ValueError(f"inconsistent start and previous route for {case_id}")
        if "dispatch_cutoff" in case:
            cutoff = instant(case["dispatch_cutoff"])
            if instant(case["input_as_of"]) > cutoff:
                raise ValueError(f"input arrives after dispatch cutoff: {case_id}")
        if case["start"] == "warm" and history:
            source = history[case["previous_case_id"]]
            if (source["routes"] != case["previous"] or source["sha256"] != case["previous_sha256"]
                    or source["series"] != case["series"]
                    or date.fromisoformat(source["date"]) >= date.fromisoformat(case["date"])
                    or instant(source["available_at"]) != instant(case["previous_available_at"])
                    or instant(source["available_at"]) > instant(case["dispatch_cutoff"])):
                raise ValueError(f"previous-day provenance mismatch: {case_id}")
        for field in ("instance", "previous", "witness"):
            if field == "witness" and not case.get(field):
                continue
            relative, recorded = case[field], case[f"{field}_sha256"]
            if field == "previous" and relative is None and recorded is None:
                continue
            record_input(path.parent, files, relative, recorded)
    return manifest, files


def archive_workload(source_manifest, files, output, resume):
    target = output / "workload"
    target.mkdir(parents=True, exist_ok=True)
    names = {**files, "manifest.json": digest(source_manifest)}
    for name, expected in names.items():
        check_interrupted()
        src = source_manifest if name == "manifest.json" else child_path(source_manifest.parent, name)
        dst = child_path(target, name)
        if resume:
            if not dst.is_file() or digest(dst) != expected:
                raise ValueError(f"missing or altered archived workload file: {dst}")
        else:
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, dst)
            if digest(dst) != expected:
                raise ValueError(f"workload changed while copying: {src}")


def validate_history(manifest, output, checker):
    used = {case["previous"] for case in manifest["cases"] if case["previous"]}
    for source in manifest.get("history", []):
        check_interrupted()
        if source["routes"] not in used:
            continue
        command = [checker, "check", str(output / "workload" / source["instance"]),
                   str(output / "workload" / source["routes"]), *fleet_flags(source)]
        result = subprocess.run(command, capture_output=True, text=True, timeout=30, env=ENV)
        if result.returncode != 0:
            raise ValueError(f"historical plan does not check for {source['case_id']}: {result.stderr.strip()}")


def schedule(manifest, arms, cases, groups, seeds, deadlines, order_seed, rotate):
    chosen = set(cases or [])
    missing = chosen - {case["id"] for case in manifest["cases"]}
    if missing:
        raise ValueError(f"unknown cases: {', '.join(sorted(missing))}")
    missing_groups = set(groups or []) - {case["group"] for case in manifest["cases"]}
    if missing_groups:
        raise ValueError(f"unknown groups: {', '.join(sorted(missing_groups))}")
    order = random.Random(order_seed)
    blocks = []
    for case in manifest["cases"]:
        if (chosen and case["id"] not in chosen) or (groups and case["group"] not in groups):
            continue
        for deadline, seed in itertools.product(deadlines or case["deadlines_ms"], seeds or manifest["seeds"]):
            shuffled = list(arms)
            order.shuffle(shuffled)
            block_id = f"{case['id']}-{deadline}-{seed}"
            blocks.append({"block_id": block_id, "case_id": case["id"], "deadline_ms": deadline,
                           "seed": seed, "arms": shuffled, "launch_rotation": len(blocks) % 8,
                           "portfolio_rotation": len(blocks) % 7 if rotate else 0})
    if not blocks:
        raise ValueError("selection contains no trial blocks")
    return blocks


def trial_id(block, attempt, arm):
    return f"{block['block_id']}-a{attempt:03d}-{arm}"


def source_identity():
    paths = [PROJECT / name for name in ("Cargo.toml", "Cargo.lock", "build.rs")]
    for directory in ("src", "candidates", ".cargo"):
        paths.extend(path for path in (PROJECT / directory).rglob("*") if path.is_file())
    paths.extend(Path(__file__).with_name(name) for name in ("run.py", "resources.py"))
    entries = {str(path.relative_to(PROJECT)): digest(path) for path in sorted(set(paths))}
    return hashlib.sha256(json_text(entries).encode()).hexdigest(), entries


def compiler(command):
    try:
        proc = subprocess.run(command, encoding="utf-8", capture_output=True, check=True, timeout=30)
    except (OSError, subprocess.SubprocessError):
        return None
    return proc.stdout.strip()


def binary_path(value):
    path = value.resolve(strict=True)
    if not path.is_file() or not os.access(path, os.X_OK):
        raise ValueError(f"binary is not executable: {path}")
    return path


def settings(args, manifest, metadata):
    reference = binary_path(args.reference)
    checker = binary_path(args.checker) if args.checker else reference
    candidate = binary_path(args.candidate) if any(arm != "P8" for arm in args.arm) else None
    source_hash, entries = source_identity()
    info = json.loads(args.build_info.read_text()) if args.build_info else None
    blocks = schedule(manifest, args.arm, args.case, args.group, args.seed, args.deadline_ms,
                      args.order_seed, args.rotate_portfolio)
    return {"schema": 1, "manifest_path": "workload/manifest.json",
            "manifest_sha256": digest(args.manifest), "phase": manifest["phase"],
            "reference_commit": REFERENCE_COMMIT, "reference_path": str(reference), "reference_sha256": digest(reference),
            "candidate_path": str(candidate) if candidate else None, "candidate_sha256": digest(candidate) if candidate else None,
            "checker_path": str(checker), "checker_sha256": digest(checker),
            "source_sha256": source_hash, "source_files": entries, "build_info": info,
            "toolchain": {"rustc": compiler(["rustc", "-vV"]), "cargo": compiler(["cargo", "-V"]),
                          "python": sys.version, "build_environment": {key: os.environ[key] for key in
                              ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_PROFILE_RELEASE_LTO",
                               "CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "RUSTC", "CARGO_BUILD_TARGET")
                              if key in os.environ}},
            "hardware": metadata, "cpu_mask": metadata["cpu_mask"], "thread_limits": THREAD_LIMITS,
            "launch_reserve_ms": RESERVE_MS, "poll_ms": POLL_SECONDS * 1000, "seed_schedule_version": 1,
            "restarts": args.restarts, "profile": args.profile, "order_seed": args.order_seed,
            "rotate_portfolio": args.rotate_portfolio, "cooperation_base": args.cooperation_base,
            "filters": {"cases": args.case, "groups": args.group, "seeds": args.seed, "deadlines_ms": args.deadline_ms},
            "arms": args.arm, "blocks": blocks}


def read_ledger(output, frozen):
    begins, ends, last = {}, {}, {}
    expected = {row["block_id"]: row for row in frozen["blocks"]}
    records = journal(output / "trials.jsonl", recover=True)
    done = {row["trial_id"]: row for row in records}
    if len(done) != len(records):
        raise ValueError("duplicate trial IDs in the results journal")
    registered = set()
    for entry in journal(output / "ledger.jsonl", recover=True):
        if entry["event"] == "resume":
            continue
        block, attempt = entry["block_id"], entry["block_attempt"]
        key = block, attempt
        if block not in expected:
            raise ValueError(f"unknown scheduled block in ledger: {block}")
        arms = expected[block]["arms"]
        ids = [trial_id(expected[block], attempt, arm) for arm in arms]
        if entry["arms"] != arms or entry["trial_ids"] != ids:
            raise ValueError(f"ledger schedule mismatch: {key}")
        if entry["event"] == "block_begin":
            if key in begins or block in ends or attempt != last.get(block, 0) + 1:
                raise ValueError(f"invalid block begin: {key}")
            begins[key] = entry
            last[block] = attempt
            registered.update(ids)
        elif entry["event"] == "block_end":
            if key not in begins or block in ends or last[block] != attempt or any(item not in done for item in ids):
                raise ValueError(f"invalid block completion: {key}")
            ends[block] = entry
        else:
            raise ValueError(f"unknown ledger entry: {entry['event']}")
    if done.keys() - registered:
        raise ValueError("results contain unregistered trials")
    interrupted = [{"block_id": key, "block_attempt": attempt} for key, attempt in last.items() if key not in ends]
    return ends, last, interrupted


def fleet_flags(case):
    result = ["--exact-routes" if case["fleet"] == "exact" else "--max-routes", str(case["k"])]
    if not case["rounding"]:
        result.append("--unrounded")
    return result


def parse_fields(text):
    return dict(word.split("=", 1) for word in text.split() if "=" in word)


def parse_cost(text):
    cost = int(text) if re.fullmatch(r"[0-9]+", text) else float(text)
    if cost < 0 or isinstance(cost, float) and not math.isfinite(cost):
        raise ValueError(f"invalid objective: {text}")
    return cost


class IncumbentReader:
    def __init__(self, path):
        self.path = path
        self.handle = None
        self.buffer = b""
        self.event = None
        self.lines = []
        self.more = False

    def read(self):
        if self.handle is None:
            try:
                self.handle = self.path.open("rb", buffering=0)
            except FileNotFoundError:
                return
        chunk = self.handle.read(READ_BYTES)
        self.more = len(chunk) == READ_BYTES
        lines = (self.buffer + chunk).split(b"\n")
        self.buffer = lines.pop()
        for line in lines:
            if line.startswith(b"incumbent "):
                self.event = parse_fields(line.decode("ascii"))
                self.lines.clear()
            elif self.event is not None:
                self.lines.append(line)
                if line.startswith(b"cost "):
                    raw = b"\n".join(self.lines) + b"\n"
                    if self.lines[0] != b"AILS-ROUTES 1 external-ids":
                        raise ValueError(f"invalid incumbent route header: {self.path}")
                    claim = parse_cost(line[5:].decode("ascii"))
                    event = self.event
                    self.event = None
                    self.lines.clear()
                    yield raw, claim, event

    @property
    def partial(self):
        return bool(self.event is not None or self.buffer)

    def close(self):
        if self.handle:
            self.handle.close()


@dataclass
class Child:
    process: subprocess.Popen
    started_ns: int
    reaped_ns: int | None = None
    cpu_seconds: float | None = None
    parent_killed: bool = False

    def reap(self, block=False):
        if self.reaped_ns is not None:
            return True
        pid, status, usage = os.wait4(self.process.pid, 0 if block else os.WNOHANG)
        if pid:
            self.process.returncode = os.waitstatus_to_exitcode(status)
            self.reaped_ns = time.perf_counter_ns()
            self.cpu_seconds = usage.ru_utime + usage.ru_stime
            self.parent_killed = self.parent_killed and self.process.returncode == -signal.SIGKILL
        return bool(pid)

    def kill(self):
        if self.reaped_ns is None:
            try:
                os.killpg(self.process.pid, signal.SIGKILL)
            except ProcessLookupError:
                return
            self.parent_killed = True


@dataclass
class Candidate:
    raw: bytes
    cost: int | float
    event: dict
    stream: int
    visible_ns: int
    sha256: str


def launch(command, stdout_path, stderr_path):
    with stdout_path.open("wb") as stdout, stderr_path.open("wb") as stderr:
        clock = time.perf_counter_ns()
        proc = subprocess.Popen(command, stdout=stdout, stderr=stderr, start_new_session=True, env=ENV)
    return Child(proc, clock)


class Observer:
    def __init__(self, root, trial_dir, frozen, case, model, clock, cutoff, stream_ids):
        self.root = root
        self.dir = trial_dir
        self.frozen = frozen
        self.case = case
        self.model = model
        self.clock = clock
        self.cutoff = cutoff
        self.readers = {index: IncumbentReader(trial_dir / f"worker-{index}.events") for index in stream_ids}
        self.order = list(stream_ids)
        self.seen = set()
        self.active = None
        self.pending = None
        self.events = []
        self.checks = []
        self.total_records = 0
        self.duplicates = 0
        self.coalesced = 0
        self.not_improving = 0
        self.pending_peak = 0
        self.after_cutoff = 0
        self.cpu_seconds = 0.0
        self.affinity_count = 0
        self.error = None

    def elapsed(self, value):
        return (value - self.clock) / 1e6

    def collect(self):
        for stream in self.order:
            for raw, cost, event in self.readers[stream].read():
                visible = time.perf_counter_ns()
                if visible >= self.cutoff:
                    self.after_cutoff += 1
                    return
                self.total_records += 1
                identity = hashlib.sha256(raw).hexdigest()
                if identity in self.seen:
                    self.duplicates += 1
                    continue
                self.seen.add(identity)
                floor = min((record["cost"] for record in self.events), default=float("inf"))
                if self.active:
                    floor = min(floor, self.active[0].cost)
                if cost >= floor:
                    self.not_improving += 1
                    continue
                candidate = Candidate(raw, cost, event, stream, visible, identity)
                if self.pending is None:
                    self.pending = candidate
                    self.pending_peak = 1
                else:
                    self.coalesced += 1
                    if cost < self.pending.cost:
                        self.pending = candidate
                if not self.checks and self.active is None:
                    self.start_check()
        if len(self.order) > 1:
            self.order = self.order[1:] + self.order[:1]

    def start_check(self):
        if self.active is not None or self.pending is None or time.perf_counter_ns() >= self.cutoff:
            return
        candidate = self.pending
        self.pending = None
        index = len(self.checks)
        stub = self.dir / "checks" / f"{index:03d}"
        path = stub.with_suffix(".routes")
        path.write_bytes(candidate.raw)
        if time.perf_counter_ns() >= self.cutoff:
            self.after_cutoff += 1
            return
        command = [self.frozen["checker_path"], "check", str(self.model), str(path), *fleet_flags(self.case)]
        child = launch(command, stub.with_suffix(".stdout"), stub.with_suffix(".stderr"))
        self.active = candidate, path, child
        if verify_affinity(Path(f"/proc/{child.process.pid}/status"), set(self.frozen["cpu_mask"])):
            self.affinity_count += 1

    def finish_check(self, *, force=False):
        if self.active is None:
            return
        candidate, path, child = self.active
        if not child.reap():
            if not force:
                return
            child.kill()
            child.reap(block=True)
        self.active = None
        stdout = path.with_suffix(".stdout").read_text(errors="replace").strip()
        stderr = path.with_suffix(".stderr").read_text(errors="replace").strip()
        path.with_suffix(".stdout").unlink()
        path.with_suffix(".stderr").unlink()
        self.cpu_seconds += child.cpu_seconds
        source = candidate.event.get("worker", candidate.event.get("worker_id", candidate.stream))
        source_worker = int(source)
        if not 0 <= source_worker < 8:
            raise ValueError(f"invalid source worker: {source}")
        code = child.process.returncode
        finished = child.reaped_ns
        decided = time.perf_counter_ns()
        status, cost, vehicles, verified = "late", None, None, None
        if finished < self.cutoff and not child.parent_killed:
            status = "invalid"
            if code == 0:
                answers = parse_fields(stdout)
                try:
                    cost = parse_cost(answers["cost"])
                    vehicles = int(answers["vehicles"])
                    if not stdout.startswith("verified ") or vehicles < 0:
                        raise ValueError("invalid checker reply")
                except (KeyError, ValueError):
                    self.error = "invalid_checker_output"
                else:
                    decided = time.perf_counter_ns()
                    if decided < self.cutoff:
                        verified = decided
                        status = "verified"
                        target = self.dir / "verified" / path.name
                        path.replace(target)
                        path = target
                    else:
                        status = "late"
            else:
                self.error = "checker_rejected_candidate"
        row = {"route_path": str(path.relative_to(self.root)), "route_sha256": candidate.sha256,
               "claimed_cost": candidate.cost, "cost": cost, "vehicles": vehicles,
               "stream_worker": candidate.stream, "source_worker": source_worker,
               "visible_ms": self.elapsed(candidate.visible_ns), "solver_event": candidate.event,
               "check_started_ms": self.elapsed(child.started_ns),
               "check_finished_ms": self.elapsed(finished), "verified_ms": self.elapsed(verified) if verified else None,
               "check_decided_ms": self.elapsed(decided), "checker_parent_killed": child.parent_killed,
               "stdout": stdout, "stderr": stderr, "returncode": code, "status": status,
               "checker_sha256": self.frozen["checker_sha256"]}
        self.checks.append(row)
        if status == "verified":
            self.events.append(row)
        if self.events and self.pending and self.pending.cost >= min(row["cost"] for row in self.events):
            self.not_improving += 1
            self.pending = None

    def close(self):
        for reader in self.readers.values():
            reader.close()

    def buffered(self):
        return any(reader.more for reader in self.readers.values())

    def metrics(self):
        return {"complete_records": self.total_records, "duplicates": self.duplicates,
                "coalesced": self.coalesced, "not_improving": self.not_improving,
                "pending_peak": self.pending_peak, "pending_at_cleanup": self.pending is not None,
                "incomplete_streams": sum(reader.partial for reader in self.readers.values()),
                "observed_after_cutoff": self.after_cutoff, "checks": len(self.checks),
                "verified_checks": len(self.events),
                "checker_elapsed_ms": sum(row["check_finished_ms"] - row["check_started_ms"] for row in self.checks),
                "max_checker_backlog_ms": max((row["check_started_ms"] - row["visible_ms"]
                                               for row in self.checks), default=None)}


def paths_for(directory, worker, native):
    prefix = directory / f"worker-{worker}"
    files = {label: prefix.with_suffix("." + label) for label in ("stdout", "stderr", "events")}
    if native:
        files["stats"] = prefix.with_suffix(".stats.json")
    return files


def solver_command(frozen, block, case, arm, seed, budget, instance, previous, files):
    native = arm != "P8"
    binary = frozen["candidate_path"] if native else frozen["reference_path"]
    command = [binary, "solve", str(instance), *fleet_flags(case), "--seed", str(seed),
               "--time-ms", str(budget), "--restarts", str(frozen["restarts"]),
               "--incumbents", str(files["events"])]
    if previous is not None:
        command.extend(("--previous", str(previous)))
    if native:
        command.extend(("--threads", "8", "--strategy", ARMS[arm], "--parallel-stats", str(files["stats"])))
        if frozen["profile"]:
            command.append("--parallel-profile")
        if arm == "C8":
            command.extend(("--cooperation-base", frozen["cooperation_base"]))
        if arm == "H8" and block["portfolio_rotation"]:
            command.extend(("--portfolio-rotation", str(block["portfolio_rotation"])))
    portfolio = arm in ("H8", "F8") or (arm == "C8" and "portfolio" in frozen["cooperation_base"])
    if not portfolio:
        command.extend(("--selector", "en"))
    return command


def collect_worker(root, worker, seed, files, child, clock, command, budget):
    stderr = files["stderr"].read_text(errors="replace") if files["stderr"].exists() else ""
    summary = next((line for line in reversed(stderr.splitlines()) if line.startswith("status=")), "")
    proof = next((line[6:] for line in stderr.splitlines() if line.startswith("proof=")), None)
    relative = {key: str(path.relative_to(root)) if path.exists() else None for key, path in files.items()}
    return {"stream_worker": worker, "seed": seed, "pid": child.process.pid if child else None,
            "exit_code": child.process.returncode if child else None, "parent_killed": child.parent_killed if child else False,
            "launch_ms": (child.started_ns - clock) / 1e6 if child else None,
            "observed_exit_ms": (child.reaped_ns - clock) / 1e6 if child else None,
            "budget_ms": budget, "cpu_seconds": child.cpu_seconds if child else None,
            "stdout_path": relative["stdout"], "stderr_path": relative["stderr"],
            "stream_path": relative["events"], "stats_path": relative.get("stats"),
            "log_fields": parse_fields(summary), "proof": proof, "command": command}


def is_fatal(child):
    exit_code = child.process.returncode
    return exit_code not in (None, 0, 3, 4) and not (child.parent_killed and exit_code == -signal.SIGKILL)


def run_trial(output, frozen, block, attempt, arm, case, stat_paths):
    identity = trial_id(block, attempt, arm)
    directory = output / "trials" / identity
    for name in ("checks", "verified"):
        (directory / name).mkdir(parents=True)
    check_log = directory / "checks.jsonl"
    previous = output / "workload" / case["previous"] if case["previous"] else None
    instance = output / "workload" / case["instance"]
    seeds = worker_seeds(block["seed"])
    workers = list(range(8)) if arm == "P8" else [0]
    rotation = block["launch_rotation"]
    launch_order = workers[rotation:] + workers[:rotation] if arm == "P8" else workers
    file_map = {worker: paths_for(directory, worker, arm != "P8") for worker in workers}
    children, commands, budgets = {}, {}, {}
    failure = None
    cut = False
    before = throttling(stat_paths)
    clock = time.perf_counter_ns()
    cutoff = clock + block["deadline_ms"] * 1_000_000
    observer = Observer(output, directory, frozen, case, instance, clock, cutoff, launch_order)
    sampler = ResourceSampler(frozen["cpu_mask"], clock, frozen["profile"])
    try:
        for worker in launch_order:
            check_interrupted()
            budget = (cutoff - time.perf_counter_ns()) // 1_000_000 - RESERVE_MS
            if budget <= 0:
                break
            budgets[worker] = budget
            command = solver_command(frozen, block, case, arm, seeds[worker], budget,
                                     instance, previous, file_map[worker])
            commands[worker] = command
            child = launch(command, file_map[worker]["stdout"], file_map[worker]["stderr"])
            children[worker] = child
            pid = child.process.pid
            if verify_affinity(Path(f"/proc/{pid}/status"), set(frozen["cpu_mask"])):
                sampler.affinity[pid].add(pid)
        while True:
            check_interrupted()
            for worker, child in children.items():
                if child.reap() and is_fatal(child):
                    failure = f"worker_{worker}_exit_{child.process.returncode}"
                    break
            if failure:
                break
            now = time.perf_counter_ns()
            if now >= cutoff:
                cut = True
                break
            observer.finish_check()
            if observer.error:
                failure = observer.error
                break
            observer.collect()
            observer.start_check()
            active = [child.process.pid for child in children.values() if child.reaped_ns is None]
            if not active and observer.active is None and observer.pending is None and not observer.buffered():
                break
            sampler.sample(active, time.perf_counter_ns())
            remaining = (cutoff - time.perf_counter_ns()) / 1e9
            if remaining > 0:
                time.sleep(min(remaining, POLL_SECONDS))
    except (OSError, ValueError) as error:
        failure = f"{type(error).__name__}: {error}"
    finally:
        # Signal every outstanding process before waiting for any one of them.
        for child in children.values():
            if not child.reap():
                child.kill()
        if observer.active:
            _, _, checker = observer.active
            if not checker.reap():
                checker.kill()
        for child in children.values():
            child.reap(block=True)
        try:
            observer.finish_check(force=True)
        except (OSError, ValueError) as error:
            failure = failure or f"{type(error).__name__}: {error}"
        observer.close()

    elapsed = (time.perf_counter_ns() - clock) / 1e6
    with check_log.open("w", encoding="utf-8") as handle:
        for row in observer.checks:
            handle.write(json_text(row) + "\n")
    summaries = [collect_worker(output, worker, seeds[worker], file_map[worker], children.get(worker),
                                clock, commands.get(worker), budgets.get(worker)) for worker in workers]
    for worker, child in children.items():
        if is_fatal(child):
            failure = failure or f"worker_{worker}_exit_{child.process.returncode}"
    failure = failure or observer.error
    proofs = [worker["proof"] for worker in summaries if worker["exit_code"] == 4]
    if proofs and (None in proofs or len(set(proofs)) != 1 or observer.events or
                   any(row["exit_code"] == 0 for row in summaries)):
        failure = failure or "contradictory_or_missing_proof"
    proof = next((row["proof"] for row in summaries if row["exit_code"] == 4 and
                  row["observed_exit_ms"] < block["deadline_ms"]), None)
    cutoff_reached = cut or bool(observer.after_cutoff)
    killed_count = sum(worker["parent_killed"] for worker in summaries)
    if failure:
        status, reason, proof, events = "fatal", failure, None, []
    else:
        events = observer.events
        status = "feasible" if events else "proof" if proof else "no_plan"
        reason = "parent_timeout" if cutoff_reached else "infeasibility_proof" if proof else (
            "budget_exhausted" if status == "no_plan" else None)
    best = min(events, key=lambda event: (event["cost"], event["verified_ms"])) if events else None
    resources = {**sampler.summary(), "solver_cpu_seconds": sum(row["cpu_seconds"] or 0 for row in summaries),
                 "checker_cpu_seconds": observer.cpu_seconds, "affinity_verified_checker_threads": observer.affinity_count,
                 "throttling_delta": throttle_delta(before, throttling(stat_paths))}
    return {"trial_id": identity, "block_id": block["block_id"], "block_attempt": attempt, "phase": frozen["phase"],
            "case_id": case["id"], "case": case, "arm": arm, "order": block["arms"].index(arm) + 1, "seed": block["seed"],
            "worker_seeds": seeds, "deadline_ms": block["deadline_ms"], "launch_order": launch_order,
            "status": status, "reason": reason, "proof": proof, "cpu_mask": frozen["cpu_mask"],
            "model": str(instance.relative_to(output)), "previous": str(previous.relative_to(output)) if previous else None,
            "parent_killed": killed_count > 0, "parent_killed_processes": killed_count, "cutoff_reached": cutoff_reached,
            "elapsed_ms": elapsed, "shutdown_overrun_ms": max(0, elapsed - block["deadline_ms"]),
            "first_verified_ms": events[0]["verified_ms"] if events else None,
            "best_verified_ms": best["verified_ms"] if best else None, "best_cost": best["cost"] if best else None,
            "best_route_path": best["route_path"] if best else None, "best_route_sha256": best["route_sha256"] if best else None,
            "verified": events, "check_log_path": str(check_log.relative_to(output)), "checker": observer.metrics(),
            "resource": resources, "workers": summaries}


def run_campaign(args):
    manifest, files = load_workload(args.manifest)
    if args.rotate_portfolio and manifest["phase"] != "development":
        raise ValueError("portfolio rotation applies only to development comparisons")
    metadata, stat_paths = hardware(args.cpus)
    frozen = settings(args, manifest, metadata)
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    settings_file = output / "settings.json"
    if settings_file.is_file():
        if not args.resume:
            raise ValueError(f"output already contains a campaign; use --resume: {output}")
        previous = json.loads(settings_file.read_text())
        if previous != frozen:
            changed = sorted(key for key in frozen.keys() | previous.keys() if frozen.get(key) != previous.get(key))
            raise ValueError(f"resume settings mismatch: {', '.join(changed)}")
    elif args.resume:
        raise ValueError(f"cannot resume without saved settings: {settings_file}")
    elif any((output / name).exists() for name in ("trials", "workload", "trials.jsonl", "ledger.jsonl")):
        raise ValueError(f"output contains an unfinished campaign without settings: {output}")
    archive_workload(args.manifest, files, output, args.resume)
    pin(metadata["cpu_mask"])
    if not args.resume:
        validate_history(manifest, output, frozen["checker_path"])
        atomic_json(settings_file, frozen)
    ends, last, interrupted = read_ledger(output, frozen)
    if args.resume:
        append_record(output / "ledger.jsonl", {"event": "resume", "previous_interrupted": interrupted})
    cases = {case["id"]: case for case in manifest["cases"]}
    print(f"{frozen['phase']} on CPUs {metadata['cpu_mask']}: {len(ends)}/{len(frozen['blocks'])} blocks complete", flush=True)
    for offset, block in enumerate(frozen["blocks"], 1):
        check_interrupted()
        block_id = block["block_id"]
        if block_id in ends:
            continue
        attempt = last.get(block_id, 0) + 1
        entry = {"block_id": block_id, "block_attempt": attempt, "arms": block["arms"],
                 "trial_ids": [trial_id(block, attempt, arm) for arm in block["arms"]]}
        append_record(output / "ledger.jsonl", {"event": "block_begin", **entry})
        for arm in block["arms"]:
            check_interrupted()
            row = run_trial(output, frozen, block, attempt, arm, cases[block["case_id"]], stat_paths)
            append_record(output / "trials.jsonl", row)
            if row["status"] == "fatal":
                print(f"{row['trial_id']}: {row['reason']}", file=sys.stderr, flush=True)
        check_interrupted()
        append_record(output / "ledger.jsonl", {"event": "block_end", **entry})
        if offset % 25 == 0 or offset == len(frozen["blocks"]):
            print(f"{offset}/{len(frozen['blocks'])} blocks complete", flush=True)


def options(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, default=PROJECT / "target/release/ails-rust")
    parser.add_argument("--checker", type=Path, help="defaults to the pinned reference")
    parser.add_argument("--build-info", type=Path, help="JSON recording the build commands and flags")
    parser.add_argument("--arm", action="append", choices=ARMS, help="repeat to select arms; defaults to P8 and I8")
    parser.add_argument("--case", action="append", help="repeat to select cases by ID")
    parser.add_argument("--group", action="append", help="repeat to select workload groups")
    parser.add_argument("--seed", action="append", type=int, help="repeat to replace the seeds in the manifest")
    parser.add_argument("--deadline-ms", action="append", type=int, help="repeat to replace each selected case's deadlines")
    parser.add_argument("--cpus", type=cpu_list, help="explicit set of 8 CPUs, e.g. 0-7")
    parser.add_argument("--order-seed", type=int, default=ORDER_SEED)
    parser.add_argument("--restarts", type=int, default=8)
    parser.add_argument("--cooperation-base", choices=("independent", "diverse", "portfolio", "portfolio-alternate"),
                        default="independent")
    parser.add_argument("--rotate-portfolio", action="store_true", help="rotate H8 selectors on development blocks")
    parser.add_argument("--profile", action="store_true", help="capture per-thread CPU samples and native phase timings")
    parser.add_argument("--resume", action="store_true")
    args = parser.parse_args(argv)
    args.arm = args.arm or ["P8", "I8"]
    if len(args.arm) != len(set(args.arm)):
        parser.error("each arm can appear only once")
    integer(args.restarts)
    integer(args.order_seed)
    if args.seed is not None:
        unique_ints(args.seed)
    if args.deadline_ms is not None:
        unique_ints(args.deadline_ms, 1)
    args.manifest = args.manifest.resolve(strict=True)
    return args


def interrupted(_number, _frame):
    global INTERRUPTED
    INTERRUPTED = True


def check_interrupted():
    if INTERRUPTED:
        raise KeyboardInterrupt


def main(argv=None):
    try:
        args = options(argv)
        signal.signal(signal.SIGTERM, interrupted)
        signal.signal(signal.SIGINT, interrupted)
        with Path(f"/tmp/vrp-craft-parallel8-{os.getuid()}.lock").open("a") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise ValueError("another eight-thread campaign is already running") from error
            run_campaign(args)
    except KeyboardInterrupt:
        print("parallel8 interrupted; use --resume with the same settings", file=sys.stderr)
        return 130
    except (KeyError, OSError, TypeError, ValueError) as error:
        print(f"parallel8: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
