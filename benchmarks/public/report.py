#!/usr/bin/env python3
"""Export paired benchmark rows and instance-clustered bootstrap intervals."""

import argparse
from collections import defaultdict
import csv
import itertools
import json
from pathlib import Path
import random
from statistics import mean

PAIR_KEY = ("profile", "instance", "split", "instance_sha256", "budget_mode",
            "budget", "seed", "cpu", "bks_date", "memory_mib", "clock")
MEASURE = ("cost", "gap_pct", "elapsed_ms", "end_to_end_ms", "search_ms", "iterations_per_s", "peak_rss_kib")
EXCLUDE = {"command"}
FORM = ("profile", "split", "budget_mode", "solver", "reference")
COUNTERS = ("pairs", "paired_instances", "missing_or_invalid", "wins", "ties", "losses")
INTERVAL = ("mean_gap_delta_pp", "gap_ci_low_pp", "gap_ci_high_pp", "elapsed_ratio",
            "solver_time_ratio", "mean_rss_ratio")


def write_csv(path, rows, fields=None):
    if fields is None:
        fields = sorted(set().union(*(row.keys() for row in rows)) - EXCLUDE)
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=fields, extrasaction="ignore", lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def bootstrap(values, n_resamples):
    estimates = list(values)
    observed = mean(estimates)
    if len(estimates) < 2:
        return observed, None, None
    rng = random.Random(20260617)
    samples = sorted(mean(rng.choices(estimates, k=len(estimates))) for _ in range(n_resamples))
    return observed, samples[int(.025 * n_resamples)], samples[int(.975 * n_resamples)]


def compare(rows, references, n_resamples):
    trials = defaultdict(dict)
    for row in rows:
        key = tuple(row[name] for name in PAIR_KEY)
        trial = trials[key]
        if row["solver"] in trial:
            raise ValueError(f"duplicate solver row for paired key {key}; select one run per revision")
        trial[row["solver"]] = row
    pairs = []
    grouped = defaultdict(list)
    for key, trial in sorted(trials.items()):
        for reference in references:
            if reference not in trial:
                continue
            baseline = trial[reference]
            for solver, candidate in sorted(trial.items()):
                if solver == reference:
                    continue
                pair = dict(zip(PAIR_KEY, key))
                pair.update(solver=solver, reference=reference, solver_status=candidate["status"],
                            reference_status=baseline["status"])
                for side, row in (("solver", candidate), ("reference", baseline)):
                    pair[f"{side}_run_id"] = row["run_id"]
                    pair.update((f"{side}_{m}", row.get(m)) for m in MEASURE)
                    pair[f"{side}_rss_method"] = row.get("rss_method", "wait4_harness_child")
                if candidate["status"] == baseline["status"] == "verified":
                    pair["cost_delta"] = candidate["cost"] - baseline["cost"]
                    pair["gap_delta_pp"] = candidate["gap_pct"] - baseline["gap_pct"]
                    for numerator, name in (("elapsed_ms", "elapsed_ratio"),
                                            ("end_to_end_ms", "solver_time_ratio")):
                        if candidate.get(numerator) is not None and baseline.get(numerator):
                            pair[name] = candidate[numerator] / baseline[numerator]
                    if (candidate.get("rss_method") == baseline.get("rss_method") == "wait4_solver_child"
                            and candidate.get("peak_rss_kib") and baseline.get("peak_rss_kib")):
                        pair["rss_ratio"] = candidate["peak_rss_kib"] / baseline["peak_rss_kib"]
                pairs.append(pair)
                grouped[tuple(pair[k] for k in FORM)].append(pair)
    summary = []
    for key, group in sorted(grouped.items()):
        ok = [pair for pair in group if "cost_delta" in pair]
        by_instance = defaultdict(list)
        for pair in ok:
            by_instance[pair["instance"]].append(pair)
        stats = dict(zip(FORM, key))
        stats.update(
            pairs=len(ok),
            paired_instances=len(by_instance),
            missing_or_invalid=len(group) - len(ok),
            wins=sum(p["cost_delta"] < 0 for p in ok),
            ties=sum(p["cost_delta"] == 0 for p in ok),
            losses=sum(p["cost_delta"] > 0 for p in ok),
        )
        if ok:
            estimates = [mean(p["gap_delta_pp"] for p in block) for block in by_instance.values()]
            center, low, high = bootstrap(estimates, n_resamples)
            stats.update(
                mean_gap_delta_pp=center, gap_ci_low_pp=low, gap_ci_high_pp=high,
                elapsed_ratio=mean(p["elapsed_ratio"] for p in ok),
            )
            clocks = [p["solver_time_ratio"] for p in ok if "solver_time_ratio" in p]
            if clocks:
                stats["solver_time_ratio"] = mean(clocks)
            memory = [p["rss_ratio"] for p in ok if "rss_ratio" in p]
            if memory:
                stats["mean_rss_ratio"] = mean(memory)
        summary.append(stats)
    return pairs, summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--reference", action="append", help="pair against this solver; repeatable")
    parser.add_argument("--resamples", type=int, default=10000)
    args = parser.parse_args()
    if args.resamples < 100:
        parser.error("--resamples must be at least 100")
    args.out = args.out or args.run
    args.out.mkdir(parents=True, exist_ok=True)
    records = [json.loads(p.read_text()) for p in sorted(args.run.glob("trials/*/record.json"))]
    if not records:
        raise ValueError("no records found")
    references = args.reference or ["rust-baseline"]
    raw = args.out / "raw.csv"
    write_csv(raw, records)
    pairs, summary = compare(records, references, args.resamples)
    if not pairs:
        raise ValueError("no solver pairs found for selected reference")
    write_csv(args.out / "pairs.csv", pairs)
    write_csv(args.out / "summary.csv", summary, (*FORM, *COUNTERS, *INTERVAL))
    for key, group in itertools.groupby(summary, lambda row: (row["split"], row["budget_mode"])):
        print(f"{key[0]} {key[1]}")
        for row in group:
            print(f"  {row['solver']} vs {row['reference']}: "
                  f"{row['wins']}/{row['ties']}/{row['losses']} W/T/L; "
                  f"{row['missing_or_invalid']} unavailable")
    print(f"{len(records)} raw runs, {len(pairs)} paired rows")


if __name__ == "__main__":
    main()
