#!/usr/bin/env python3
"""Summarize paired packing and publication trials from a JSONL journal."""

import argparse
from collections import defaultdict
import csv
import json
import math
from pathlib import Path
import random
from statistics import mean, median

PACKING = ("A", "B", "C")
PUBLICATION = ("P0", "P1", "P2", "P3")
PRIMARY = ("tight", "cold", False, 1_000, 1)
BOOTSTRAP_DRAWS = 10_000
ANALYSIS_SEED = 63_001
STRATUM = ("group", "start", "exact", "deadline_ms", "threads")
PAIR_KEY = ("day", "case_id", "seed", "repeat")
CSV_FIELDS = (
    "kind", *STRATUM, *PAIR_KEY, "arm", "comparator", "trial_id", "comparator_trial_id",
    "status", "comparator_status", "exit", "comparator_exit", "invalid", "late",
    "first_ms", "comparator_first_ms", "first_cost", "comparator_first_cost",
    "cost", "comparator_cost", "reference_cost", "reference_saving_pct",
    "reference_saving_units", "improved_ms", "comparator_improved_ms", "detail",
)


def timely(trial):
    return trial["cost"] is not None


def improvement(trial):
    ms = trial["improved_ms"]
    return ms if ms is not None and 0 <= ms < trial["deadline_ms"] else None


def read_trials(path):
    trials = []
    trial_ids = set()
    block_arms = set()
    with path.open(encoding="utf-8") as journal:
        for line_number, line in enumerate(journal, 1):
            try:
                row = json.loads(line)
                if row["arm"] not in (*PACKING, *PUBLICATION):
                    raise ValueError("unknown arm")
                if row["deadline_ms"] <= 0:
                    raise ValueError("deadline must be positive")
                if timely(row):
                    first_ms = row["first_ms"]
                    if first_ms is None or not 0 <= first_ms < row["deadline_ms"]:
                        raise ValueError("a timely cost requires a timely external verification")
                    if row["first_cost"] is None or not 0 <= row["cost"] <= row["first_cost"]:
                        raise ValueError("final cost must be nonnegative and no higher than first cost")
                elif row["first_cost"] is not None or row["first_ms"] is not None:
                    raise ValueError("first and best timely plans disagree")
                trial_id = row["trial_id"]
                block_arm = tuple(row[key] for key in (*STRATUM, *PAIR_KEY, "arm"))
                if trial_id in trial_ids or block_arm in block_arms:
                    raise ValueError("duplicate trial ID or paired arm")
                trial_ids.add(trial_id)
                block_arms.add(block_arm)
                trials.append(row)
            except (KeyError, TypeError, ValueError) as error:
                raise ValueError(f"{path}:{line_number}: {error}") from error
    return trials


def quantile(values, fraction):
    if not values:
        return None
    ordered = sorted(values)
    index = (len(ordered) - 1) * fraction
    lower = math.floor(index)
    upper = math.ceil(index)
    return ordered[lower] + (index - lower) * (ordered[upper] - ordered[lower])


def coverage(pairs, success=timely):
    both = candidate_only = comparator_only = neither = 0
    for candidate, comparator in pairs:
        c_ok, b_ok = success(candidate), success(comparator)
        both += bool(c_ok and b_ok)
        candidate_only += bool(c_ok and not b_ok)
        comparator_only += bool(b_ok and not c_ok)
        neither += bool(not c_ok and not b_ok)
    return both, candidate_only, comparator_only, neither


def coverage_interval(pairs):
    days = defaultdict(lambda: defaultdict(list))
    for candidate, comparator in pairs:
        difference = 100 * (timely(candidate) - timely(comparator))
        days[candidate["day"]][candidate["seed"]].append(difference)
    values = [mean(mean(repeats) for repeats in seeds.values()) for _, seeds in sorted(days.items())]
    if len(values) < 2:
        return len(values), average(values), None, None
    rng = random.Random(ANALYSIS_SEED)
    draws = [mean(rng.choices(values, k=len(values))) for _ in range(BOOTSTRAP_DRAWS)]
    return len(values), mean(values), quantile(draws, .025), quantile(draws, .975)


def saving(candidate, comparator):
    return 100 * (comparator - candidate) / comparator


def paired_costs(pairs, field):
    costs = [(candidate[field], comparator[field]) for candidate, comparator in pairs
             if timely(candidate) and timely(comparator)]
    percent = [saving(c, b) for c, b in costs if b > 0]
    zero = [b - c for c, b in costs if b == 0]
    return (
        len(costs), sum(c < b for c, b in costs), sum(c == b for c, b in costs),
        sum(c > b for c, b in costs), middle([c for c, _ in costs]), middle([b for _, b in costs]),
        average(percent), middle(percent), max((-value for value in percent if value < 0), default=None),
        len(zero), average(zero), max((-value for value in zero if value < 0), default=None),
    )


def latency(values, trial_rows):
    observed = [value for value in values if value is not None]
    capped = [row["deadline_ms"] if value is None else value
              for row, value in zip(trial_rows, values)]
    return len(values) - len(observed), average(capped), middle(observed), quantile(observed, .95)


def capped_delta(pairs, get_time):
    deltas = []
    for candidate, comparator in pairs:
        candidate_ms, comparator_ms = get_time(candidate), get_time(comparator)
        deadline = candidate["deadline_ms"]
        deltas.append((deadline if comparator_ms is None else comparator_ms)
                      - (deadline if candidate_ms is None else candidate_ms))
    return average(deltas)


def average(values):
    return mean(values) if values else None


def middle(values):
    return median(values) if values else None


def number(value):
    return "—" if value is None else f"{value:.6f}".rstrip("0").rstrip(".")


def shown_count(count, total):
    return f"{count}/{total} ({number(100 * count / total)}%)" if total else "0/0"


def table(headers, rows):
    yield "| " + " | ".join(headers) + " |"
    yield "| " + " | ".join("---" for _ in headers) + " |"
    for row in rows:
        yield "| " + " | ".join(map(str, row)) + " |"


def stratum_name(stratum):
    group, start, exact, deadline, threads = stratum
    fleet = "exact" if exact else "at most"
    return f"{group} · {start} · {fleet} · {deadline} ms · {threads}T"


def diagnostic(kind, trial, comparator=None, *, arm=None, detail=""):
    row = {key: trial[key] for key in (*STRATUM, *PAIR_KEY)}
    fields = ("trial_id", "status", "exit", "first_ms", "first_cost", "cost", "improved_ms")
    if arm is None:
        row.update({field: trial[field] for field in fields})
        row.update({field: trial.get(field) for field in ("invalid", "late", "reference_cost")})
        reference = trial.get("reference_cost")
        if timely(trial) and reference is not None:
            if reference > 0:
                row["reference_saving_pct"] = saving(trial["cost"], reference)
            else:
                row["reference_saving_units"] = reference - trial["cost"]
    if comparator is not None:
        row.update({f"comparator_{field}": comparator[field] for field in fields})
        row["comparator"] = comparator["arm"]
    row.update(kind=kind, arm=arm if arm is not None else trial["arm"], detail=detail)
    return row


def audit(trial):
    if trial["invalid"]:
        yield diagnostic("invalid_output", trial)
    if trial.get("late"):
        yield diagnostic("late_event", trial)
    if trial["exit"] == 4 or trial["status"] in ("proof", "proven_infeasible"):
        if trial["group"] != "impossible" or trial.get("expected_proof") is False or timely(trial):
            yield diagnostic("unexpected_proof", trial)
    if trial["group"] == "impossible" and timely(trial):
        yield diagnostic("impossible_plan", trial)
    if trial["exit"] not in (0, 3, 4, -9):
        yield diagnostic("unexpected_exit", trial)


def cost_regressions(pairs):
    for candidate, comparator in pairs:
        if timely(candidate) and not timely(comparator):
            yield diagnostic("rescue", candidate, comparator)
        if timely(comparator) and not timely(candidate):
            yield diagnostic("coverage_loss", candidate, comparator)
        if timely(candidate) and timely(comparator):
            for field in ("first_cost", "cost"):
                if candidate[field] > comparator[field]:
                    detail = field
                    if comparator[field] > 0 and saving(candidate[field], comparator[field]) < -5:
                        detail += ", increase >5%"
                    yield diagnostic("cost_regression", candidate, comparator, detail=detail)


def cost_line(name, label, pairs, field, scope):
    n, wins, ties, losses, c_median, b_median, avg, med, worst, nz, avg_zero, worst_zero = paired_costs(pairs, field)
    return (
        name, label, scope, "first" if field == "first_cost" else "final", n,
        f"{wins}/{ties}/{losses}", f"{number(c_median)} / {number(b_median)}",
        f"{number(avg)} / {number(med)}", number(worst),
        f"{nz} / {number(avg_zero)} / {number(worst_zero)}",
        "Review" if (avg is not None and avg < -1) or (worst is not None and worst > 5) else "—",
    )


def arm_line(name, arm, rows):
    valid = [row for row in rows if timely(row)]
    misses, capped, p50, p95 = latency([row["first_ms"] for row in rows], rows)
    return (
        name, arm, shown_count(len(valid), len(rows)),
        sum(row.get("normal_exit_available", row["exit"] == 0 and timely(row)) for row in rows),
        sum(row["exit"] == 4 or row["status"] in ("proof", "proven_infeasible") for row in rows),
        sum(row["invalid"] for row in rows),
        sum(row.get("late", 0) for row in rows) if any("late" in row for row in rows) else "—",
        misses, number(capped), number(p50), number(p95),
    )


def publication_line(name, arm, rows):
    valid = [row for row in rows if timely(row)]
    misses, capped, p50, p95 = latency([improvement(row) for row in rows], rows)
    fields = ("iterations", "check_ms", "peak_rss_kb", "cpu_s", "elapsed_ms")
    medians = (number(middle([row[key] for row in rows if row.get(key) is not None])) for key in fields)
    return (
        name, arm, shown_count(len(rows) - misses, len(rows)),
        shown_count(sum(row["cost"] == row["first_cost"] for row in valid), len(valid)),
        number(capped), number(p50), number(p95), *medians,
    )


def paired_publication_line(name, label, pairs):
    both, earlier_only, base_only, neither = coverage(pairs, lambda row: improvement(row) is not None)
    return (name, label, len(pairs), both, earlier_only, base_only, neither,
            number(capped_delta(pairs, improvement)))


def analyze(trials):
    strata = defaultdict(lambda: defaultdict(dict))
    diagnostics = []
    for trial in trials:
        stratum = tuple(trial[key] for key in STRATUM)
        pair_key = tuple(trial[key] for key in PAIR_KEY)
        strata[stratum][pair_key][trial["arm"]] = trial
        diagnostics.extend(audit(trial))

    primary = []
    coverage_rows = []
    arms_rows = []
    miss_rows = []
    cost_rows = []
    resource_rows = []
    publication_rows = []
    publication_pairs = []
    for stratum, blocks in sorted(strata.items()):
        name = stratum_name(stratum)
        for family in (PACKING, PUBLICATION):
            selected = [{arm: block[arm] for arm in family if arm in block}
                        for _, block in sorted(blocks.items()) if block.keys() & set(family)]
            if not selected:
                continue
            complete = []
            days_with_complete = set()
            days_with_plan = set()
            incomplete_days = set()
            for block in selected:
                representative = next(iter(block.values()))
                day = representative["day"]
                if len(block) == len(family):
                    complete.append(block)
                    days_with_complete.add(day)
                    if any(map(timely, block.values())):
                        days_with_plan.add(day)
                    elif stratum[0] != "impossible":
                        diagnostics.append(diagnostic("all_arms_missed", representative,
                                                      arm="/".join(family)))
                    continue
                incomplete_days.add(day)
                for missing in family:
                    if missing not in block:
                        diagnostics.append(diagnostic("missing_trial", representative, arm=missing))
            if stratum[0] != "impossible":
                missed_days = days_with_complete - days_with_plan
                miss_rows.append((name, "/".join(family), len(selected), len(complete),
                                  f"{len(missed_days)}/{len(days_with_complete)}",
                                  f"{len(missed_days - incomplete_days)}/"
                                  f"{len(days_with_complete - incomplete_days)}"))
            for arm in family:
                rows = [block[arm] for block in selected if arm in block]
                if not rows:
                    continue
                arms_rows.append(arm_line(name, arm, rows))
                pack_trials = sum(row["packing_passes"] > 0 for row in rows)
                medians = (number(middle([row[field] for row in rows if row[field] is not None]))
                           for field in ("packing_passes", "peak_rss_kb", "cpu_s", "elapsed_ms"))
                resource_rows.append((name, arm, shown_count(pack_trials, len(rows)), *medians))
                if family == PUBLICATION:
                    publication_rows.append(publication_line(name, arm, rows))
            comparisons = (("C", "B"), ("C", "A")) if family == PACKING else (
                ("P1", "P0"), ("P2", "P0"), ("P3", "P0"))
            for arm, comparator in comparisons:
                pairs = [(block[arm], block[comparator]) for block in selected
                         if arm in block and comparator in block]
                label = f"{arm} vs {comparator}"
                both, c_only, b_only, neither = coverage(pairs)
                coverage_rows.append((name, label, len(pairs), len(selected) - len(pairs),
                                      shown_count(both + c_only, len(pairs)),
                                      shown_count(both + b_only, len(pairs)),
                                      number(capped_delta(pairs, lambda row: row["first_ms"])),
                                      both, c_only, b_only, neither))
                if stratum == PRIMARY and family == PACKING:
                    days, effect, lo, hi = coverage_interval(pairs)
                    discordant_days = {candidate["day"] for candidate, control in pairs
                                       if timely(candidate) != timely(control)}
                    primary.append((label, len(pairs), days, both, c_only, b_only, neither,
                                    number(effect), f"{number(lo)} to {number(hi)}", len(discordant_days)))
                for field in ("first_cost", "cost"):
                    cost_rows.append(cost_line(name, label, pairs, field, "paired"))
                    if family == PACKING:
                        common = [(block[arm], block[comparator]) for block in complete
                                  if all(map(timely, block.values()))]
                        cost_rows.append(cost_line(name, label, common, field, "A/B/C"))
                diagnostics.extend(cost_regressions(pairs))
                if family == PUBLICATION:
                    publication_pairs.append(paired_publication_line(name, label, pairs))
                    for candidate, control in pairs:
                        if improvement(candidate) is None and improvement(control) is not None:
                            diagnostics.append(diagnostic("improvement_loss", candidate, control))
                        if improvement(candidate) is not None and improvement(control) is None:
                            diagnostics.append(diagnostic("improvement_rescue", candidate, control))
    return (primary, coverage_rows, arms_rows, miss_rows, cost_rows, resource_rows,
            publication_rows, publication_pairs, diagnostics)


def render(trials):
    (primary, coverage_rows, arms_rows, miss_rows, cost_rows, resource_rows,
     publication_rows, publication_pairs, diagnostics) = analyze(trials)
    kinds = defaultdict(int)
    for row in diagnostics:
        kinds[row["kind"]] += 1
    lines = [
        "# Packing and publication benchmark", "",
        f"{len(trials)} recorded trials. Paired comparisons match day, case, group, start, fleet rule, "
        "solver seed, repeat, deadline, and thread count. A success is an independently verified "
        "plan strictly before the external deadline.", "",
        f"[Paired cases and diagnostics](regressions.csv) contains {kinds['coverage_loss']} coverage "
        f"losses, {kinds['rescue']} rescues, {kinds['cost_regression']} cost regression records, "
        f"{kinds['missing_trial']} missing trial records, and {kinds['all_arms_missed']} complete "
        "feasible blocks missed by every arm. Rescued rows include reference costs when supplied.", "",
        f"Safety diagnostics cover {kinds['invalid_output']} trials with invalid output, "
        f"{kinds['unexpected_proof']} unexpected proofs, {kinds['impossible_plan']} timely plans on "
        f"impossible controls, {kinds['unexpected_exit']} unexpected exits, and "
        f"{kinds['late_event']} trials with reported late events.", "",
        "## Primary packing comparison", "",
        "Tight cold at-most fleets at 1,000 ms on one thread. C versus B is the primary comparison. "
        "C versus A provides the unchanged-policy comparison. The coverage difference averages "
        f"repeats within seeds and seeds within days. The 95% percentile interval resamples "
        f"whole days {BOOTSTRAP_DRAWS:,} times using analysis seed {ANALYSIS_SEED}.", "",
    ]
    if primary:
        lines.extend(table(("Pair", "Pairs", "Days", "Both", "C only", "Control only", "Neither",
                            "Difference (pp)", "95% interval (pp)", "Discordant days"), primary))
        if primary[0][2] < 48:
            lines += ["", "The primary comparison has fewer than the 48 independent tight days "
                      "specified for qualification."]
        if primary[0][-1] <= 1:
            lines += ["", "The primary comparison has at most one discordant day and provides "
                      "limited evidence about coverage differences."]
    else:
        lines.append("No primary observations.")
    sections = (
        ("Paired timely coverage", ("Stratum", "Pair", "Pairs", "Incomplete pairs", "Candidate timely",
                                    "Control timely", "Capped first latency saved (ms)", "Both",
                                    "Candidate only", "Control only", "Neither"),
         coverage_rows),
        ("Timely coverage and first-plan latency by arm", ("Stratum", "Arm", "Timely", "Normal exit available",
            "Proofs", "Invalid events", "Late events", "Censored", "Capped mean (ms)", "Success p50 (ms)",
            "Success p95 (ms)"), arms_rows),
        ("Feasible days missed by every arm", ("Stratum", "Arms", "Observed blocks", "Complete blocks",
            "Missed days with complete blocks", "Missed days with all blocks complete"), miss_rows),
        ("Paired route cost on common successes", ("Stratum", "Pair", "Scope", "Cost", "Common", "W/T/L",
            "Median candidate / control", "Mean / median saving (%)", "Worst increase (%)",
            "Zero control n / mean saving / worst increase (cost units)", "Cost trigger"), cost_rows),
        ("Resource use", ("Stratum", "Arm", "Trials with packing", "Packing passes p50",
                          "Peak RSS p50 (KiB)", "CPU p50 (s)", "Elapsed p50 (ms)"),
         resource_rows),
        ("Publication improvement and completed work", ("Stratum", "Arm", "Timely improvement",
            "Unchanged cost among successes", "Capped improve mean (ms)", "Improve p50 (ms)", "Improve p95 (ms)",
            "Iterations p50", "Check time p50 (ms)", "Peak RSS p50 (KiB)", "CPU p50 (s)", "Elapsed p50 (ms)"),
         publication_rows),
        ("Paired publication improvement", ("Stratum", "Pair", "Pairs", "Both improved",
            "Candidate only", "P0 only", "Neither", "Mean capped improvement latency saved (ms)"),
         publication_pairs),
    )
    notes = {
        "Timely coverage and first-plan latency by arm":
            "Misses are right-censored at the cutoff. Capped means use the deadline for each miss. "
            "Success percentiles use only timely verifications.",
        "Feasible days missed by every arm":
            "A day is missed when no arm in the indicated complete blocks finds a plan. "
            "The final column uses days whose observed blocks were all complete.",
        "Paired route cost on common successes":
            "Positive savings favor the candidate. A/B/C uses only blocks with timely plans from "
            "all three packing arms. Review triggers are a mean cost increase above 1% or any "
            "single increase above 5%. The CSV lists every paired increase and flags each over 5%.",
        "Publication improvement and completed work":
            "Improvement latency is measured at the first timely externally verified cost decrease. "
            "The capped mean uses the cutoff for trials without a timely improvement.",
    }
    for heading, headers, rows in sections:
        if rows:
            lines.extend(("", f"## {heading}", ""))
            if heading in notes:
                lines.extend((notes[heading], ""))
            lines.extend(table(headers, rows))
    return "\n".join(lines) + "\n", diagnostics


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_dir", type=Path)
    args = parser.parse_args()
    try:
        markdown, diagnostics = render(read_trials(args.run_dir / "trials.jsonl"))
    except (OSError, ValueError) as error:
        parser.error(str(error))
    (args.run_dir / "report.md").write_text(markdown, encoding="utf-8")
    with (args.run_dir / "regressions.csv").open("w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=CSV_FIELDS)
        writer.writeheader()
        writer.writerows(diagnostics)


if __name__ == "__main__":
    main()
