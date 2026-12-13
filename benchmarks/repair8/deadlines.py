#!/usr/bin/env python3
"""Freeze and run the paired native I8 repair deadline comparison."""

import argparse
from collections import Counter, defaultdict
from contextlib import contextmanager
import csv
import fcntl
import hashlib
import json
from pathlib import Path
import os
import random
import shutil
import signal
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
PARALLEL8 = ROOT / "benchmarks/parallel8"
sys.path[:0] = [str(PARALLEL8), str(ROOT)]

import run as parallel
from benchmarks.parallel8 import workload

ARMS = ("baseline", "candidate")
ORDER_SEED = 73011
SEEDS = list(range(53011, 53016))
PRIOR_MANIFEST_SHA256 = "4ae8c454bda69ad423bf9bb4946c469e6d6ad97beb6d1e227a3c20e4810b1616"
PUBLIC_MANIFEST_SHA256 = "f4f94d8b4a1eee81e1acdba85fe84f6354c1ec15c95eff94b51dcb0815b9ab84"
BASELINE_COMMIT = "7b9a357599d9fc11c9b26a730252ee4f955857ae"
PROTOCOL = "repair8-deadlines-v1"
ORDER_POLICY = "balanced-ab-ba-v1"
PUBLIC_PROVENANCE = "provenance/public-manifest.csv"
RECURRING_PROVENANCE = "provenance/parallel8-qualification.json"
ARCHIVE_PATHS = {"reference": "bin/baseline", "candidate": "bin/candidate", "checker": "bin/checker"}
CONFIRMATION_MATRIX = {
    "public-x": (400, 1_200_000),
    "public-x-k-plus-one": (200, 200_000),
    "synthetic": (960, 600_000),
    "larger-recurring": (480, 480_000),
}
RESERVED = (
    "X-n247-k50", "X-n242-k48", "X-n219-k73", "X-n181-k23", "X-n129-k18", "X-n134-k13",
    "X-n317-k53", "X-n280-k17", "X-n336-k84", "X-n480-k70", "X-n439-k37", "X-n384-k52",
    "X-n627-k43", "X-n536-k96", "X-n655-k131", "X-n716-k35", "X-n524-k153", "X-n685-k75",
    "X-n837-k142", "X-n936-k151",
)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def selected_public(path):
    require(parallel.digest(path) == PUBLIC_MANIFEST_SHA256, f"public manifest differs from the pinned source: {path}")
    with path.open(newline="") as handle:
        eligible = [row for row in csv.DictReader(handle)
                    if row["set"] == "X" and row["split"] == "independent" and row["routine"] == "0"]
    selected = []
    for lower, upper in workload.BANDS:
        band = sorted((row for row in eligible if lower <= int(row["customers"]) <= upper),
                      key=lambda row: row["sha256"])
        selected.extend((row, rank) for rank, row in enumerate(band[8:14], 9))
    require(tuple(row["instance"] for row, _ in selected) == RESERVED,
            "reserved public ranks differ from the declared 20 cases")
    return selected


def recurring(path):
    require(parallel.digest(path) == PRIOR_MANIFEST_SHA256, f"archived recurring manifest differs from the release freeze: {path}")
    source = json.loads(path.read_text())
    require(source["phase"] == "qualification", "expected the archived parallel8 qualification workload")
    cases = [case for case in source["cases"] if case["group"] in ("synthetic", "larger-recurring")]
    require(Counter(case["group"] for case in cases) == {"synthetic": 48, "larger-recurring": 48},
            "expected 24 paired-start days in each recurring group")
    return cases, source["history"]


def atomic_copy(source, target, expected, executable=False):
    target.parent.mkdir(parents=True, exist_ok=True)
    if target.exists():
        require(target.is_file() and parallel.digest(target) == expected,
                f"archived file differs from its frozen hash: {target}")
    else:
        temp = target.with_name(f".{target.name}.partial")
        shutil.copyfile(source, temp)
        require(parallel.digest(temp) == expected, f"source changed during archive copy: {source}")
        if executable:
            temp.chmod(0o755)
        temp.replace(target)
    if executable:
        require(os.access(target, os.X_OK), f"archived binary is not executable: {target}")


def recurring_files(cases, history):
    pairs = {(row["instance"], row["instance_sha256"]) for row in history}
    pairs.update((row["routes"], row["sha256"]) for row in history)
    for row in cases:
        for name in ("instance", "previous", "witness"):
            if row.get(name):
                pairs.add((row[name], row[f"{name}_sha256"]))
    return sorted(pairs)


def build_inputs(release_inputs, out):
    source_path = (release_inputs / "qualification/manifest.json").resolve(strict=True)
    cases, history = recurring(source_path)
    selected = selected_public(workload.PUBLIC)
    require(not out.exists(), f"workload output already exists: {out}")
    out.mkdir(parents=True)
    for name, expected in recurring_files(cases, history):
        source = parallel.child_path(source_path.parent, name)
        atomic_copy(source, parallel.child_path(out, name), expected)
    atomic_copy(source_path, out / RECURRING_PROVENANCE, PRIOR_MANIFEST_SHA256)
    atomic_copy(workload.PUBLIC, out / PUBLIC_PROVENANCE, PUBLIC_MANIFEST_SHA256)
    public = list(workload.import_public(out, selected, "qualification"))
    counts = campaign_matrix(public + cases, SEEDS)
    require(counts == CONFIRMATION_MATRIX, f"confirmation matrix differs from plan: {counts}")
    manifest = {"schema": 1, "phase": "confirmation", "seeds": SEEDS, "cases": public + cases, "history": history,
                "provenance": {PUBLIC_PROVENANCE: PUBLIC_MANIFEST_SHA256, RECURRING_PROVENANCE: PRIOR_MANIFEST_SHA256},
                "summary": {group: {"trials": trials, "scheduled_ms": milliseconds}
                            for group, (trials, milliseconds) in counts.items()}}
    result = out / "manifest.json"
    parallel.atomic_json(result, manifest)
    load_manifest(result)
    return result


def campaign_matrix(cases, seeds):
    totals = defaultdict(lambda: [0, 0])
    trials_per_cell = len(seeds) * len(ARMS)
    for case in cases:
        totals[case["group"]][0] += len(case["deadlines_ms"]) * trials_per_cell
        totals[case["group"]][1] += sum(case["deadlines_ms"]) * trials_per_cell
    return {key: tuple(values) for key, values in totals.items()}


def validate_confirmation(manifest, root):
    expected_provenance = {PUBLIC_PROVENANCE: PUBLIC_MANIFEST_SHA256, RECURRING_PROVENANCE: PRIOR_MANIFEST_SHA256}
    require(manifest["provenance"] == expected_provenance, "confirmation source manifests are not frozen")
    public_sources = selected_public(root / PUBLIC_PROVENANCE)
    expected_public = []
    for source, rank in public_sources:
        name = source["instance"]
        count = int(name.split("-k")[1])
        expected_public.append((name, "public-x", count, [1000, 5000], rank, source["sha256"]))
        expected_public.append((f"{name}-k-plus-one", "public-x-k-plus-one", count + 1, [1000], rank, source["sha256"]))
    public = [row for row in manifest["cases"] if row["group"] in ("public-x", "public-x-k-plus-one")]
    actual_public = [(row["id"], row["group"], row["k"], row["deadlines_ms"], row["public_hash_rank"], row["instance_sha256"])
                     for row in public]
    require(actual_public == expected_public and all(row["fleet"] == "at-most" and row["start"] == "cold"
                                                      and row["rounding"] for row in public),
            "confirmation public cases differ from the declared rank, fleet, and deadline schedule")
    prior_cases, prior_history = recurring(root / RECURRING_PROVENANCE)
    require(manifest["cases"] == public + prior_cases and manifest["history"] == prior_history,
            "confirmation recurring cases or histories differ from archived prior inputs")
    require(manifest["seeds"] == SEEDS and campaign_matrix(manifest["cases"], SEEDS) == CONFIRMATION_MATRIX,
            "confirmation does not contain exactly the 2,040 planned trials")


def load_manifest(path):
    manifest, files = parallel.load_workload(path)
    for name, expected in manifest.get("provenance", {}).items():
        parallel.record_input(path.parent, files, name, expected)
    if manifest["phase"] == "confirmation":
        validate_confirmation(manifest, path.parent)
    return manifest, files


def balanced_schedule(manifest, filters, order_seed):
    blocks = parallel.schedule(manifest, ARMS, filters["cases"], filters["groups"], filters["seeds"],
                               filters["deadlines_ms"], order_seed, False)
    groups = defaultdict(list)
    for block in blocks:
        groups[block["case_id"], block["deadline_ms"]].append(block)
    order = random.Random(order_seed)
    majorities = [index % 2 for index in range(len(groups))]
    order.shuffle(majorities)
    for group, majority in zip(groups.values(), majorities, strict=True):
        count = len(group) // 2 + len(group) % 2 * majority
        labels = [1] * count + [0] * (len(group) - count)
        order.shuffle(labels)
        for block, baseline_first in zip(group, labels, strict=True):
            block["arms"] = list(ARMS if baseline_first else reversed(ARMS))
    return blocks


def settings(args, manifest, hardware):
    frozen = parallel.settings(args, manifest, hardware)
    source_files = frozen["source_files"]
    for path in (Path(__file__), PARALLEL8 / "workload.py", workload.OPERATIONAL / "workload.py",
                 workload.OPERATIONAL / "problem.py"):
        source_files[str(path.relative_to(ROOT))] = parallel.digest(path)
    source_hash = hashlib.sha256(parallel.json_text(source_files).encode()).hexdigest()
    frozen.update(protocol=PROTOCOL, order_policy=ORDER_POLICY, baseline_commit=BASELINE_COMMIT,
                  source_sha256=source_hash, **{f"{name}_path": path for name, path in ARCHIVE_PATHS.items()})
    frozen["solver_configuration"] = {
        "strategy": "independent", "threads": 8, "seed_schedule_version": 1, "selector": "en",
        "selector_parameter_overrides": None, "cooperation_base": None, "portfolio_rotation": 0,
        "max_restarts_per_worker": 8, "profile": args.profile, "gamma": 30, "varphi": 40,
        "d_min": 15, "d_max": 30, "eta_min": 0.01, "eta_max": 1, "epsilon": 0.01, "target": None,
    }
    frozen["blocks"] = balanced_schedule(manifest, frozen["filters"], frozen["order_seed"])
    return frozen


def archive_files(args, output, frozen, input_files, *, preparation):
    manifest_hash = frozen["manifest_sha256"]
    for name, expected in {**input_files, "manifest.json": manifest_hash}.items():
        parallel.check_interrupted()
        src = args.manifest if name == "manifest.json" else parallel.child_path(args.manifest.parent, name)
        dst = parallel.child_path(output / "workload", name)
        require(preparation or dst.is_file(), f"missing frozen workload file: {dst}")
        atomic_copy(src, dst, expected)
    sources = {"reference": args.reference, "candidate": args.candidate, "checker": args.checker or args.reference}
    for name, original in sources.items():
        dst = parallel.child_path(output, frozen[f"{name}_path"])
        require(preparation or dst.is_file(), f"missing frozen binary: {dst}")
        atomic_copy(original.resolve(strict=True), dst, frozen[f"{name}_sha256"], executable=True)


def prepare_campaign(args, manifest, files, hardware):
    if manifest["phase"] == "confirmation":
        require(not any((args.case, args.group, args.seed, args.deadline_ms, args.profile)),
                "confirmation must run the complete frozen matrix with normal release statistics")
        require(args.build_info is not None, "confirmation requires the archived build metadata")
    frozen = settings(args, manifest, hardware)
    out = args.output
    settings_path = out / "settings.json"
    if settings_path.exists():
        require(args.resume, f"campaign already exists; use --resume: {out}")
        prior = json.loads(settings_path.read_text())
        changes = [key for key in frozen.keys() | prior.keys() if frozen.get(key) != prior.get(key)]
        require(not changes, f"resume settings mismatch: {', '.join(sorted(changes))}")
    else:
        require(not args.resume, f"cannot resume without frozen settings: {out}")
        require(not any((out / name).exists() for name in ("bin", "workload", "trials", "trials.jsonl", "ledger.jsonl")),
                f"campaign has evidence without frozen settings: {out}")
        out.mkdir(parents=True, exist_ok=True)
        parallel.atomic_json(settings_path, frozen)
    ready = out / "prepared.json"
    if ready.exists():
        require(json.loads(ready.read_text()) == {"settings_sha256": parallel.digest(settings_path)},
                "prepared settings hash changed")
    else:
        require(not any((out / name).exists() for name in ("trials", "trials.jsonl", "ledger.jsonl")),
                "campaign has trials without completed preparation")
    archive_files(args, out, frozen, files, preparation=not ready.exists())
    if not ready.exists():
        parallel.pin(frozen["cpu_mask"])
        parallel.validate_history(manifest, out, str(out / frozen["checker_path"]))
        parallel.atomic_json(ready, {"settings_sha256": parallel.digest(settings_path)})
    return frozen


def runtime_solver_command(command_factory, frozen, block, case, arm, seed, budget, instance, previous, files):
    binary = "reference" if arm == "baseline" else "candidate"
    config = {**frozen, "candidate_path": frozen[f"{binary}_path"], "profile": frozen["solver_profile"]}
    return command_factory(config, block, case, "I8", seed, budget, instance, previous, files)


@contextmanager
def paired_launcher(lock):
    original_command, original_launch = parallel.solver_command, parallel.launch

    def command(*args):
        return runtime_solver_command(original_command, *args)

    def launch(args, stdout_path, stderr_path):
        with stdout_path.open("wb") as stdout, stderr_path.open("wb") as stderr:
            clock = time.perf_counter_ns()
            process = subprocess.Popen(args, stdout=stdout, stderr=stderr, start_new_session=True,
                                       env=parallel.ENV, pass_fds=(lock.fileno(),))
        return parallel.Child(process, clock)

    parallel.solver_command, parallel.launch = command, launch
    try:
        yield
    finally:
        parallel.solver_command, parallel.launch = original_command, original_launch


def thread_totals(samples):
    entries = {}
    for sample in samples:
        for thread in sample["threads"]:
            key = thread["pid"], thread["tid"]
            previous = entries.setdefault(key, {**thread, "observations": 0})
            previous["cpu_ticks"] = max(previous["cpu_ticks"], thread["cpu_ticks"])
            previous["observations"] += 1
    return [entries[key] for key in sorted(entries)]


def check_native_result(row, output, frozen):
    worker, = row["workers"]
    if row["status"] == "fatal" or worker["parent_killed"] or worker["exit_code"] is None:
        return
    require(worker["stats_path"] is not None, "missing native diagnostics")
    document = json.loads(parallel.child_path(output, worker["stats_path"]).read_text())
    expected_status = {0: "feasible", 3: "no_feasible_found", 4: "proven_infeasible"}[worker["exit_code"]]
    require(document["schema"] == 1 and document["status"] == expected_status and document["error"] is None,
            "native diagnostics contradict exit status")
    case = row["case"]
    expected = {**frozen["solver_configuration"], "master_seed": row["seed"], "rounded": case["rounding"],
                "fleet": "at_most" if case["fleet"] == "at-most" else "exact", "routes": case["k"],
                "previous_provided": bool(case["previous"]), "budget": {"time_ms": worker["budget_ms"]}}
    config = document["configuration"]
    require(all(config.get(key) == value for key, value in expected.items()),
            "native diagnostics contradict frozen I8 configuration")
    workers = document["workers"]
    require([(item["worker_id"], item["seed"], item["selector"]) for item in workers]
            == [(index, seed, "en") for index, seed in enumerate(row["worker_seeds"])],
            "native diagnostics contradict the eight-worker EN seed mapping")


def run_block(output, frozen, runtime, block, attempts, case, stat_paths):
    attempt = attempts.get(block["block_id"], 0) + 1
    entry = {"block_id": block["block_id"], "block_attempt": attempt, "arms": block["arms"],
             "trial_ids": [parallel.trial_id(block, attempt, arm) for arm in block["arms"]]}
    parallel.append_record(output / "ledger.jsonl", {"event": "block_begin", **entry})
    for arm in block["arms"]:
        parallel.check_interrupted()
        row = parallel.run_trial(output, runtime, block, attempt, arm, case, stat_paths)
        binary = "reference" if arm == "baseline" else "candidate"
        row["solver_sha256"] = frozen[f"{binary}_sha256"]
        resources = row["resource"]
        resources["thread_cpu_ticks"] = thread_totals(resources["thread_samples"])
        if not frozen["profile"]:
            resources["thread_samples"] = None
        try:
            check_native_result(row, output, frozen)
        except (KeyError, TypeError, ValueError, OSError) as error:
            row.update(status="fatal", reason=f"invalid_native_result: {error}", proof=None, verified=[])
            for field in ("first_verified_ms", "best_verified_ms", "best_cost", "best_route_path", "best_route_sha256"):
                row[field] = None
        parallel.append_record(output / "trials.jsonl", row)
        if row["status"] == "fatal":
            print(f"{row['trial_id']}: {row['reason']}", file=sys.stderr, flush=True)
    parallel.check_interrupted()
    parallel.append_record(output / "ledger.jsonl", {"event": "block_end", **entry})


def run_campaign(args, lock):
    manifest, files = load_manifest(args.manifest)
    hardware, stat_paths = parallel.hardware(args.cpus)
    frozen = prepare_campaign(args, manifest, files, hardware)
    blocks = frozen["blocks"]
    scheduled_ms = sum(block["deadline_ms"] * len(ARMS) for block in blocks)
    if args.prepare_only:
        print(f"Prepared {len(blocks)} pairs, {len(blocks) * len(ARMS)} trials, "
              f"{scheduled_ms / 1000:g} scheduled seconds. No solver trials launched.", flush=True)
        return
    parallel.pin(frozen["cpu_mask"])
    out = args.output
    completed, attempts, interrupted = parallel.read_ledger(out, frozen)
    if args.resume and (out / "ledger.jsonl").exists():
        parallel.append_record(out / "ledger.jsonl", {"event": "resume", "previous_interrupted": interrupted})
    runtime = {**frozen, "profile": True, "solver_profile": frozen["profile"],
               **{f"{key}_path": str(out / archived) for key, archived in ARCHIVE_PATHS.items()}}
    cases = {case["id"]: case for case in manifest["cases"]}
    print(f"{manifest['phase']} on CPUs {frozen['cpu_mask']}: {len(completed)}/{len(blocks)} pairs complete", flush=True)
    with paired_launcher(lock):
        for count, block in enumerate(blocks, 1):
            parallel.check_interrupted()
            if block["block_id"] in completed:
                continue
            run_block(out, frozen, runtime, block, attempts, cases[block["case_id"]], stat_paths)
            if count % 25 == 0 or count == len(blocks):
                print(f"{count}/{len(blocks)} pairs complete", flush=True)


def parse_options(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    prepare = sub.add_parser("prepare-inputs", help="stage the reserved cases and archived recurring workloads")
    prepare.add_argument("--release-inputs", type=Path, required=True)
    prepare.add_argument("--output", type=Path, required=True)
    command = sub.add_parser("run", help="freeze and execute the native I8 comparison")
    command.add_argument("--manifest", type=Path, required=True)
    command.add_argument("--baseline", dest="reference", type=Path, required=True)
    command.add_argument("--candidate", type=Path, required=True)
    command.add_argument("--checker", type=Path, help="defaults to the baseline I8 executable in check mode")
    command.add_argument("--build-info", type=Path)
    command.add_argument("--output", type=Path, required=True)
    command.add_argument("--case", action="append")
    command.add_argument("--group", action="append")
    command.add_argument("--seed", action="append", type=int)
    command.add_argument("--deadline-ms", action="append", type=int)
    command.add_argument("--order-seed", type=int, default=ORDER_SEED)
    command.add_argument("--cpus", type=parallel.cpu_list)
    command.add_argument("--profile", action="store_true", help="enable solver phase timing for development only")
    command.add_argument("--prepare-only", action="store_true", help="archive freeze, executable and workloads without solving")
    command.add_argument("--resume", action="store_true", help="resume a prepared or interrupted campaign")
    opts = parser.parse_args(argv)
    if opts.action == "run":
        opts.arm = list(ARMS)
        opts.restarts = 8
        opts.rotate_portfolio = False
        opts.cooperation_base = "independent"
        opts.manifest = opts.manifest.resolve(strict=True)
        parallel.integer(opts.order_seed)
        if opts.seed is not None:
            parallel.unique_ints(opts.seed)
        if opts.deadline_ms is not None:
            parallel.unique_ints(opts.deadline_ms, 1)
    opts.output = opts.output.resolve()
    return opts


def main(argv=None):
    try:
        args = parse_options(argv)
        if args.action == "prepare-inputs":
            path = build_inputs(args.release_inputs, args.output)
            print(f"Prepared confirmation workload: {path}")
            return 0
        signal.signal(signal.SIGINT, parallel.interrupted)
        signal.signal(signal.SIGTERM, parallel.interrupted)
        with Path(f"/tmp/vrp-craft-parallel8-{os.getuid()}.lock").open("a") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise ValueError("another eight-thread campaign or child process is active") from error
            run_campaign(args, lock)
    except KeyboardInterrupt:
        print("repair8 deadlines interrupted; resume with the same settings", file=sys.stderr)
        return 130
    except (KeyError, OSError, TypeError, ValueError, subprocess.SubprocessError) as error:
        print(f"repair8 deadlines: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
