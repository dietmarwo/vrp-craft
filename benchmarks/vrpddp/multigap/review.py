"""Summarize opportunity and audit every different returned witness."""

import argparse
from collections import defaultdict
import importlib.util
import itertools
import json
import os
from pathlib import Path
import statistics
import time

from screen import append, checked_routes, compact, read, sha


def rows(files):
    for file in files:
        with file.open() as ledger:
            for line in ledger:
                yield json.loads(line)


def audit(args):
    spec = importlib.util.spec_from_file_location("archived_checker", args.checker)
    checker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(checker)
    dictionary = {}
    if args.output.exists():
        for row in rows([args.output]):
            dictionary[row["input_sha256"], row["route_sha256"]] = row["objective"]
    checker_sha = sha(args.checker.read_bytes())
    instance_cache = {}
    with args.output.open("a") as output:
        for row in rows(args.ledger):
            key = (row["input_sha256"], row["output_route_sha256"])
            expected = row["output"]["objective_value"]
            if key in dictionary:
                if dictionary[key] != expected:
                    raise ValueError("same raw witness was attributed two objective values")
                continue
            if key[0] not in instance_cache:
                instance, actual_sha = read(args.panel / row["case"] / "input.json")
                if actual_sha != key[0]:
                    raise ValueError("input digest mismatch")
                instance_cache[key[0]] = instance
            instance = instance_cache[key[0]]
            answer = row["output"]
            if sha(compact(answer["routes"]).encode()) != key[1]:
                raise ValueError("route digest mismatch")
            complete = checked_routes(instance, [r[1:-1] for r in answer["routes"]], expected)
            if complete["routes"] != answer["routes"]:
                raise ValueError("returned route endpoints disagree with the publication witness")
            started = time.perf_counter_ns()
            contract = getattr(checker, "_frontieror_validate_solution_contract", None)
            if contract is not None:
                rejection = contract(complete)
                if rejection is not None:
                    append(output, {"checked": False, "case": row["case"], "answer": complete,
                                    "checker_result": rejection})
                    raise ValueError(f"{row['case']} publication schema rejected")
            result = checker.check_feasibility(instance, complete)
            elapsed = time.perf_counter_ns() - started
            if not (result["feasible"] and
                    result["computed_objective_value"] == result["reported_objective_value"] == expected):
                append(output, {"checked": False, "case": row["case"], "answer": complete,
                                "checker_result": result})
                raise ValueError(f"{row['case']} {row['arm']}: {result}")
            dictionary[key] = expected
            append(output, {
                "case": row["case"], "input_sha256": key[0], "route_sha256": key[1],
                "checked": True, "objective": expected, "wall_ns": elapsed,
                "checker_sha256": checker_sha, "cpu": sorted(os.sched_getaffinity(0)),
            })
    print(f"{len(dictionary)} distinct raw witnesses passed")


def gain(before, after):
    return 100 * (before - after) / before if before else 0


def metrics(values):
    if not values:
        return None
    gains = list(values.values())
    return {
        "inputs": len(gains), "mean_pct": statistics.mean(gains),
        "median_pct": statistics.median(gains),
        "mean_drop_best_pct": statistics.mean(sorted(gains)[:-1]) if len(gains) > 1 else None,
        "wins": sum(g > 0 for g in gains), "ties": sum(g == 0 for g in gains),
        "losses": sum(g < 0 for g in gains), "worst_pct": min(gains),
    }


def summarize(args):
    groups = defaultdict(lambda: defaultdict(list))
    dimensions = {}
    pair_candidates = defaultdict(dict)
    for row in rows(args.ledger):
        key = (row["method"], row["mode"], row["budget_ms"], row["arm"])
        case = row["case"]
        groups[key][case].append(row)
        dimensions[case] = [row["layout"], row["size"], row["load"]]
        if row["arm"] in ("R1", "R2N"):
            pairkey = (*key[:3], case, row["repeat"])
            pair_candidates[pairkey][row["arm"]] = row

    report, comparisons, nested = {}, {}, {}
    for key, cases in sorted(groups.items()):
        values = {case: statistics.mean(
            gain(r["baseline_cost"], r["output"]["objective_value"]) for r in case_rows
        ) for case, case_rows in cases.items()}
        all_rows = list(itertools.chain.from_iterable(cases.values()))
        group = {**metrics(values), "breakdown": {}, "statuses": dict(
            (status, sum(r["action"] == status for r in all_rows))
            for status in sorted({r["action"] for r in all_rows})),
            "by_case": values,
            "shortening_loss": metrics({case: statistics.mean(
                gain(r["baseline_cost"], r["input_cost"]) * -1 for r in rs)
                for case, rs in cases.items()}),
            "eligible": sum(r.get("eligible", True) for r in all_rows),
            "completed_at_least_one_region": sum(
                r["native"] is not None and r["native"]["regions_completed"] > 0 for r in all_rows),
            "median_wall_ms": statistics.median(r["wall_ns"] for r in all_rows) / 1e6,
            "max_wall_ms": max(r["wall_ns"] for r in all_rows) / 1e6,
            "median_cpu_ms": statistics.median(r["cpu_s"] for r in all_rows) * 1e3,
            "median_validating_ms": statistics.median(r["validation_ns"] for r in all_rows) / 1e6,
            "over_cap": sum(r["method"] == "timed" and r["wall_ns"] > r["budget_ms"] * 1e6 for r in all_rows),
            "median_dp_attempts": statistics.median(
                r["native"]["attempts"] if r["native"] else 0 for r in all_rows),
            "max_table_bytes": max(r["native"]["peak_table_bytes"] if r["native"] else 0 for r in all_rows),
        }
        for i, label in enumerate(("layout", "size", "load")):
            group["breakdown"][label] = {
                dimension: metrics({case: value for case, value in values.items()
                                    if dimensions[case][i] == dimension})
                for dimension in sorted({dims[i] for dims in dimensions.values()})
            }
        key_string = "/".join(map(str, key))
        report[key_string] = group
        baseline_arms = ("R1", "RR", "R0") if key[-1] == "R2" else ("R1",)
        for baseline_arm in baseline_arms:
            if key[-1] == baseline_arm:
                continue
            base = groups.get((*key[:3], baseline_arm), {})
            for case, treatment in cases.items():
                if case in base:
                    result = statistics.mean(x["output"]["objective_value"] for x in treatment)
                    comparator = statistics.mean(x["output"]["objective_value"] for x in base[case])
                    comparisons.setdefault(f"{key_string}_vs_{baseline_arm}", {})[case] = gain(comparator, result)
    for key, entries in pair_candidates.items():
        if set(entries) != {"R1", "R2N"} or any(e["native"] is None for e in entries.values()):
            continue
        by_arm = {arm: {z["rank"]: z for z in e["native"]["regions"] if z["cost"] is not None}
                  for arm, e in entries.items()}
        first, second = by_arm["R1"], by_arm["R2N"]
        group = nested.setdefault("/".join(map(str, key[:3])),
                                  {"common_regions": 0, "strictly_better_regions": 0,
                                   "strictly_better_cases": set()})
        for rank in first.keys() & second.keys():
            a, b = first[rank], second[rank]
            assert all(a[k] == b[k] for k in ("pair", "movable", "fixed"))
            assert all(set(g).issubset(h) for g, h in zip(a["gaps"], b["gaps"]))
            assert b["cost"] <= a["cost"]
            group["common_regions"] += 1
            if b["cost"] < a["cost"]:
                group["strictly_better_regions"] += 1
                group["strictly_better_cases"].add(key[3])

    args.output.write_text(json.dumps({
        "groups": report,
        "comparisons": {key: metrics(values) for key, values in comparisons.items()},
        "nested_same_regions": {
            key: {**record, "strictly_better_cases": sorted(record["strictly_better_cases"])}
            for key, record in nested.items()
        },
    }, indent=2) + "\n")


def control_prefix(args):
    report = {}
    for budget in (50, 200, 500):
        pairs = []
        for case in sorted(p for p in args.panel.iterdir() if p.is_dir()):
            short_path = case / f"short{budget}.stats.json"
            full_path = case / "native.json"
            if not short_path.is_file() or not full_path.is_file():
                continue
            full, _ = read(full_path)
            short, _ = read(short_path)
            full_stats, short_stats = full["stats"], short["stats"]
            full_work, short_work = full_stats["iterations"], short_stats["iterations"]
            work = min(full_work, short_work)

            def events(stats):
                return [(e[0], e[2]) for e in stats["ils_workers"][0]["best_events"] if e[0] <= work]

            pairs.append({
                "case": case.name, "full_iterations": full_work, "short_iterations": short_work,
                "full_cost": full["cost"], "short_cost": short["cost"],
                "common_prefix_matches": events(full_stats) == events(short_stats),
                "paired_cpu": full["cpu"] == short["cpu"],
            })
        report[budget] = {
            "inputs": len(pairs),
            "shorter_runs_more_iterations": sum(r["short_iterations"] > r["full_iterations"] for r in pairs),
            "shorter_runs_better_cost": sum(r["short_cost"] < r["full_cost"] for r in pairs),
            "matches_common_iteration_prefix": sum(r["common_prefix_matches"] for r in pairs),
            "matching_cpu_affinity": sum(r["paired_cpu"] for r in pairs),
            "pairs": pairs,
        }
    args.output.write_text(json.dumps(report, indent=2) + "\n")


def compare_fixed_replays(args):
    keys = ("input_sha256", "incumbent_sha256", "arm", "budget_ms", "seed", "binary_sha256")

    def relevant(ledger):
        for row in rows([ledger]):
            if row["method"] != "fixed" or not row["checked"] or row["native"] is None:
                raise ValueError("fixed-work replay requires complete native records")
            result = {key: value for key, value in row["native"].items() if key != "op_wall_ns"}
            signature = sha(compact(result).encode())
            yield tuple(row[key] for key in keys), row["case"], signature

    baseline = {key: signature for key, _, signature in relevant(args.reference)}
    verified = []
    for key, case, signature in relevant(args.replay):
        if baseline.get(key) != signature:
            raise ValueError(f"fixed-work replay mismatch: {case} {key[2]} {key[3]} ms")
        verified.append({"case": case, "arm": key[2], "work_trace_sha256": signature})
    args.output.write_text(json.dumps({"verified": verified}, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    arch = commands.add_parser("audit")
    arch.add_argument("--checker", type=Path, required=True)
    arch.add_argument("--panel", type=Path, required=True)
    arch.add_argument("--ledger", nargs="+", type=Path, required=True)
    summary = commands.add_parser("summarize")
    summary.add_argument("--ledger", nargs="+", type=Path, required=True)
    controls = commands.add_parser("controls")
    controls.add_argument("--panel", type=Path, required=True)
    fixed = commands.add_parser("compare-fixed")
    fixed.add_argument("--reference", type=Path, required=True)
    fixed.add_argument("--replay", type=Path, required=True)
    for command in (arch, summary, controls, fixed):
        command.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    {"audit": audit, "summarize": summarize, "controls": control_prefix,
     "compare-fixed": compare_fixed_replays}[args.command](args)


if __name__ == "__main__":
    main()
