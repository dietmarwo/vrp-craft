#!/usr/bin/env python3
"""Replay and validate the repair comparison's saved fixed-work and deadline evidence."""

import argparse
from collections import Counter, defaultdict
import csv
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import random
import re
import sys

sys.path.append(str(Path(__file__).resolve().parents[1]))
from parallel8 import audit as oracle  # noqa: E402
from parallel8.audit import checked_hash, finite, json_record, local_path, records, require  # noqa: E402


ARMS = ("baseline", "candidate")
SEEDS = tuple(range(53011, 53016))
FIXED_REPS = 3
RESERVED_CASES = 20
DEADLINE_BLOCKS = 1020
PUBLIC_PROVENANCE = "provenance/public-manifest.csv"
PRIOR_PROVENANCE = "provenance/parallel8-qualification.json"
PROVENANCE = {
    PUBLIC_PROVENANCE: "f4f94d8b4a1eee81e1acdba85fe84f6354c1ec15c95eff94b51dcb0815b9ab84",
    PRIOR_PROVENANCE: "4ae8c454bda69ad423bf9bb4946c469e6d6ad97beb6d1e227a3c20e4810b1616",
}
I8_CONFIG = dict(strategy="independent", threads=8, seed_schedule_version=1, selector="en",
                 selector_parameter_overrides=None, cooperation_base=None, portfolio_rotation=0,
                 max_restarts_per_worker=8, gamma=30, varphi=40, d_min=15, d_max=30,
                 eta_min=.01, eta_max=1, epsilon=.01, target=None)
FIXED_WORK_FIELDS = (
    "worker_id", "seed", "construction_attempts", "restarts", "iterations", "repairs", "failed_repairs",
    "accepted_moves", "best_cost", "best_route_hash", "best_iteration", "selector_calls", "first_checked_edges",
    "initial_local_edges",
)
PUBLIC_CASE = re.compile(r"X-n([0-9]+)-k([0-9]+)")


def allocation(mask):
    require(type(mask) is list and len(mask) == 8 and len(set(mask)) == 8
            and all(type(cpu) is int and cpu >= 0 for cpu in mask), "expected an eight-CPU allocation")


def uint(value):
    return type(value) is int and 0 <= value < 2**64


def ordered_blocks(manifest, filters, order_seed):
    chosen = set(filters.get("cases") or ())
    groups = set(filters.get("groups") or ())
    require(chosen <= {case["id"] for case in manifest["cases"]}
            and groups <= {case["group"] for case in manifest["cases"]}, "unknown workload filter")
    seeds = filters.get("seeds") or manifest["seeds"]
    require(seeds and len(set(seeds)) == len(seeds) and all(uint(seed) for seed in seeds), "invalid seed schedule")
    cells = []
    for case in manifest["cases"]:
        require(case["fleet"] in {"exact", "at-most"} and uint(case["k"]) and type(case["rounding"]) is bool,
                f"{case['id']}: invalid fleet or rounding")
        require(case["start"] in {"cold", "warm"} and bool(case["previous"]) == (case["start"] == "warm"),
                f"{case['id']}: invalid previous routes")
        if (chosen and case["id"] not in chosen) or (groups and case["group"] not in groups):
            continue
        deadlines = filters.get("deadlines_ms") or case["deadlines_ms"]
        require(deadlines and len(set(deadlines)) == len(deadlines) and all(uint(ms) and ms > 0 for ms in deadlines),
                f"{case['id']}: invalid deadline schedule")
        cells.extend((case["id"], ms) for ms in deadlines)
    require(cells, "empty deadline schedule")
    rng = random.Random(order_seed)
    majorities = [i % 2 for i in range(len(cells))]
    rng.shuffle(majorities)
    blocks = {}
    for (case_id, ms), majority in zip(cells, majorities):
        ab = len(seeds) // 2 + (len(seeds) % 2) * majority
        order = [True] * ab + [False] * (len(seeds) - ab)
        rng.shuffle(order)
        for seed, baseline_first in zip(seeds, order):
            block_id = f"{case_id}-{ms}-{seed}"
            require(block_id not in blocks, f"duplicate block {block_id}")
            blocks[block_id] = dict(block_id=block_id, case_id=case_id, deadline_ms=ms, seed=seed,
                                    arms=list(ARMS if baseline_first else ARMS[::-1]),
                                    launch_rotation=len(blocks) % 8, portfolio_rotation=0)
    return blocks


def deadline_journals(directory, allow_incomplete):
    trial_path, ledger_path = directory / "trials.jsonl", directory / "ledger.jsonl"
    if allow_incomplete:
        # The ledger append brackets its trial appends. Retry if it changes while taking the snapshot.
        for _ in range(5):
            ledger = ledger_path.read_bytes() if ledger_path.is_file() else b""
            trials = trial_path.read_bytes() if trial_path.is_file() else b""
            if ledger == (ledger_path.read_bytes() if ledger_path.is_file() else b""):
                break
        else:
            raise ValueError("ledger changed while taking a snapshot")
    else:
        ledger, trials = ledger_path.read_bytes(), trial_path.read_bytes()
    return records(trials, trial_path, allow_incomplete), records(ledger, ledger_path, allow_incomplete)


def confirmation_cases(manifest, root):
    require(manifest["provenance"] == PROVENANCE, "confirmation provenance differs from the pinned manifests")
    for name, checksum in PROVENANCE.items():
        checked_hash(local_path(root, name), checksum)
    with (root / PUBLIC_PROVENANCE).open(newline="") as stream:
        public = [row for row in csv.DictReader(stream) if row["set"] == "X" and row["split"] == "independent"
                  and row["routine"] == "0"]
    expected = []
    for low, high in ((100, 249), (250, 499), (500, 749), (750, 1000)):
        pool = sorted((row for row in public if low <= int(row["customers"]) <= high), key=lambda row: row["sha256"])
        for rank, row in enumerate(pool[8:14], 9):
            name = row["instance"]
            fleet = int(PUBLIC_CASE.fullmatch(name)[2])
            for suffix, group, k, deadlines in (("", "public-x", fleet, [1000, 5000]),
                                                ("-k-plus-one", "public-x-k-plus-one", fleet + 1, [1000])):
                expected.append((name + suffix, group, k, deadlines, rank, row["sha256"], "at-most", "cold", True))
    fields = ("id", "group", "k", "deadlines_ms", "public_hash_rank", "instance_sha256", "fleet", "start", "rounding")
    observed = manifest["cases"][:2 * RESERVED_CASES]
    require(len(expected) == 2 * RESERVED_CASES and [tuple(case[field] for field in fields) for case in observed] == expected,
            "confirmation public cases, ranks, fleet, or deadlines differ from the reserved workload")
    prior = json_record((root / PRIOR_PROVENANCE).read_bytes())
    recurring = [case for case in prior["cases"] if case["group"] in {"synthetic", "larger-recurring"}]
    require(manifest["cases"][2 * RESERVED_CASES:] == recurring and manifest["history"] == prior["history"],
            "confirmation recurring cases or previous histories differ from the prior release")


def read_deadline(directory, *, allow_incomplete=False):
    directory = directory.resolve()
    path = directory / "settings.json"
    settings = json_record(path.read_bytes())
    prepared = json_record((directory / "prepared.json").read_bytes())
    checked_hash(path, prepared["settings_sha256"])
    require(settings["schema"] == 1 and settings["protocol"] == "repair8-deadlines-v1"
            and settings["order_policy"] == "balanced-ab-ba-v1", "unsupported repair deadline protocol")
    require(tuple(settings["arms"]) == ARMS, "deadline evidence needs exactly the two independent solver builds")
    allocation(settings["cpu_mask"])
    quota = settings["hardware"].get("effective_quota_cpus")
    require(settings["hardware"]["cpu_mask"] == settings["cpu_mask"] and (quota is None or quota >= 8),
            "recorded hardware cannot provide the eight-CPU allocation")
    require(settings["launch_reserve_ms"] == 4 and settings["restarts"] == 8 and uint(settings["order_seed"]),
            "deadline reserve, restart cap or order seed differs from protocol")
    require(settings["solver_configuration"] == dict(I8_CONFIG, profile=settings["profile"]),
            "deadline solver configuration differs from independent EN")
    manifest_path = local_path(directory, settings["manifest_path"])
    checked_hash(manifest_path, settings["manifest_sha256"])
    manifest = json_record(manifest_path.read_bytes())
    require(manifest["schema"] == 1 and manifest["phase"] == settings["phase"], "deadline manifest identity differs")
    cases = {case["id"]: case for case in manifest["cases"]}
    require(cases and len(cases) == len(manifest["cases"]), "missing or duplicated cases")
    blocks = ordered_blocks(manifest, settings.get("filters", {}), settings["order_seed"])
    if manifest["phase"] == "confirmation":
        confirmation_cases(manifest, manifest_path.parent)
        require(len(blocks) == DEADLINE_BLOCKS and tuple(manifest["seeds"]) == SEEDS and not settings["profile"]
                and not any(settings.get("filters", {}).values()), "confirmation must run all reserved deadline blocks")
    require(list(blocks.values()) == settings["blocks"], "frozen deadline blocks differ from workload and randomized order")
    trials, ledger = deadline_journals(directory, allow_incomplete)
    complete, finished, interrupted = oracle.reconcile(settings, cases, blocks, trials, ledger)
    require(allow_incomplete or len(finished) == len(blocks),
            f"incomplete deadline evidence: {len(finished)}/{len(blocks)} blocks completed")
    return oracle.Run(directory, settings, manifest_path, manifest, cases, blocks, trials, complete, finished, interrupted)


def audit_deadline(run):
    for name in ("reference", "candidate", "checker"):
        local_path(run.directory, run.settings[f"{name}_path"])
    root = run.manifest_path.parent
    for history in run.workload.get("history", []):
        model = local_path(root, history["instance"])
        route = local_path(root, history["routes"])
        checked_hash(model, history["instance_sha256"])
        checked_hash(route, history["sha256"])
        oracle.check_routes(route.read_bytes(), *oracle.load_problem(model, history))
    for trial in run.all_trials:
        build = "reference" if trial["arm"] == "baseline" else "candidate"
        require(trial["solver_sha256"] == run.settings[f"{build}_sha256"],
                f"{trial['trial_id']}: solver binary drifted")
        require(len(trial["workers"]) == 1, f"{trial['trial_id']}: expected one native I8 solver process")
        worker = trial["workers"][0]
        cmd = worker["command"]
        if cmd is not None:
            flags = ("--threads", "--strategy", "--selector", "--restarts", "--time-ms", "--seed")
            expected = ("8", "independent", "en", "8", str(worker["budget_ms"]), str(trial["seed"]))
            require(all(cmd.count(flag) == 1 and cmd[cmd.index(flag) + 1] == value
                        for flag, value in zip(flags, expected))
                    and ("--parallel-profile" in cmd) == run.settings["profile"],
                    f"{trial['trial_id']}: effective solver arguments drifted")
        if trial["status"] != "fatal" and not worker["parent_killed"] and worker["exit_code"] is not None:
            document = json_record(local_path(run.directory, worker["stats_path"]).read_bytes())
            expected = dict(I8_CONFIG, profile=run.settings["profile"], master_seed=trial["seed"],
                            rounded=trial["case"]["rounding"], routes=trial["case"]["k"],
                            fleet="at_most" if trial["case"]["fleet"] == "at-most" else "exact",
                            previous_provided=bool(trial["case"]["previous"]), budget={"time_ms": worker["budget_ms"]})
            status = {0: "feasible", 3: "no_feasible_found", 4: "proven_infeasible"}[worker["exit_code"]]
            require(document["configuration"] == expected and document["status"] == status
                    and document["schema"] == 1 and document["error"] is None
                    and [(w["worker_id"], w["seed"], w["selector"]) for w in document["workers"]]
                    == [(index, seed, "en") for index, seed in enumerate(trial["worker_seeds"])],
                    f"{trial['trial_id']}: native settings, status or worker seeds differ from frozen run")
    return oracle.audit(run)


def fixed_key(row):
    return row["instance"], row["seed"], row["rep"]


def work_sha(stats):
    vector = [[worker[key] for key in FIXED_WORK_FIELDS] for worker in stats["workers"]]
    return hashlib.sha256(json.dumps(vector, separators=(",", ":")).encode()).hexdigest()


@dataclass
class FixedRun:
    directory: Path
    settings: dict
    pairs: dict
    expected: set

    @property
    def missing(self):
        return self.expected - self.pairs.keys()


def validate_fixed_row(row, settings):
    case = settings["cases"][row["instance"]]
    require(row["iterations"] == case["iterations"] and row["instance_sha256"] == case["instance_sha256"],
            "fixed-work case identity changed")
    arm = row["arm"]
    require(row["binary_sha256"] == settings["binaries"][arm], "fixed-work solver identity changed")
    require(type(row["status"]) is int and row["status"] in {0, 3} and finite(row["elapsed_ms"])
            and row["elapsed_ms"] > 0 and row["profile"] is (row["rep"] == settings["reps"]),
            "invalid fixed-work exit, mode or elapsed time")
    stats = row["stats"]
    conf = stats["configuration"]
    expected = dict(I8_CONFIG, master_seed=row["seed"], profile=row["profile"],
                    budget={"iterations_per_worker": row["iterations"]}, rounded=True, fleet="at_most",
                    previous_provided=False, routes=int(PUBLIC_CASE.fullmatch(row["instance"])[2]))
    require(conf == expected and stats["schema"] == 1 and stats["error"] is None,
            "fixed-work solver configuration or error state drifted")
    workers = stats["workers"]
    require([(worker["worker_id"], worker["selector"]) for worker in workers] == [(i, "en") for i in range(8)],
            "missing or unordered fixed-work EN workers")
    oracle.validate_seed_schedule({"worker_seeds": [w["seed"] for w in workers], "seed": row["seed"],
                                   "arm": arm, "launch_order": [0]}, {"launch_rotation": 0})
    require(all(uint(w["iterations"]) and w["iterations"] <= row["iterations"] for w in workers),
            "fixed-work worker exceeded its iteration budget")
    require(row["work_sha256"] == work_sha(stats), "fixed-work signature differs from recorded worker counters")
    require(stats["status"] == ("feasible" if row["status"] == 0 else "no_feasible_found"),
            "fixed-work status contradicts solver diagnostics")


def read_fixed(directory, *, allow_incomplete=False):
    directory = directory.resolve()
    settings = json_record((directory / "settings.json").read_bytes())
    allocation(settings["cpus"])
    require(set(settings["binaries"]) == {"baseline", "candidate", "checker"}, "invalid fixed-work binaries")
    seeds = settings["seeds"]
    require(seeds and len(set(seeds)) == len(seeds) and all(uint(seed) for seed in seeds), "invalid fixed-work seeds")
    reps = settings["reps"]
    require(uint(reps) and reps >= 1, "invalid fixed-work repeat count")
    cases = settings["cases"]
    require(cases and all(PUBLIC_CASE.fullmatch(name) and uint(case["iterations"]) for name, case in cases.items()),
            "invalid fixed-work case, fleet or iteration count")
    schedule = [[name, seed, rep, list(ARMS if (i + rep + index) % 2 == 0 else ARMS[::-1])]
                for index, name in enumerate(sorted(cases)) for rep in range(reps + 1) for i, seed in enumerate(seeds)]
    random.Random(53016).shuffle(schedule)
    schedule_path = directory / "schedule.json"
    require(json_record(schedule_path.read_bytes()) == schedule, "recorded fixed-work schedule or arm order changed")
    expected = {(name, seed, rep): arms for name, seed, rep, arms in schedule}
    pairs = {}
    for path in sorted((directory / "pairs").glob("*.json")):
        rows = json_record(path.read_bytes())
        require(type(rows) is list and len(rows) == 2 and set(row["arm"] for row in rows) == set(ARMS),
                f"{path}: incomplete or invalid fixed-work pair")
        key = fixed_key(rows[0])
        require(key in expected and key not in pairs and fixed_key(rows[1]) == key
                and [row["arm"] for row in rows] == expected[key], f"{path}: duplicate, unknown or out-of-order pair")
        try:
            for row in rows:
                validate_fixed_row(row, settings)
        except (ValueError, KeyError, TypeError) as error:
            raise ValueError(f"{path}: {error}") from error
        pairs[key] = {row["arm"]: row for row in rows}
    if not allow_incomplete:
        require(set(pairs) == set(expected), f"incomplete fixed-work evidence: {len(pairs)}/{len(expected)} pairs completed")
        output = directory / "rows.jsonl"
        rows = records(output.read_bytes(), output)
        from_pairs = [pairs[key][arm] for key, order in expected.items() for arm in order]
        require(rows == from_pairs, "fixed-work rows differ from committed pair records or schedule order")
    return FixedRun(directory, settings, pairs, set(expected))


def fixed_mismatches(run):
    signatures = defaultdict(set)
    mismatches = []
    for key, pair in sorted(run.pairs.items()):
        left, right = (pair[arm] for arm in ARMS)
        signature = lambda row: (row["status"], row["work_sha256"], row["route_sha256"])
        signatures[key[:2]].update((signature(left), signature(right)))
        if signature(left) != signature(right):
            mismatches.append(dict(instance=key[0], seed=key[1], rep=key[2], kind="build"))
    for (name, seed), values in sorted(signatures.items()):
        if len(values) > 1:
            mismatches.append(dict(instance=name, seed=seed, rep=None, kind="work-varies-across-builds-or-repeats"))
    return mismatches


def audit_fixed(run):
    for name, checksum in run.settings["binaries"].items():
        checked_hash(run.directory / "bin" / name, checksum)
    problems = {}
    for name, case in run.settings["cases"].items():
        path = local_path(run.directory, f"instances/{name}.vrp")
        checked_hash(path, case["instance_sha256"])
        problems[name] = oracle.load_problem(path, {"fleet": "at-most", "rounding": True,
                                                    "k": int(PUBLIC_CASE.fullmatch(name)[2])})
    routes, used_files, statuses = 0, set(), Counter()
    for pair in run.pairs.values():
        for row in pair.values():
            path = local_path(run.directory, row["route_file"])
            require(path not in used_files, f"{path}: duplicate final route artifact")
            used_files.add(path)
            checked_hash(path, row["route_sha256"])
            statuses[row["arm"], row["status"]] += 1
            if row["status"] == 0:
                cost, _, _ = oracle.check_routes(path.read_bytes(), *problems[row["instance"]])
                require(cost == row["stats"]["winner"]["cost"], f"{path}: checked route disagrees with winner")
                routes += 1
            else:
                require(path.stat().st_size == 0 and row["stats"]["winner"] is None,
                        f"{path}: no-plan result retains a route")
    return dict(pairs=len(run.pairs), missing_pairs=len(run.missing), routes=routes,
                statuses={f"{arm}:{code}": n for (arm, code), n in sorted(statuses.items())},
                mismatches=fixed_mismatches(run))


def same_experiment(deadline, fixed):
    binary_hashes = {"baseline": deadline.settings["reference_sha256"], "candidate": deadline.settings["candidate_sha256"],
                     "checker": deadline.settings["checker_sha256"]}
    inputs = {case["id"]: case["instance_sha256"] for case in deadline.cases.values() if case["group"] == "public-x"}
    return (binary_hashes == fixed.settings["binaries"] and deadline.settings["cpu_mask"] == fixed.settings["cpus"]
            and {name: case["instance_sha256"] for name, case in fixed.settings["cases"].items()} == inputs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("deadline", type=Path, nargs="?")
    parser.add_argument("--fixed", type=Path)
    parser.add_argument("--allow-incomplete", action="store_true")
    args = parser.parse_args()
    if args.deadline is None and args.fixed is None:
        parser.error("provide a deadline directory, --fixed directory, or both")
    result = {}
    try:
        deadline, fixed = None, None
        if args.deadline is not None:
            deadline = read_deadline(args.deadline, allow_incomplete=args.allow_incomplete)
            result["deadline"] = audit_deadline(deadline)
        if args.fixed is not None:
            fixed = read_fixed(args.fixed, allow_incomplete=args.allow_incomplete)
            result["fixed"] = audit_fixed(fixed)
        if deadline and fixed and deadline.settings["phase"] == "confirmation":
            require(same_experiment(deadline, fixed), "fixed-work and deadline evidence use different binaries, CPUs or public inputs")
    except (KeyError, IndexError, OSError, TypeError, ValueError) as error:
        parser.exit(1, f"audit failed: {error}\n")
    print(json.dumps(result, sort_keys=True))
    return bool(result.get("deadline", {}).get("fatal_trial_ids") or result.get("fixed", {}).get("mismatches"))


if __name__ == "__main__":
    raise SystemExit(main())
