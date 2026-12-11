#!/usr/bin/env python3
"""Recompute archived public-corpus feasibility and costs from pinned inputs."""

import argparse
from collections import Counter
import csv
import gzip
import hashlib
from itertools import product
import json
from pathlib import Path
import re
import sys
import tarfile

from bench import HERE, ROOT, read_instance, rust_result, verify_routes

POLICIES = {"baseline", "seed", "pfd", "ddd", "en"}
EXTERNAL_SOLVERS = {"java-baseline", "hgs"}
BUDGET = {"X": 30, "AGS": 10}
NATIVE_SEEDS = {17, 31}
EXTERNAL_SEED = 17
HASH = re.compile(r"[0-9a-f]{64}")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique_object(fields):
    result = dict(fields)
    require(len(result) == len(fields), "duplicate JSON key")
    return result


def read_record(path):
    with gzip.open(path, "rt", encoding="utf-8") as stream:
        return json.load(stream, object_pairs_hook=unique_object)


def manifest():
    with (HERE / "manifest.csv").open(newline="", encoding="utf-8") as stream:
        rows = list(csv.DictReader(stream))
    inputs = {row["instance"]: row for row in rows}
    require(len(inputs) == len(rows), "duplicate manifest instance")
    require(Counter(row["set"] for row in rows) == {"X": 100, "AGS": 10}, "wrong manifest coverage")
    for row in rows:
        require(int(row["customers"]) == int(row["dimension"]) - 1, "wrong manifest customer count")
        require(row["distance"] == "EUC_2D rounded to nearest integer", "unsupported manifest metric")
    return inputs


def verify_identity(record, rows, require_tier=True):
    name = record["instance"]
    row = rows[name]
    require(record["instance_sha256"] == row["sha256"], "instance digest differs from manifest")
    if require_tier:
        require(record["set"] == row["set"], "instance tier differs from manifest")
    require(record["bks"] == int(row["bks"]), "BKS differs from manifest")
    require(HASH.fullmatch(record["binary_sha256"]), "invalid binary fingerprint")
    return row


def verify_result(row, data, routes, cost):
    require(type(cost) is int and cost >= 0, "invalid claimed cost")
    require(isinstance(routes, list) and all(
        isinstance(route, list) and all(type(node) is int for node in route)
        for route in routes
    ), "invalid customer route representation")
    coords, demands = data[row["instance"]]
    verify_routes(coords, demands, int(row["capacity"]), routes, cost)


def native_audit(directory, rows, data):
    groups = set()
    binaries = set()
    counts = Counter()
    for path in sorted(directory.glob("*.json.gz")):
        try:
            record = read_record(path)
            row = verify_identity(record, rows)
            instance, seed = row["instance"], record["seed"]
            budget = BUDGET[row["set"]]
            require(type(seed) is int and seed in NATIVE_SEEDS, "unexpected seed")
            require(path.name == f"{instance}.{seed}.{budget}.json.gz", "unexpected filename")
            group = instance, seed
            require(group not in groups, "duplicate native group")
            groups.add(group)
            binaries.add(record["binary_sha256"])
            require(record["split"] == row["split"], "split differs from manifest")
            process = record["process"]
            require(process["returncode"] == 0 and process["timed_out"] is False, "native run did not finish")
            arms = record["arms"]
            require(len(arms) == len(POLICIES) and {arm["selector"] for arm in arms} == POLICIES,
                    "missing or duplicated native policy")
            for arm in arms:
                require(type(arm["iterations"]) is int and arm["iterations"] == budget,
                        "native iteration count differs from budget")
                routes = [[int(node) for node in route.split(",")] for route in arm["routes"].split(";")]
                require(type(arm["vehicles"]) is int and arm["vehicles"] == len(routes), "wrong vehicle count")
                try:
                    verify_result(row, data, routes, arm["cost"])
                except ValueError as error:
                    raise ValueError(f"{arm['selector']}: {error}") from error
                counts[row["set"]] += 1
        except (KeyError, TypeError, ValueError, AttributeError, OSError, EOFError) as error:
            raise ValueError(f"{path}: {error}") from error
    missing = {(name, seed) for name in rows for seed in NATIVE_SEEDS} - groups
    require(not missing, f"missing {len(missing)} native groups including {sorted(missing)[:5]}")
    require(len(binaries) == 1, "native archive mixes binary fingerprints")
    return len(groups), counts


def external_audit(directory, rows, data):
    groups = set()
    counts = Counter()
    binaries = {solver: set() for solver in EXTERNAL_SOLVERS}
    for path in sorted(directory.glob("*.json.gz")):
        try:
            record = read_record(path)
            row = verify_identity(record, rows)
            instance, solver, seed = row["instance"], record["solver"], record["seed"]
            require(solver in EXTERNAL_SOLVERS and type(seed) is int and seed == EXTERNAL_SEED,
                    "unexpected solver or seed")
            require(path.name == f"{instance}-{solver}-{seed}.json.gz", "unexpected filename")
            group = instance, solver
            require(group not in groups, "duplicate external trial")
            groups.add(group)
            binaries[solver].add(record["binary_sha256"])
            budget = BUDGET[row["set"]]
            require(record["unit"] == "outer iterations" and record["budget"] == budget, "wrong external work budget")
            status = record["status"]
            if status == "verified":
                require(record["metrics"]["iterations"] == budget, "wrong external iteration count")
                require(record["returncode"] == 0 and record["timed_out"] is False, "external run did not finish")
                verify_result(row, data, record["routes"], record["cost"])
            else:
                require(status in {"memory_envelope", "timeout", "failed", "no_feasible_found"}, "unknown external status")
                require("routes" not in record and "cost" not in record, "unverified trial claims a result")
                if status != "memory_envelope":
                    require(record["returncode"] != 0 and record["timed_out"] == (status == "timeout"),
                            "external status disagrees with process outcome")
                if status == "no_feasible_found":
                    require(record["returncode"] == 3, "unexpected no-feasible exit code")
            counts[solver, row["set"], status] += 1
        except (KeyError, TypeError, ValueError, AttributeError, OSError, EOFError) as error:
            raise ValueError(f"{path}: {error}") from error
    expected = {(name, solver) for name in rows for solver in EXTERNAL_SOLVERS}
    missing = expected - groups
    require(not missing, f"missing {len(missing)} external trials: {sorted(missing)}")
    require(all(len(digests) == 1 for digests in binaries.values()), "external archive mixes binary fingerprints")
    return len(groups), counts


def expected_pilots(rows):
    routine = sorted(name for name, row in rows.items() if row["routine"] == "1")
    policies = {"rust-" + policy for policy in POLICIES} | EXTERNAL_SOLVERS
    timings = (("iterations", 25), ("time", 1000))
    return {
        "routine": set(product(routine, policies, (0, 1, 2), timings)),
        "rss": set(product(routine, policies, (0,), (timings[0],))),
        "ags-pilot": set(product(
            ("Antwerp1", "Leuven1"),
            ("rust-baseline", "rust-en", "java-baseline", "hgs"),
            (0,), (("time", 10000),)
        )),
        "selector-performance": set(product(
            ("X-n101-k25", "X-n251-k28"),
            {f"{language}-{policy}" for language in ("rust", "java") for policy in POLICIES - {"baseline"}},
            (13, 29), timings
        )),
        "paper-duration-spot": {("X-n101-k25", "rust-en", 41, ("time", 303000))},
    }


def archived_files(path):
    """Stream regular route and record members without writing any files."""
    with tarfile.open(path, "r|gz") as archive:
        for member in archive:
            parts = member.name.split("/")
            if parts[-1] not in {"checked.routes", "record.json"}:
                continue
            require(member.isfile() and len(parts) == 3 and parts[0] == "trials",
                    f"{path}: invalid trial member {member.name}")
            with archive.extractfile(member) as stream:
                yield parts[1], parts[2], stream.read()


def trial_files(path):
    for trial in sorted((path / "trials").iterdir()):
        require(trial.is_dir(), f"{trial}: not a trial directory")
        for filename in ("checked.routes", "record.json"):
            yield trial.name, filename, (trial / filename).read_bytes()


def pilot_result(name, trial, contents, rows, data):
    record = json.loads(contents["record.json"], object_pairs_hook=unique_object)
    row = verify_identity(record, rows, require_tier=False)
    require(record["split"] == row["split"] and record["bks_date"] == row["bks_date"],
            "benchmark metadata differs from manifest")
    profile = "paper-x" if name == "paper-duration-spot" else "routine"
    require(record["profile"] == profile, "unexpected profile")
    require(record["status"] == "verified" and record["returncode"] == 0
            and record["timed_out"] is False, "trial has no verified routes")
    require(re.fullmatch(r"[0-9a-f]{16}", record["run_id"]), "invalid run ID")
    instance, solver, seed = record["instance"], record["solver"], record["seed"]
    mode, budget = record["budget_mode"], record["budget"]
    require(type(seed) is int and type(budget) is int, "invalid seed or budget")
    require(trial == f"{instance}-{mode}-{seed}-{solver}-{record['run_id']}", "unexpected trial directory")
    route_file = contents["checked.routes"]
    require(hashlib.sha256(route_file).hexdigest() == record["routes_sha256"], "route file digest mismatch")
    routes, cost, _ = rust_result(route_file.decode("utf-8"), "")
    require(type(record["cost"]) is int and cost == record["cost"],
            "route file objective differs from trial record")
    require(type(record["vehicles"]) is int and record["vehicles"] == len(routes), "wrong vehicle count")
    verify_result(row, data, routes, cost)
    return instance, solver, seed, (mode, budget)


def pilot_audit(name, files, expected, rows, data):
    pending = {}
    seen_members = set()
    seen_runs = set()
    for trial, filename, contents in files:
        context = f"{name}/trials/{trial}"
        require((trial, filename) not in seen_members, f"{context}: duplicate {filename}")
        seen_members.add((trial, filename))
        entry = pending.setdefault(trial, {})
        entry[filename] = contents
        if len(entry) == 2:
            try:
                key = pilot_result(name, trial, entry, rows, data)
                require(key in expected, f"unexpected scenario {key}")
                require(key not in seen_runs, f"duplicate scenario {key}")
                seen_runs.add(key)
            except (KeyError, TypeError, ValueError, AttributeError) as error:
                raise ValueError(f"{context}: {error}") from error
            del pending[trial]
    require(not pending, f"{name}: {len(pending)} trials lack a record or route file")
    missing = expected - seen_runs
    require(not missing, f"{name}: missing {len(missing)} scenarios including {sorted(missing)[:5]}")
    return len(seen_runs)



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--evidence", type=Path, default=ROOT / "evidence")
    parser.add_argument("--native", type=Path)
    parser.add_argument("--external", type=Path)
    args = parser.parse_args()
    try:
        rows = manifest()
        data = {name: read_instance(row) for name, row in rows.items()}
        native_groups, native = native_audit(args.native or args.evidence / "native-corpus", rows, data)
        print(f"Pinned inputs verified: {len(data)}")
        print(f"Native groups verified: {native_groups}, route sets: {sum(native.values())} "
              f"(X {native['X']}, AGS {native['AGS']})")
        for name, expected in expected_pilots(rows).items():
            if name in {"routine", "rss", "ags-pilot"}:
                files = archived_files(args.evidence / "public-benchmarks" / name / "records.tar.gz")
            else:
                files = trial_files(args.evidence / name)
            print(f"{name} verified route sets: {pilot_audit(name, files, expected, rows, data)}")
        external_groups, external = external_audit(args.external or args.evidence / "external-corpus", rows, data)
        feasible = sum(count for (_, _, status), count in external.items() if status == "verified")
        print(f"External trials audited: {external_groups}, feasible route sets verified: {feasible}")
        for (solver, tier, status), count in sorted(external.items()):
            print(f"  {solver} {tier} {status}: {count}")
    except (KeyError, TypeError, ValueError, AttributeError, OSError, EOFError, tarfile.TarError) as error:
        print(f"Audit failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
