#!/usr/bin/env python3
"""Report matched fixed-work speed and equal-deadline quality for native repair builds."""

import argparse
from collections import Counter, defaultdict
import csv
from functools import lru_cache
import json
import math
from pathlib import Path
import random
from statistics import mean, median

from audit import (ARMS, DEADLINE_BLOCKS, FIXED_REPS, PUBLIC_CASE, RESERVED_CASES, SEEDS, finite, fixed_mismatches,
                   json_record, read_deadline, read_fixed, require, same_experiment)


BOOTSTRAP_SEED = 63011
DRAWS = 10_000
CELL = ("workload", "stratum", "fleet", "start", "deadline_ms")
PRIMARY = ("public-x", "all", "at-most", "cold", 1000)
TIMINGS = ("initial_repair_ms", "search_repair_ms", "repair_ms")


def percentile(values, fraction):
    values = sorted(values)
    if not values:
        return None
    position = (len(values) - 1) * fraction
    lower = int(position)
    return values[lower] + (values[math.ceil(position)] - values[lower]) * (position - lower)


@lru_cache(maxsize=24)
def bootstrap_draws(n):
    rng = random.Random(BOOTSTRAP_SEED)
    return [rng.choices(range(n), k=n) for _ in range(DRAWS)]


def interval(clusters, transform=float):
    """Draw entire instances or series and keep their already paired members together."""
    values = [(sum(members), len(members)) for _, members in sorted(clusters.items()) if members]
    if len(values) < 2:
        return None, None
    samples = []
    for draw in bootstrap_draws(len(values)):
        total, size = 0, 0
        for index in draw:
            value, n = values[index]
            total += value
            size += n
        samples.append(total / size)
    samples.sort()
    return transform(samples[249]), transform(samples[9749])


def ratio_summary(by_case):
    values = list(by_case.values())
    ratio = math.exp(mean(values)) if values else None
    low, high = interval({key: [value] for key, value in by_case.items()}, math.exp)
    return dict(cases=len(values), ratio=ratio, ratio_lo=low, ratio_hi=high,
                reduction_pct=100 * (1 - ratio) if ratio is not None else None,
                speedup=1 / ratio if ratio else None)


def active(row):
    return any(w["iterations"] > 0 for w in row["stats"]["workers"])


def customer_band(customers):
    for lower, upper in ((100, 249), (250, 499), (500, 749), (750, 1000)):
        if lower <= customers <= upper:
            return f"{lower}-{upper}"
    return "outside reserved bands"


def repair_time(row):
    workers = row["stats"]["workers"]
    times = {field: sum(worker[field] for worker in workers) for field in TIMINGS}
    require(all(finite(worker[field]) and worker[field] >= 0 for worker in workers for field in TIMINGS),
            f"{row['instance']}: invalid repair timing")
    # The diagnostics serialize each timer separately to 0.001 ms.
    require(abs(times["initial_repair_ms"] + times["search_repair_ms"] - times["repair_ms"]) <= .002 * len(workers),
            f"{row['instance']}: initial and search repair timers do not reconcile")
    times["repair_ms"] = times["initial_repair_ms"] + times["search_repair_ms"]
    return times


def fixed_statistics(run):
    mismatches = fixed_mismatches(run)
    unequal = {(row["instance"], row["seed"]) for row in mismatches}
    by_seed = defaultdict(list)
    raw = []
    attribution = []
    for (name, seed, rep), pair in sorted(run.pairs.items()):
        baseline, candidate = (pair[arm] for arm in ARMS)
        matched = (name, seed) not in unequal
        profiled = baseline["profile"]
        row = dict(instance=name, seed=seed, rep=rep, profile=profiled, matched=matched,
                   baseline_status=baseline["status"], candidate_status=candidate["status"],
                   baseline_ms=baseline["elapsed_ms"], candidate_ms=candidate["elapsed_ms"],
                   elapsed_ratio=candidate["elapsed_ms"] / baseline["elapsed_ms"] if matched else None,
                   baseline_ails=active(baseline), candidate_ails=active(candidate))
        raw.append(row)
        if profiled:
            times = {arm: repair_time(pair[arm]) for arm in ARMS}
            profile_row = dict(row)
            for arm in ARMS:
                workers = pair[arm]["stats"]["workers"]
                for field, value in times[arm].items():
                    profile_row[f"{arm}_{field}"] = value
                for field in ("construction_attempts", "repairs", "failed_repairs", "accepted_moves",
                              "completed_iterations"):
                    profile_row[f"{arm}_{field}"] = sum(w.get(field, 0) for w in workers)
                profile_row[f"{arm}_completed_iterations_per_second"] = (
                    1000 * profile_row[f"{arm}_completed_iterations"] / pair[arm]["elapsed_ms"])
                profile_row[f"{arm}_first_checked_ms"] = min(
                    (w["first_checked_ms"] for w in workers if finite(w.get("first_checked_ms"))), default=None)
            for field in TIMINGS:
                left, right = (times[arm][field] for arm in ARMS)
                profile_row[f"{field}_ratio"] = right / left if matched and min(left, right) > 0 else None
                profile_row[f"{field}_zero"] = "both" if max(left, right) == 0 else (
                    "baseline" if left == 0 else "candidate" if right == 0 else "")
            attribution.append(profile_row)
        else:
            by_seed[name, seed].append(row)

    active_seeds = set()
    seeds = []
    for name in sorted(run.settings["cases"]):
        for seed in run.settings["seeds"]:
            rows = by_seed[name, seed]
            completed = len(rows) == run.settings["reps"]
            matched = completed and all(row["matched"] for row in rows)
            search = matched and all(row["baseline_ails"] and row["candidate_ails"] for row in rows)
            if search:
                active_seeds.add((name, seed))
            seeds.append(dict(instance=name, seed=seed, repeats=len(rows), matched=matched, search_active=search,
                              baseline_feasible=sum(row["baseline_status"] == 0 for row in rows),
                              candidate_feasible=sum(row["candidate_status"] == 0 for row in rows),
                              elapsed_ratio=median(row["elapsed_ratio"] for row in rows) if matched else None,
                              repeats_slower_5pct=sum((row["elapsed_ratio"] or 0) > 1.05 for row in rows)))
    all_cases, active_cases = {}, {}
    attribution_cases = {field: {} for field in TIMINGS}
    detail = []
    for name, case in sorted(run.settings["cases"].items()):
        customers = int(PUBLIC_CASE.fullmatch(name)[1]) - 1
        eligible = [row for row in seeds if row["instance"] == name and row["matched"]]
        search = [row["elapsed_ratio"] for row in eligible if row["search_active"]]
        complete_ratios = [row["elapsed_ratio"] for row in eligible]
        entry = dict(instance=name, customers=customers, size_band=customer_band(customers),
                     iterations=case["iterations"], matched_seeds=len(eligible), active_seeds=len(search),
                     qualifying_search_case=len(search) >= 3,
                     fixed_feasible_seeds=sum(row["baseline_feasible"] > 0 for row in eligible),
                     repeatable_slow_seeds=sum(row["repeats_slower_5pct"] > run.settings["reps"] / 2 for row in eligible))
        if complete_ratios:
            all_cases[name] = mean(map(math.log, complete_ratios))
        if len(search) >= 3:
            active_cases[name] = mean(map(math.log, search))
        entry["all_elapsed_ratio"] = math.exp(all_cases[name]) if name in all_cases else None
        entry["search_elapsed_ratio"] = math.exp(active_cases[name]) if name in active_cases else None
        for field in TIMINGS:
            ratios = [row[f"{field}_ratio"] for row in attribution if row["instance"] == name
                      and (name, row["seed"]) in active_seeds and row[f"{field}_ratio"] is not None]
            if name in active_cases and ratios:
                attribution_cases[field][name] = mean(map(math.log, ratios))
            entry[f"{field}_seeds"] = len(ratios)
            entry[f"{field}_ratio"] = math.exp(mean(map(math.log, ratios))) if ratios else None
        detail.append(entry)
    def summarize(names):
        return dict(all_case_elapsed=ratio_summary({name: value for name, value in all_cases.items() if name in names}),
                    search_active_elapsed=ratio_summary({name: value for name, value in active_cases.items() if name in names}),
                    repair={field: ratio_summary({name: value for name, value in rows.items() if name in names})
                            for field, rows in attribution_cases.items()})

    bands = defaultdict(set)
    for row in detail:
        bands[row["size_band"]].add(row["instance"])
    comparison = dict(**summarize(set(run.settings["cases"])), by_size_band={key: summarize(names) for key, names in bands.items()},
                      repair_zero_pairs={field: dict(Counter(row[f"{field}_zero"] for row in attribution
                                                            if row[f"{field}_zero"])) for field in TIMINGS},
                      expected_pairs=len(run.expected), completed_pairs=len(run.pairs),
                      expected_search_cases=RESERVED_CASES, supported_search_cases=len(active_cases),
                      repeatable_fixed_slowdowns=[row["instance"] for row in detail
                                                  if (row["all_elapsed_ratio"] or 0) > 1.05 and row["repeatable_slow_seeds"]],
                      status_counts=dict(Counter(f"{r['arm']}:{r['status']}" for pair in run.pairs.values()
                                                 for r in pair.values())), mismatches=mismatches)
    return comparison, detail, seeds, raw, attribution


def deadline_status(trial):
    if trial["status"] != "no_plan":
        return trial["status"]
    return "interrupted" if trial["cutoff_reached"] else "exhausted"


def summary_stats(row, field, values):
    values = [value for value in values if finite(value)]
    row[f"{field}_n"] = len(values)
    row[f"{field}_p50"] = percentile(values, .5)
    row[f"{field}_p95"] = percentile(values, .95)
    row[f"{field}_max"] = max(values, default=None)


def outcome_pairs(group):
    counts = Counter()
    daily = {}
    losses = []
    for baseline, candidate in group:
        case = baseline["case"]
        day = daily.setdefault(case["id"], dict(case_id=case["id"], series=case["series"], stratum=case["stratum"],
                                               fleet_n=case["k"], paired_deltas=[], percent=[], zero_reference=[],
                                               baseline_feasible=0, candidate_feasible=0, joint=0, pairs=0))
        day["pairs"] += 1
        if "fatal" in (baseline["status"], candidate["status"]):
            counts["invalid"] += 1
            continue
        left, right = (row["status"] == "feasible" for row in (baseline, candidate))
        day["baseline_feasible"] += left
        day["candidate_feasible"] += right
        day["paired_deltas"].append(100 * (right - left))
        if left and right:
            counts["joint"] += 1
            day["joint"] += 1
            reference, challenger = baseline["best_cost"], candidate["best_cost"]
            change = reference - challenger
            counts["win" if change > 0 else "loss" if change < 0 else "tie"] += 1
            if reference == 0:
                counts["zero_reference"] += 1
                day["zero_reference"].append(change)
            else:
                day["percent"].append(100 * change / reference)
        else:
            counts["baseline_only" if left else "candidate_only" if right else "both_failed"] += 1
            if left:
                losses.append(dict(case_id=case["id"], series=case["series"], seed=baseline["seed"],
                                   stratum=case["stratum"], fleet_n=case["k"], baseline_cost=baseline["best_cost"],
                                   candidate_status=deadline_status(candidate), candidate_reason=candidate["reason"]))
    measures = ("paired_deltas", "percent", "zero_reference")
    pooled = {field: defaultdict(list) for field in measures}
    for case_id, row in sorted(daily.items()):
        cluster = row["series"] or case_id
        for field in measures:
            values = row.pop(field)
            row[f"{field}_mean"] = mean(values) if values else None
            row[f"{field}_n"] = len(values)
            row[f"{field}_min"] = min(values, default=None)
            if values:
                pooled[field][cluster].append(row[f"{field}_mean"])
    output = dict(pairs=len(group), cases=len(daily), **{
        field: counts[field] for field in ("joint", "baseline_only", "candidate_only", "both_failed", "invalid",
                                           "win", "tie", "loss", "zero_reference")})
    output["complete_case_losses"] = sum(row["baseline_feasible"] > 0 and row["candidate_feasible"] == 0
                                         for row in daily.values())
    for field in measures:
        clusters = pooled[field]
        values = [value for group in clusters.values() for value in group]
        output[f"{field}_mean"] = mean(values) if values else None
        output[f"{field}_median"] = median(values) if values else None
        output[f"{field}_lo"], output[f"{field}_hi"] = interval(clusters)
        output[f"{field}_cases"] = len(values)
        output[f"{field}_min"] = min((row[f"{field}_min"] for row in daily.values()
                                      if row[f"{field}_min"] is not None), default=None)
    series = {}
    for row in daily.values():
        if row["series"]:
            series.setdefault(row["series"], []).append(row)
    series_rows = []
    for name, days in sorted(series.items()):
        item = dict(series=name, days=len(days), pairs=sum(row["pairs"] for row in days),
                    jointly_feasible=sum(row["joint"] for row in days),
                    baseline_feasible=sum(row["baseline_feasible"] for row in days),
                    candidate_feasible=sum(row["candidate_feasible"] for row in days))
        for field in measures:
            observed = [row[f"{field}_mean"] for row in days if row[f"{field}_n"]]
            item[f"{field}_mean"] = mean(observed) if observed else None
        series_rows.append(item)
    return output, list(daily.values()), series_rows, losses


def deadline_statistics(run):
    blocks = defaultdict(dict)
    for row in run.complete_trials:
        blocks[row["block_id"]][row["arm"]] = row
    groups = defaultdict(list)
    for block in blocks.values():
        left, right = (block[arm] for arm in ARMS)
        case = left["case"]
        for stratum in dict.fromkeys(("all", case["stratum"])):
            cell = (case["group"], stratum, case["fleet"], case["start"], left["deadline_ms"])
            groups[cell].append((left, right))
    summary, paired, daily, series, losses, resources = [], [], [], [], [], []
    for cell, group in sorted(groups.items()):
        key = dict(zip(CELL, cell))
        result, case_rows, series_rows, loss_rows = outcome_pairs(group)
        paired.append(dict(key, **result))
        daily.extend(dict(key, **item) for item in case_rows)
        series.extend(dict(key, **item) for item in series_rows)
        if cell[1] == "all":
            losses.extend(dict(key, **item) for item in loss_rows)
        for index, arm in enumerate(ARMS):
            subset = [pair[index] for pair in group]
            counts = Counter(map(deadline_status, subset))
            row = dict(key, arm=arm, trials=len(subset), feasible=counts["feasible"], proofs=counts["proof"],
                       exhausted=counts["exhausted"], interrupted=counts["interrupted"], fatal=counts["fatal"],
                       parent_kill_trials=sum(trial["parent_killed"] for trial in subset))
            for field in ("first_verified_ms", "best_verified_ms", "shutdown_overrun_ms", "elapsed_ms"):
                summary_stats(row, field, [trial[field] for trial in subset])
            summary_stats(row, "capped_first_ms", [trial["first_verified_ms"] if trial["status"] == "feasible"
                                                   else trial["deadline_ms"] for trial in subset if trial["status"] != "fatal"])
            for field in ("peak_pss_kb", "peak_rss_kb", "solver_cpu_seconds", "affinity_verified_threads",
                          "threads_with_cpu_ticks", "max_solver_threads"):
                summary_stats(row, field, [trial["resource"].get(field) for trial in subset])
            for field in ("pss_samples", "rss_samples", "missing_rss_samples", "missing_pss_samples"):
                row[field] = sum(trial["resource"].get(field, 0) for trial in subset)
            summary.append(row)
        comparable = [[trial["resource"].get("peak_pss_kb") for trial in pair]
                      for pair in group if all(row["status"] != "fatal" for row in pair)]
        known = [pair for pair in comparable if all(finite(value) and value > 0 for value in pair)]
        baseline_max, candidate_max = (max((pair[i] for pair in known), default=None) for i in range(len(ARMS)))
        resources.append(dict(key, eligible_pairs=len(comparable), measured_pairs=len(known),
                              missing_pairs=len(comparable) - len(known), baseline_peak_kb=baseline_max,
                              candidate_peak_kb=candidate_max,
                              peak_ratio=candidate_max / baseline_max if baseline_max else None))
    return summary, paired, daily, series, losses, resources


def timer_diagnostics(paths):
    outcomes, workers, regions = [], [], []
    for path in paths:
        report = json_record(path.read_bytes())
        require(report["schema"] == 1 and report["mode"] in {"counters", "timers", "capture"},
                f"{path}: unsupported repair diagnostics")
        timing = report["mode"] == "timers"
        counting = report["mode"] == "counters"
        for worker in report["workers"]:
            base = dict(path=str(path), mode=report["mode"], sample_every=report["sample_every"],
                        worker_id=worker["worker_id"], seed=worker["seed"])
            for site, buckets in {"all": worker["buckets"], **worker["buckets_by_site"]}.items():
                for outcome, bucket in buckets.items():
                    n, elapsed = bucket["sampled"], bucket["elapsed_ns"]
                    outcomes.append(dict(base, site=site, outcome=outcome, calls=bucket["calls"], sampled_calls=n,
                                         timed_calls=n if timing else None, sampled_elapsed_ns=elapsed if timing else None,
                                         ns_per_timed_call=elapsed / n if n and timing else None))
            if timing:
                total = sum(bucket["elapsed_ns"] for bucket in worker["buckets"].values())
                for name, elapsed in dict(worker["regions_ns"], unattributed=worker["unattributed_ns"]).items():
                    regions.append(dict(base, region=name, elapsed_ns=elapsed,
                                        sampled_time_pct=100 * elapsed / total if total else None))
            if counting:
                counters = worker["counters"]
                row = dict(base, warm_bypasses=worker["warm_bypasses"])
                for name, count in counters.items():
                    if isinstance(count, dict):
                        row.update({f"{name}_{category}": n for category, n in count.items()})
                    else:
                        row[name] = count
                hits, misses = counters["insertion_cache_hits"], counters["insertion_cache_misses"]
                moves = counters["accepted_inter"]
                row["cache_hit_fraction"] = hits / (hits + misses) if hits + misses else None
                row["shifted_customers_per_inter_move"] = counters["shifted_customers"] / moves if moves else None
                workers.append(row)
    return outcomes, workers, regions


def gate(test):
    return "inconclusive" if test is None else "pass" if test else "fail"


def qualification(deadline, fixed, control, paired, resources, speed, correctness_passed):
    gates = {}
    primary = next((row for row in paired if tuple(row[key] for key in CELL) == PRIMARY), None)
    full_deadline = bool(deadline and deadline.settings["phase"] == "confirmation" and
                         len(deadline.blocks) == DEADLINE_BLOCKS and not deadline.missing_blocks and
                         tuple(deadline.workload["seeds"]) == SEEDS and not any(deadline.settings.get("filters", {}).values())
                         and primary and primary["cases"] == RESERVED_CASES and primary["pairs"] == 100)
    full_fixed = bool(fixed and len(fixed.settings["cases"]) == RESERVED_CASES and
                      fixed.settings["reps"] == FIXED_REPS and tuple(fixed.settings["seeds"]) == SEEDS and not fixed.missing)
    gates["deadline_population"] = gate(True if full_deadline else None)
    gates["fixed_population"] = gate(True if full_fixed else None)
    fatal = deadline and any(row["status"] == "fatal" for row in deadline.all_trials)
    mismatches = speed.get("mismatches", [])
    identity = None
    if deadline and fixed and deadline.settings["phase"] == "confirmation":
        identity = same_experiment(deadline, fixed)
    gates["matched_identity"] = gate(identity)
    gates["correctness"] = gate(False if fatal or mismatches else True if correctness_passed and identity else None)
    supported = speed.get("supported_search_cases", 0) >= 15
    gates["search_support"] = gate(True if full_fixed and supported else None)
    elapsed = speed.get("search_active_elapsed", {})
    all_elapsed = speed.get("all_case_elapsed", {})
    repair = speed.get("repair", {}).get("repair_ms", {})
    speed_available = full_fixed and supported and not mismatches
    gates["end_to_end_speed"] = gate(elapsed["ratio"] <= .90 and elapsed["ratio_hi"] < 1
                                    if speed_available and elapsed.get("ratio_hi") is not None else None)
    gates["all_case_elapsed"] = gate(all_elapsed["ratio"] <= 1 if full_fixed and not mismatches
                                    and all_elapsed.get("cases") == RESERVED_CASES else None)
    gates["repair_speed"] = gate(repair["ratio"] <= .8 if speed_available and repair.get("ratio") is not None else None)
    gates["primary_feasibility"] = gate(primary["candidate_only"] >= primary["baseline_only"]
                                        and not primary["complete_case_losses"]
                                        if full_deadline and not primary["invalid"] else None)
    gates["primary_cost"] = gate(primary["percent_mean"] >= -.25 and primary["percent_lo"] >= -.50
                                 if full_deadline and not primary["invalid"] and primary["percent_lo"] is not None else None)
    ordinary = lambda row: row["workload"] == "synthetic" and row["stratum"] == "recurring"
    warm = [row for row in paired if ordinary(row) and row["start"] == "warm"]
    gates["ordinary_warm_coverage"] = gate(not any(row["complete_case_losses"] for row in warm)
                                          if full_deadline and warm and not any(row["invalid"] for row in warm) else None)
    latencies = []
    summaries = {tuple(row[key] for key in CELL) + (row["arm"],): row for row in control}
    for cell in sorted({key[:-1] for key in summaries}):
        baseline = summaries.get((*cell, "baseline"))
        candidate = summaries.get((*cell, "candidate"))
        if baseline and candidate and ordinary(baseline):
            a, b = (row["capped_first_ms_p95"] for row in (baseline, candidate))
            maximum = a + max(2, .10 * a) if a is not None else None
            result = gate(b <= maximum if b is not None and maximum is not None and full_deadline else None)
            latencies.append(dict(zip(CELL, cell), baseline_p95_ms=a, candidate_p95_ms=b, limit_ms=maximum, result=result))
    gates["ordinary_latency"] = gate(all(row["result"] == "pass" for row in latencies)
                                    if full_deadline and latencies and all(row["result"] != "inconclusive" for row in latencies)
                                    else None)
    memory = [row for row in resources if row["stratum"] == "all"]
    missing_memory = [dict(zip(CELL, (row[key] for key in CELL))) for row in memory if not row["measured_pairs"]]
    known_memory = [row["peak_ratio"] for row in memory if row["peak_ratio"] is not None]
    gates["matched_peak_pss"] = gate(False if full_deadline and any(ratio > 1.10 for ratio in known_memory) else
                                     True if full_deadline and known_memory and not missing_memory else None)
    sustained_workers = {arm: False for arm in ARMS}
    if deadline:
        for trial in deadline.complete_trials:
            resource = trial["resource"]
            if (trial["status"] != "fatal" and resource["max_solver_threads"] == 8 and
                    resource["threads_with_cpu_ticks"] == 8 and resource["affinity_verified_threads"] == 8):
                sustained_workers[trial["arm"]] = True
    gates["eight_observed_workers"] = gate(all(sustained_workers.values()) if full_deadline else None)
    stability = []
    for cell in sorted({key[:-1] for key in summaries}):
        left, right = (summaries.get((*cell, arm)) for arm in ARMS)
        if left and right and left["stratum"] == "all":
            stability.append(dict(zip(CELL, cell), baseline_parent_kills=left["parent_kill_trials"],
                                  candidate_parent_kills=right["parent_kill_trials"],
                                  baseline_shutdown_p95=left["shutdown_overrun_ms_p95"],
                                  candidate_shutdown_p95=right["shutdown_overrun_ms_p95"]))
    decision = ("merge" if all(value == "pass" for value in gates.values()) else
                "retain baseline" if "fail" in gates.values() else "inconclusive")
    return dict(decision=decision, gates=gates, responsiveness=latencies, stability_review=stability,
                missing_memory_cells=missing_memory, sustained_workers=sustained_workers, primary=primary)


def write_csv(path, rows):
    fields = list(dict.fromkeys(key for row in rows for key in row))
    with path.open("w", newline="", encoding="utf-8") as stream:
        if fields:
            writer = csv.DictWriter(stream, fieldnames=fields)
            writer.writeheader()
            writer.writerows(rows)


def fmt(number, digits=2):
    return "—" if number is None else f"{number:.{digits}f}"


def render(deadline, fixed, summary, speed, decision):
    lines = ["# Eight-thread repair comparison", "", f"**{decision['decision'].capitalize()}**", ""]
    if deadline:
        lines += ["## Checked plans at equal deadlines", "",
                  f"{len(deadline.completed_blocks):,} of {len(deadline.blocks):,} deadline blocks are complete.", "",
                  "| Workload | Fleet | Start | Cutoff (ms) | Build | Feasible / trials | Proof / exhausted / interrupted / fatal | Capped p95 (ms) | Peak PSS (MiB) |",
                  "|---|---|---|---:|---|---:|---:|---:|---:|"]
        for row in summary:
            if row["stratum"] == "all":
                counts = "/".join(str(row[k]) for k in ("proofs", "exhausted", "interrupted", "fatal"))
                pss = row["peak_pss_kb_max"]
                lines.append(f"| {row['workload']} | {row['fleet']} | {row['start']} | {row['deadline_ms']} | {row['arm']} | "
                             f"{row['feasible']}/{row['trials']} | {counts} | {fmt(row['capped_first_ms_p95'])} | "
                             f"{fmt(pss / 1024 if pss is not None else None)} |")
        primary = decision["primary"]
        if primary:
            lines += ["", f"The 1 s at-most-K comparison has {primary['joint']} jointly feasible pairs, "
                      f"{primary['baseline_only']} baseline-only and {primary['candidate_only']} candidate-only pairs, "
                      f"with {primary['both_failed']} failures in both builds. Mean cost saving is {fmt(primary['percent_mean'])}% "
                      f"with a 95% interval of [{fmt(primary['percent_lo'])}%, {fmt(primary['percent_hi'])}%]."]
    if fixed:
        lines += ["", "## Matched fixed work", "",
                  f"{speed['completed_pairs']:,} of {speed['expected_pairs']:,} fixed-work pairs are complete. "
                  f"At least three matched seeds reach AILS on {speed['supported_search_cases']} of the {RESERVED_CASES} reserved instances. "
                  f"The audit records {len(speed['mismatches'])} work or route mismatches.", "",
                  "| Measurement | Cases | Elapsed reduction | Speedup | Ratio with 95% interval |",
                  "|---|---:|---:|---:|---:|"]
        for label, row in (("End to end, all cases", speed["all_case_elapsed"]),
                           ("End to end, search-active cases", speed["search_active_elapsed"]),
                           ("Initial repair", speed["repair"]["initial_repair_ms"]),
                           ("Search repair", speed["repair"]["search_repair_ms"]),
                           ("Combined repair", speed["repair"]["repair_ms"])):
            lines.append(f"| {label} | {row['cases']} | {fmt(row['reduction_pct'])}% | {fmt(row['speedup'])}× | "
                         f"{fmt(row['ratio'], 4)} [{fmt(row['ratio_lo'], 4)}, {fmt(row['ratio_hi'], 4)}] |")
    lines += ["", "## Merge gates", "", "| Gate | Result |", "|---|---|"]
    lines.extend(f"| {name.replace('_', ' ')} | {value} |" for name, value in decision["gates"].items())
    lines += ["", "Intervals use 10,000 paired bootstrap draws with seed 63011. Public draws resample whole instances. "
              "Recurring draws retain every day and seed from each sampled series. Cost savings give every day or instance "
              "with a paired positive reference cost one vote. Fixed-work ratios use the median repetition per seed and "
              "an equal-weight geometric mean across instances. The workload tables preserve K and K+1, start, fleet and deadline.",
              "", "Responsiveness uses small ordinary recurring days and assigns the cutoff to runs without a checked plan. "
              "The memory gate compares matched PSS peaks by workload cell. The CSVs preserve missing measurements, "
              "parent kills, warm paired losses and construction-only cases."]
    return "\n".join(lines) + "\n"


def report(out, deadline=None, fixed=None, *, correctness_passed=False, diagnostic_paths=()):
    summary, costs, days, series, losses, resources = deadline_statistics(deadline) if deadline else ([], [], [], [], [], [])
    speed, cases, seeds, raw, attribution = fixed_statistics(fixed) if fixed else ({}, [], [], [], [])
    decision = qualification(deadline, fixed, summary, costs, resources, speed, correctness_passed)
    out.mkdir(parents=True, exist_ok=True)
    tables = {"deadline-summary": summary, "paired-costs": costs, "paired-cases": days, "paired-series": series,
              "paired-losses": losses, "matched-memory": resources, "fixed-cases": cases, "fixed-seeds": seeds,
              "fixed-pairs": raw, "repair-attribution": attribution}
    if diagnostic_paths:
        outcomes, counters, regions = timer_diagnostics(diagnostic_paths)
        tables.update({"repair-outcome-time": outcomes, "repair-counters": counters, "repair-timer-regions": regions})
    for name, rows in tables.items():
        write_csv(out / (name + ".csv"), rows)
    for name, data in (("fixed-summary", speed), ("gates", decision)):
        (out / (name + ".json")).write_text(json.dumps(data, indent=2, sort_keys=True) + "\n")
    path = out / "results.md"
    path.write_text(render(deadline, fixed, summary, speed, decision), encoding="utf-8")
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("deadline", type=Path, nargs="?")
    parser.add_argument("--fixed", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--correctness-passed", action="store_true", help="record passing offline audit and regressions")
    parser.add_argument("--diagnostics", type=Path, action="append", default=[], help="optional separate repair timer JSON")
    args = parser.parse_args()
    if args.deadline is None and args.fixed is None:
        parser.error("provide a deadline directory, --fixed directory, or both")
    try:
        deadline = read_deadline(args.deadline, allow_incomplete=True) if args.deadline else None
        fixed = read_fixed(args.fixed, allow_incomplete=True) if args.fixed else None
        print(report(args.out, deadline, fixed, correctness_passed=args.correctness_passed,
                     diagnostic_paths=args.diagnostics))
    except (KeyError, IndexError, OSError, TypeError, ValueError) as error:
        parser.exit(1, f"report failed: {error}\n")


if __name__ == "__main__":
    main()
