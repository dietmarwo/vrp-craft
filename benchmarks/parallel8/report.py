#!/usr/bin/env python3
"""Summarize paired eight-CPU trials and evaluate the frozen qualification gates."""

import argparse
from collections import Counter, defaultdict
import csv
from functools import lru_cache
from itertools import combinations
import json
import math
from pathlib import Path
import random
from statistics import mean, median

from audit import finite, json_record, local_path, read_run, require


BOOTSTRAP_SEED = 63001
BOOTSTRAP_DRAWS = 10_000
ARM_ORDER = ("P8", "I8", "D8", "H8", "F8", "C8")
CELL = ("workload", "stratum", "fleet", "start", "deadline_ms")
RESOURCE_FIELDS = ("peak_pss_kb", "peak_rss_kb", "solver_cpu_seconds", "checker_cpu_seconds",
                   "sampler_cpu_ms", "max_solver_threads", "threads_with_cpu_ticks")
WORKER_FIELDS = ("iterations", "completed_iterations", "restarts", "construction_attempts", "accepted_moves",
                 "repairs", "failed_repairs", "selector_calls", "selector_fallbacks", "selector_ms",
                 "construction_ms", "repair_ms", "initial_repair_ms", "search_repair_ms", "check_ms", "initial_local_ms", "local_ms",
                 "first_checked_cost", "first_checked_ms", "best_cost", "best_iteration", "best_checked_ms",
                 "snapshot_lock_ms",
                 "max_stagnant_iterations", "imports", "improving_imports", "import_ms", "coalesced")


def cells(trial):
    case = trial["case"]
    for stratum in dict.fromkeys(("all", case["stratum"])):
        yield (case["group"], stratum, case["fleet"], case["start"], trial["deadline_ms"])


def quantile(values, q):
    if not values:
        return None
    values = sorted(values)
    index = q * (len(values) - 1)
    before = math.floor(index)
    return values[before] + (index - before) * (values[math.ceil(index)] - values[before])


@lru_cache(maxsize=24)
def resamples(size):
    rng = random.Random(BOOTSTRAP_SEED)
    return [rng.choices(range(size), k=size) for _ in range(BOOTSTRAP_DRAWS)]


def interval(clusters):
    values = [(sum(group), len(group)) for group in clusters.values() if group]
    if len(values) < 2:
        return None, None
    estimates = []
    for draw in resamples(len(values)):
        total, n = 0, 0
        for index in draw:
            subtotal, count = values[index]
            total += subtotal
            n += count
        estimates.append(total / n)
    estimates.sort()
    return estimates[249], estimates[9749]


def outcome(trial):
    status = trial["status"]
    cost, first = trial["best_cost"], trial["first_verified_ms"]
    if status == "feasible":
        require(finite(cost) and cost >= 0 and finite(first) and 0 <= first < trial["deadline_ms"],
                f"{trial['trial_id']}: untimely or invalid feasible outcome")
    else:
        require(cost is None and first is None, f"{trial['trial_id']}: infeasible trial claims a plan")
    return status == "feasible"


def statistics(row, field, values):
    values = [value for value in values if finite(value)]
    row[field + "_n"] = len(values)
    row[field + "_p50"] = quantile(values, .5)
    row[field + "_p95"] = quantile(values, .95)
    row[field + "_max"] = max(values, default=None)


def worker_rows(run, trial):
    stats = []
    for process in trial.get("workers", []):
        filename = process.get("stats_path")
        if filename:
            path = local_path(run.directory, filename)
            if path.is_file() and path.stat().st_size:
                try:
                    document = json_record(path.read_bytes())
                except ValueError:
                    if process["parent_killed"]:
                        continue
                    raise
                times = document.get("timings", {})
                observed_stalls = document["configuration"]["profile"] or trial["arm"] == "C8"
                for row in document["workers"]:
                    stats.append({**times, **row, "process_exit_code": process["exit_code"],
                                  "dispatch_search_ms": times.get("search_ms"),
                                  "stall_eligible": row.get("stall_eligible") if observed_stalls else None})
                continue
        if trial["arm"] == "P8":
            # A hard parent cutoff can interrupt a single stderr write at any
            # byte, including inside an otherwise valid numeric counter.
            data = {} if process.get("parent_killed") else dict(process.get("log_fields", {}))
            for field in (*WORKER_FIELDS, "setup_ms", "search_ms", "first_feasible_ms", "end_to_end_ms"):
                number = data.get(field)
                if number is not None and number != "NA":
                    data[field] = float(number) if "." in number or "e" in number.lower() else int(number)
            stats.append(dict(data, worker_id=process["stream_worker"], seed=process["seed"],
                              process_exit_code=process["exit_code"], cpu_seconds=process["cpu_seconds"]))
    for row in stats:
        row.update(worker_start=row.get("start"), trial_id=trial["trial_id"], arm=trial["arm"], case_id=trial["case"]["id"],
                   series=trial["case"]["series"], start=trial["case"]["start"], deadline_ms=trial["deadline_ms"],
                   master_seed=trial["seed"], status=trial["status"])
    return stats


def summaries(trials, workers):
    grouped = defaultdict(list)
    for trial in trials:
        for cell in cells(trial):
            grouped[cell + (trial["arm"],)].append(trial)
    for key, group in sorted(grouped.items()):
        row = dict(zip((*CELL, "arm"), key))
        count = Counter(trial["status"] for trial in group)
        eligible = [trial for trial in group if trial["status"] != "fatal"]
        valid = [trial for trial in eligible if outcome(trial)]
        row.update(trials=len(group), feasible=count["feasible"], no_plan=count["no_plan"], proofs=count["proof"],
                   fatal=count["fatal"], feasible_pct=(100 * count["feasible"] / len(eligible) if eligible else None),
                   parent_kill_trials=sum(bool(trial["parent_killed"]) for trial in group),
                   parent_killed_processes=sum(worker["parent_killed"] for trial in group for worker in trial["workers"]),
                   missing_plans=len(eligible) - len(valid),
                   checked_records=sum(len(trial["verified"]) for trial in valid))
        statistics(row, "first_verified_ms", [trial["first_verified_ms"] for trial in valid])
        statistics(row, "capped_first_ms", [trial["first_verified_ms"] if outcome(trial) else trial["deadline_ms"]
                                            for trial in eligible])
        statistics(row, "last_improvement_ms", [trial["best_verified_ms"] for trial in valid])
        statistics(row, "shutdown_ms", [trial.get("shutdown_overrun_ms") for trial in group])
        winners = Counter(min(trial["verified"], key=lambda event: event["cost"])["source_worker"] for trial in valid)
        row.update({f"worker_{worker}_wins": winners[worker] for worker in range(8)})
        for field in ("checker_elapsed_ms", "max_checker_backlog_ms", "pending_peak", "coalesced"):
            statistics(row, field, [trial["checker"].get(field) for trial in group])
        for field in RESOURCE_FIELDS:
            statistics(row, field, [trial["resource"].get(field) for trial in group])
        for metric in ("rss_samples", "pss_samples", "missing_rss_samples", "missing_pss_samples",
                       "affinity_verified_threads", "affinity_verified_checker_threads"):
            values = [trial["resource"].get(metric) for trial in group]
            if all(type(value) is bool for value in values):
                row[metric] = sum(values)
            else:
                row[metric] = sum(value for value in values if finite(value))
        worker_groups = [workers[trial["trial_id"]] for trial in group]
        for metric in ("setup_ms", "dispatch_search_ms", "search_ms", "selector_ms", "local_ms",
                       "check_ms", "iterations", "max_notification_delay_ms", "publication_ms", "waiting_ms"):
            statistics(row, "worker_" + metric, [worker.get(metric) for trial in worker_groups for worker in trial])
        yield row


def pair_metrics(group):
    counts = Counter()
    by_case = {}
    losses = []
    for candidate, reference in group:
        case = candidate["case"]
        values = by_case.setdefault(case["id"], dict(case_id=case["id"], series=case["series"],
                                                     date=case.get("date"), percent=[], feasibility=[], absolute_zero=[],
                                                     wins=0, ties=0, losses=0, joint=0, candidate_feasible=0,
                                                     reference_feasible=0, candidate_only=0, reference_only=0,
                                                     both_failed=0, invalid=0))
        if "fatal" in (candidate["status"], reference["status"]):
            counts["invalid"] += 1
            values["invalid"] += 1
            continue
        c_ok, r_ok = outcome(candidate), outcome(reference)
        values["candidate_feasible"] += c_ok
        values["reference_feasible"] += r_ok
        values["feasibility"].append(100 * (c_ok - r_ok))
        if not (c_ok and r_ok):
            kind = "candidate_only" if c_ok else "reference_only" if r_ok else "both_failed"
            counts[kind] += 1
            values[kind] += 1
            if r_ok:
                losses.append(dict(case_id=case["id"], series=case["series"], stratum=case["stratum"],
                                   seed=candidate["seed"], candidate_status=candidate["status"],
                                   candidate_reason=candidate.get("reason"), reference_cost=reference["best_cost"],
                                   reference_first_ms=reference["first_verified_ms"]))
            continue
        counts["joint"] += 1
        values["joint"] += 1
        rc, cc = reference["best_cost"], candidate["best_cost"]
        saving = rc - cc
        result = "wins" if saving > 0 else "losses" if saving < 0 else "ties"
        values[result] += 1
        counts[result] += 1
        if rc == 0:
            values["absolute_zero"].append(saving)
            counts["zero_reference"] += 1
        else:
            values["percent"].append(100 * saving / rc)
    result = dict(pairs=len(group), **{name: counts[name] for name in
                  ("joint", "candidate_only", "reference_only", "both_failed", "invalid",
                   "zero_reference", "wins", "ties", "losses")})
    result.update(cases=len(by_case), cases_with_three_joint=sum(row["joint"] >= 3 for row in by_case.values()),
                  complete_instance_losses=sum(row["reference_feasible"] > 0 and row["candidate_feasible"] == 0
                                               for row in by_case.values()))
    cluster_rows = defaultdict(dict)
    case_rows = []
    for case_id, row in sorted(by_case.items()):
        for field in ("percent", "feasibility", "absolute_zero"):
            values = row.pop(field)
            row[field + "_n"] = len(values)
            row[field + "_mean"] = mean(values) if values else None
        cluster_rows[row["series"] or case_id][case_id] = row
        case_rows.append(row)
    series_rows = []
    for cluster, cases in sorted(cluster_rows.items()):
        daily = list(cases.values())
        row = {"cluster": cluster, "cases": len(daily)}
        for field in ("percent", "feasibility", "absolute_zero"):
            values = [day[field + "_mean"] for day in daily if day[field + "_n"]]
            row[field + "_mean"] = mean(values) if values else None
            row[field + "_cases"] = len(values)
        for field in ("wins", "ties", "losses", "joint", "candidate_only", "reference_only", "both_failed", "invalid"):
            row[field] = sum(case[field] for case in daily)
        series_rows.append(row)
    result["clusters"] = len(cluster_rows)
    for field in ("percent", "feasibility", "absolute_zero"):
        clusters = {key: [r[field + "_mean"] for r in cases.values() if r[field + "_n"]]
                    for key, cases in cluster_rows.items()}
        values = [value for group in clusters.values() for value in group]
        result[field + "_cases"] = len(values)
        result[field + "_mean"] = mean(values) if values else None
        result[field + "_median"] = median(values) if values else None
        result[field + "_lo"], result[field + "_hi"] = interval(clusters)
    return result, case_rows, series_rows, losses


def compare(trials):
    pairs = defaultdict(list)
    blocks = defaultdict(dict)
    for trial in trials:
        blocks[trial["block_id"]][trial["arm"]] = trial
    for block in blocks.values():
        for reference, candidate in combinations([arm for arm in ARM_ORDER if arm in block], 2):
            for cell in cells(block[candidate]):
                pairs[cell + (candidate, reference)].append((block[candidate], block[reference]))
    paired, cases, series, losses = [], [], [], []
    for key, group in sorted(pairs.items()):
        row = dict(zip((*CELL, "candidate", "reference"), key))
        metrics, per_case, per_series, paired_losses = pair_metrics(group)
        paired.append(dict(row, **metrics))
        cases.extend(dict(row, **entry) for entry in per_case)
        series.extend(dict(row, **entry) for entry in per_series)
        if row["stratum"] == "all":
            losses.extend(dict(row, **entry) for entry in paired_losses)
    return paired, cases, series, losses


def diagnostics(trials, workers, phase):
    groups = defaultdict(list)
    rows = []
    for trial in trials:
        native = trial["arm"] != "P8"
        data = workers[trial["trial_id"]]
        first_edges = {row["first_checked_edges"] for row in data if row.get("first_checked_edges") is not None}
        after_edges = {row["initial_local_edges"] for row in data if row.get("initial_local_edges") is not None}
        row = dict(trial_id=trial["trial_id"], arm=trial["arm"], case_id=trial["case"]["id"],
                   status=trial["status"], workers_logged=len(data),
                   unique_initial_edge_sets=len(first_edges) if first_edges else None,
                   unique_post_local_edge_sets=len(after_edges) if after_edges else None)
        for field in WORKER_FIELDS:
            values = [w[field] for w in data if finite(w.get(field))]
            row[field + "_total"] = sum(values) if values else None
        stall_flags = [worker.get("stall_eligible") for worker in data]
        stall_known = native and len(stall_flags) == 8 and all(type(flag) is bool for flag in stall_flags)
        row["stall_eligible"] = any(stall_flags) if any(stall_flags) or stall_known else None
        scores = trial["verified"]
        winner = min(scores, key=lambda e: e["cost"], default=None)
        row["observed_winner"] = winner["source_worker"] if winner else None
        improvements = [worker["initial_local_cost"] - worker["best_cost"] for worker in data
                        if finite(worker.get("initial_local_cost")) and finite(worker.get("best_cost"))]
        row["mean_post_local_gain"] = mean(improvements) if improvements else None
        for worker in range(8):
            remaining = min((event["cost"] for event in scores if event["source_worker"] != worker), default=None)
            row[f"without_worker_{worker}"] = remaining
        if outcome(trial):
            for cell in cells(trial):
                groups[cell + (trial["arm"],)].append(row)
            if phase == "development":
                groups[("whole-development", "all", "all", "all", "all", trial["arm"])].append(row)
        rows.append(row)
    stalls = []
    for key, group in sorted(groups.items()):
        row = dict(zip((*CELL, "arm"), key))
        known = [sample["stall_eligible"] for sample in group if sample["stall_eligible"] is not None]
        true = sum(known)
        unknown = len(group) - len(known)
        row.update(feasible_trials=len(group), known=len(known), missing=unknown, with_stall=true,
                   stall_rate_lo=100 * true / len(group), stall_rate_hi=100 * (true + unknown) / len(group),
                   cooperation_trigger=("met" if 4 * true >= len(group) else
                                        "below" if 4 * (true + unknown) < len(group) else "unknown"))
        stalls.append(row)
    return rows, stalls


def gate(condition):
    return "pending" if condition is None else "pass" if condition else "fail"


def qualify(run, pairs, summaries, finalist, correctness_passed):
    if run.settings["phase"] != "qualification":
        return None
    require(finalist in run.settings["arms"] and {"I8", "P8"} <= set(run.settings["arms"]),
            "qualification needs P8, I8 and the named finalist")
    primary_key = {"workload": "public-x", "stratum": "all", "fleet": "at-most", "start": "cold", "deadline_ms": 1000}
    primary = [row for row in pairs if all(row[k] == v for k, v in primary_key.items())]
    by_pair = {(row["candidate"], row["reference"]): row for row in primary}
    metrics = {tuple(row[field] for field in (*CELL, "arm")): row for row in summaries}
    complete = not run.missing_blocks
    fatal = any(trial["status"] == "fatal" for trial in run.all_trials)

    def paired_gate(arm, reference):
        row = by_pair.get((arm, reference))
        if not row or not complete or row["pairs"] != 120 or row["cases"] != 24 or row["invalid"]:
            return {"coverage": "pending", "cost_support": "pending", "additional_gain": "pending"}
        supported = row["cases_with_three_joint"] >= 18 and row["percent_mean"] is not None
        coverage = row["candidate_only"] >= row["reference_only"] and row["complete_instance_losses"] == 0
        quality = supported and row["percent_mean"] >= .5 and row["percent_lo"] is not None and row["percent_lo"] > 0
        feasible = supported and row["feasibility_mean"] >= 2 and row["percent_mean"] >= 0
        return {"coverage": gate(coverage), "cost_support": "pass" if supported else "inconclusive",
                "additional_gain": gate(quality or feasible) if supported else "inconclusive"}

    def memory(arm, reference):
        base = tuple(primary_key[k] for k in CELL)
        left = metrics.get((*base, arm), {})
        right = metrics.get((*base, reference), {})
        for field in ("peak_pss_kb_max", "peak_rss_kb_max"):
            if left.get(field) and right.get(field):
                return 100 * (left[field] - right[field]) / right[field], field
        return None, None

    def latency(arm, reference):
        comparisons = []
        for key, left in sorted(metrics.items()):
            workload, stratum, fleet, start, ms, entry = key
            if workload != "synthetic" or stratum != "recurring" or entry != arm:
                continue
            right = metrics.get((workload, stratum, fleet, start, ms, reference), {})
            c, r = left.get("capped_first_ms_p95"), right.get("capped_first_ms_p95")
            passed = c - r <= max(2, .1 * r) if c is not None and r is not None else None
            comparisons.append(dict(fleet=fleet, start=start, deadline_ms=ms, candidate_ms=c, reference_ms=r,
                                    allowed_increase_ms=max(2, .1 * r) if r is not None else None,
                                    gate=gate(passed) if complete else "pending"))
        return comparisons

    common = {"campaign_complete": gate(complete) if complete else "pending",
              "correctness": "fail" if fatal else gate(True if correctness_passed else None)}
    i8 = paired_gate("I8", "P8")
    i8["primary_peak_memory_change_pct"], i8["primary_memory_metric"] = memory("I8", "P8")
    i8["latency"] = latency("I8", "P8")
    i8_row = by_pair.get(("I8", "P8"), {})
    comparable = i8["cost_support"] == "pass" and i8_row["percent_mean"] >= -.25
    memory_gain = i8["primary_peak_memory_change_pct"] is not None and i8["primary_peak_memory_change_pct"] <= -15
    latency_gains = [r["candidate_ms"] <= .85 * r["reference_ms"] for r in i8["latency"]
                     if r["candidate_ms"] is not None and r["reference_ms"] is not None]
    i8["15pct_latency_improvement_in_every_small_recurring_cell"] = gate(
        all(latency_gains) if complete and latency_gains and len(latency_gains) == len(i8["latency"]) else None)
    i8["qualifies"] = (all(value == "pass" for value in common.values()) and i8["coverage"] == "pass" and
                       (i8["additional_gain"] == "pass" or (comparable and (memory_gain or
                        i8["15pct_latency_improvement_in_every_small_recurring_cell"] == "pass"))))
    output = dict(finalist=finalist, **common, I8_vs_P8=i8)
    if finalist != "I8":
        advanced = paired_gate(finalist, "I8")
        advanced["coverage_vs_P8"] = paired_gate(finalist, "P8")["coverage"]
        advanced["latency"] = latency(finalist, "I8")
        advanced["primary_peak_memory_change_pct"], advanced["primary_memory_metric"] = memory(finalist, "I8")
        memory_change = advanced["primary_peak_memory_change_pct"]
        advanced["resource_follow_up"] = ("pending" if memory_change is None else
                                          "review" if memory_change > 20 else "pass")
        advanced["qualifies"] = (all(value == "pass" for value in common.values()) and
                                 advanced["coverage"] == advanced["coverage_vs_P8"] == advanced["additional_gain"]
                                 == advanced["resource_follow_up"] == "pass" and bool(advanced["latency"]) and
                                 all(row["gate"] == "pass" for row in advanced["latency"]))
        output[f"{finalist}_vs_I8"] = advanced
    output["recommendation"] = (finalist if finalist != "I8" and output[f"{finalist}_vs_I8"]["qualifies"] else
                                "I8" if i8["qualifies"] else "P8 reference, native experimental" if complete
                                else "pending qualification")
    return output


def write_csv(path, rows):
    fieldnames = list(dict.fromkeys(key for row in rows for key in row))
    with path.open("w", newline="", encoding="utf-8") as file:
        if fieldnames:
            writer = csv.DictWriter(file, fieldnames=fieldnames)
            writer.writeheader()
            writer.writerows(rows)


def fmt(value):
    return "—" if value is None else f"{value:.2f}"


def effect(row, field):
    return f"{fmt(row[field + '_mean'])} [{fmt(row[field + '_lo'])}, {fmt(row[field + '_hi'])}]"


def render(run, pairs, summary, stalls, decisions):
    total, complete = len(run.blocks), len(run.completed_blocks)
    partial = len(run.all_trials) - len(run.complete_trials)
    fatal_attempts = sum(row["status"] == "fatal" for row in run.all_trials)
    lines = [f"# Eight-CPU {run.settings['phase']} results", "",
             f"{complete:,} of {total:,} paired blocks are complete. "
             f"The analysis uses {len(run.complete_trials):,} trials from completed blocks. "
             f"The ledger retains {partial:,} trial rows from unfinished or superseded attempts. "
             f"There are {fatal_attempts:,} fatal trial records across all attempts.", "",
             "## Feasibility before deadline", "",
             "| Workload | Fleet | Start | Cutoff ms | Arm | Feasible / trials | No plan / proof / fatal | Trials with parent kills |",
             "|---|---|---|---:|---|---:|---:|---:|"]
    for row in summary:
        if row["stratum"] == "all":
            lines.append(f"| {row['workload']} | {row['fleet']} | {row['start']} | {row['deadline_ms']} | {row['arm']} | "
                         f"{row['feasible']}/{row['trials']} | {row['no_plan']}/{row['proofs']}/{row['fatal']} | "
                         f"{row['parent_kill_trials']} |")
    lines.extend(["", "## Paired costs and feasibility", "",
                  "Positive effects favor the candidate. Costs average paired seed savings within each instance or day, "
                  "then give each instance or day one vote. Intervals resample whole instances or recurring series "
                  "10,000 times with seed 63001. The paired cost sample excludes failures and zero reference costs. "
                  "The CSV includes absolute differences for zero reference costs, per-case outcomes and individual series. "
                  "Fatal pairs are reported as invalid.", "",
                  "| Workload | Fleet | Start | Cutoff ms | Candidate / reference | Both / candidate only / reference only / neither / invalid | "
                  "Cost saving % [95% interval] | W/T/L | Feasible difference pp [95% interval] |",
                  "|---|---|---|---:|---|---:|---:|---:|---:|"])
    for row in pairs:
        if row["stratum"] == "all":
            paired_counts = "/".join(str(row[key]) for key in ("joint", "candidate_only", "reference_only", "both_failed", "invalid"))
            wtl = "/".join(str(row[key]) for key in ("wins", "ties", "losses"))
            lines.append(f"| {row['workload']} | {row['fleet']} | {row['start']} | {row['deadline_ms']} | "
                         f"{row['candidate']} / {row['reference']} | {paired_counts} | {effect(row, 'percent')} | "
                         f"{wtl} | {effect(row, 'feasibility')} |")
    lines.extend(["", "## Latency and solver memory", "",
                  "The capped latency puts trials without a checked plan at their cutoff. Fatal trials are excluded from latency. "
                  "Memory peaks come from simultaneous solver-group samples. Sample coverage and affinity measurements are in the CSV.", "",
                  "| Workload | Fleet | Start | Cutoff ms | Arm | Observed first p95 ms | Capped first p95 ms | "
                  "Peak PSS MiB | Peak RSS MiB |",
                  "|---|---|---|---:|---|---:|---:|---:|---:|"])
    for row in summary:
        if row["stratum"] == "all":
            memory = [fmt(row[k] / 1024 if row[k] is not None else None) for k in ("peak_pss_kb_max", "peak_rss_kb_max")]
            lines.append(f"| {row['workload']} | {row['fleet']} | {row['start']} | {row['deadline_ms']} | {row['arm']} | "
                         f"{fmt(row['first_verified_ms_p95'])} | {fmt(row['capped_first_ms_p95'])} | "
                         f"{memory[0]} | {memory[1]} |")
    if stalls and run.settings["phase"] in {"development", "profile"}:
        lines.extend(["", "## Cooperation trigger", "",
                      "A qualifying stall is recorded at an iteration boundary after 100 stagnant iterations while a peer has a better checked plan. "
                      "The upper bound counts every feasible trial with missing telemetry as a possible stall.", "",
                      "| Workload | Fleet | Start | Cutoff ms | Arm | Observed / feasible | Missing | Stall-rate bounds % | Trigger |",
                      "|---|---|---|---:|---|---:|---:|---:|---|"])
        for row in stalls:
            if row["stratum"] == "all" and row["arm"] != "P8":
                lines.append(f"| {row['workload']} | {row['fleet']} | {row['start']} | {row['deadline_ms']} | "
                             f"{row['arm']} | {row['with_stall']}/{row['feasible_trials']} | {row['missing']} | "
                             f"{fmt(row['stall_rate_lo'])}–{fmt(row['stall_rate_hi'])} | {row['cooperation_trigger']} |")
    if decisions:
        lines.extend(["", "## Qualification decision", "", f"**{decisions['recommendation']}**", "",
                      f"Correctness gate {decisions['correctness']}. Primary cost support needs at least 18 of 24 instances "
                      "with three jointly feasible seeds. I8's latency-based promotion criterion requires the improvement "
                      "across the small ordinary recurring cells. The responsiveness gate uses ordinary recurring days "
                      "and caps missing plans at the cutoff. See `gates.json` for the comparison details and "
                      "`paired-feasibility-losses.csv` for every paired loss."])
    return "\n".join(lines) + "\n"


def report(run, out, finalist=None, correctness_passed=False):
    trials = run.complete_trials
    workers = {trial["trial_id"]: worker_rows(run, trial) for trial in trials}
    summary = list(summaries(trials, workers))
    comparisons, cases, series, losses = compare(trials)
    details, stalls = diagnostics(trials, workers, run.settings["phase"])
    failures = [{key: trial[key] for key in
                 ("trial_id", "block_id", "block_attempt", "arm", "case_id", "seed", "status", "reason",
                  "parent_killed", "parent_killed_processes", "deadline_ms")}
                for trial in run.all_trials if trial["status"] != "feasible" or trial["parent_killed"]]
    if finalist is None:
        advanced = [arm for arm in run.settings["arms"] if arm not in {"I8", "P8"}]
        finalist = advanced[0] if len(advanced) == 1 else "I8"
    decisions = qualify(run, comparisons, summary, finalist, correctness_passed)
    out.mkdir(parents=True, exist_ok=True)
    compact = [{k: v for k, v in trial.items()
                if k not in ("resource", "workers", "checker", "verified", "case", "worker_seeds", "launch_order")}
               | {"group": trial["case"]["group"], "start": trial["case"]["start"],
                  "fleet": trial["case"]["fleet"], "k": trial["case"]["k"],
                  "series": trial["case"]["series"], "stratum": trial["case"]["stratum"]}
               for trial in trials]
    for name, rows in (("trials", compact), ("summary", summary), ("paired", comparisons), ("paired-cases", cases),
                       ("paired-series", series), ("paired-feasibility-losses", losses), ("diagnostics", details),
                       ("workers", [row for tr in workers.values() for row in tr]), ("stalls", stalls),
                       ("failures", failures)):
        write_csv(out / f"{name}.csv", rows)
    if decisions:
        (out / "gates.json").write_text(json.dumps(decisions, indent=2, sort_keys=True) + "\n")
    path = out / "results.md"
    path.write_text(render(run, comparisons, summary, stalls, decisions), encoding="utf-8")
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--finalist", choices=ARM_ORDER[1:])
    parser.add_argument("--correctness-passed", action="store_true", help="confirm route audit and regression checks passed")
    args = parser.parse_args()
    try:
        run = read_run(args.run, manifest_path=args.manifest, allow_incomplete=True)
        output = report(run, args.out, args.finalist, args.correctness_passed)
    except (KeyError, OSError, TypeError, ValueError) as error:
        parser.exit(1, f"report failed: {error}\n")
    print(output)


if __name__ == "__main__":
    main()
