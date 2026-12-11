#!/usr/bin/env python3
"""Analyze paired dispatch records, preserving failures and series-level dependence."""
import argparse
import csv
from collections import Counter, defaultdict
from functools import lru_cache
import itertools
import math
from pathlib import Path
import random
from statistics import mean, median

BOOTSTRAP_SEED = 260223092
PAIR = ("case_id", "fleet_policy", "deadline_ms", "seed", "start")
REFERENCE = "designed"


def finite(value):
    if value is None or value in ("", "NA", "None", "null"):
        return None
    n = float(value)
    if not math.isfinite(n):
        raise ValueError(f"nonfinite measurement {value}")
    return n


def available(row):
    return str(row["available"]).lower() in {"1", "true", "yes"}


def feasible(row):
    return available(row) and finite(row["verified_cost"]) is not None


def quantile(values, q):
    if not values:
        return None
    v = sorted(values)
    i = (len(v) - 1) * q
    a = math.floor(i)
    return v[a] + (i - a) * (v[math.ceil(i)] - v[a])


@lru_cache(maxsize=32)
def resamples(n):
    rng = random.Random(BOOTSTRAP_SEED)
    counts = Counter()
    for _ in range(10_000):
        sample = tuple(sorted(rng.choices(range(n), k=n)))
        counts[sample] += 1
    return counts


def block_interval(blocks):
    """Resample entire series. Within the bootstrap, each retained day has one vote."""
    keyed = [(sum(values), len(values)) for _, values in sorted(blocks.items()) if values]
    if len(keyed) < 2:
        return None, None
    estimates = []
    for sample, frequency in resamples(len(keyed)).items():
        value = sum(keyed[i][0] for i in sample) / sum(keyed[i][1] for i in sample)
        estimates.append((value, frequency))
    estimates.sort()
    result = []
    seen = 0
    for value, frequency in estimates:
        seen += frequency
        if not result and seen > 249:
            result.append(value)
        if seen > 9749:
            result.append(value)
            break
    return tuple(result)


def read_rows(paths):
    rows = []
    seen = set()
    for path in paths:
        with path.open(newline="") as fd:
            for r in csv.DictReader(fd):
                key = (*[r[x] for x in PAIR], r["arm"])
                if key in seen:
                    raise ValueError(f"duplicate trial {key}")
                seen.add(key)
                if feasible(r):
                    t = finite(r["first_feasible_ms"])
                    if t is None or t > float(r["deadline_ms"]) + 0.001:
                        raise ValueError(f"late or missing feasibility timestamp {key}")
                rows.append(r)
    if not rows:
        raise ValueError("empty trial log")
    return rows


def summary(rows):
    by_arm = defaultdict(list)
    for r in rows:
        by_arm[r["stratum"], r["start"], r["deadline_ms"], r["arm"]].append(r)
    result = []
    for (stratum, start, ms, arm), group in sorted(by_arm.items()):
        eligible = [r for r in group if available(r)]
        ok = [r for r in eligible if feasible(r)]
        row = dict(stratum=stratum, start=start, deadline_ms=ms, arm=arm,
                   total=len(group), eligible=len(eligible), feasible=len(ok),
                   censored=len(eligible)-len(ok), unavailable=len(group)-len(eligible),
                   series_days=len({r["case_id"] for r in group}),
                   independent_series=len({r["series"] for r in group}))
        for field in ("first_feasible_ms", "first_improvement_ms", "wall_ms", "peak_rss_kib"):
            values = [finite(r[field]) for r in eligible if finite(r[field]) is not None]
            row[field+"_n"] = len(values)
            row[field+"_p50"] = quantile(values, .50)
            row[field+"_p95"] = quantile(values, .95)
        row["feasible_fraction"] = len(ok)/len(eligible) if eligible else None
        row["mean_verified_cost"] = mean(float(r["verified_cost"]) for r in ok) if ok else None
        result.append(row)
    return result


def compare(rows, candidate):
    blocks = defaultdict(dict)
    for row in rows:
        blocks[tuple(row[k] for k in PAIR)][row["arm"]] = row
    if not any(candidate in trial for trial in blocks.values()):
        raise ValueError(f"no records for candidate {candidate!r}")
    # Separate policy-specific estimates and a prespecified pooled summary.
    pairs = defaultdict(list)
    for trial in blocks.values():
        if candidate not in trial:
            continue
        a = trial[candidate]
        for ref, b in trial.items():
            if ref == candidate:
                continue
            for field in ("series", "date", "stratum", "fleet_policy"):
                if a[field] != b[field]:
                    raise ValueError(f"{field} differs on {a['case_id']}")
            for fleet in ("all", a["fleet_policy"]):
                pairs[(a["stratum"], a["start"], a["deadline_ms"], fleet, ref)].append((a,b))

    table, daily = [], []
    for (stratum, start, ms, policy, ref), group in sorted(pairs.items()):
        base = dict(stratum=stratum, start=start, deadline_ms=ms, fleet_policy=policy,
                    candidate=candidate, reference=ref)
        counts = Counter()
        by_day = defaultdict(lambda: defaultdict(list))
        for a,b in group:
            data = by_day[a["series"], a["date"], a["case_id"]]
            if not (available(a) and available(b)):
                counts["unavailable"] += 1
                continue
            af, bf = feasible(a), feasible(b)
            data["feasibility"].append(100*(int(af)-int(bf)))
            if af and bf:
                counts["both"] += 1
                bc, ac = float(b["verified_cost"]), float(a["verified_cost"])
                data["absolute"].append(bc-ac)
                if bc > 0:
                    data["percent"].append(100*(bc-ac)/bc)
                else:
                    counts["zero_reference"] += 1
            else:
                counts["candidate_only" if af else "reference_only" if bf else "neither"] += 1
        series = defaultdict(lambda: defaultdict(list))
        day_costs = []
        for (cluster, date, case), data in sorted(by_day.items()):
            d = dict(base, series=cluster, date=date, case_id=case)
            for field in ("absolute", "percent", "feasibility"):
                vals = data[field]
                d[field+"_n"] = len(vals)
                d[field] = mean(vals) if vals else None
                if vals:
                    series[field][cluster].append(d[field])
            if d["absolute"] is not None:
                day_costs.append(d["absolute"])
            daily.append(d)
        row = dict(base, pairs=len(group), **{k:counts[k] for k in
            ("both","candidate_only","reference_only","neither","unavailable","zero_reference")})
        row.update(eligible_days=sum(map(len,series["feasibility"].values())),
                   cost_days=len(day_costs), series_with_cost=len(series["absolute"]),
                   day_wins=sum(d>0 for d in day_costs),
                   day_ties=sum(d==0 for d in day_costs), day_losses=sum(d<0 for d in day_costs))
        for field in ("absolute", "percent", "feasibility"):
            flattened = list(itertools.chain.from_iterable(series[field].values()))
            row[field+"_mean"] = mean(flattened) if flattened else None
            row[field+"_median"] = median(flattened) if flattened else None
            row[field+"_lo"], row[field+"_hi"] = block_interval(series[field])
        table.append(row)
    return table, daily


def write_csv(path, rows):
    if not rows:
        raise ValueError(f"no rows for {path.name}")
    with path.open("w", newline="") as fd:
        wr = csv.DictWriter(fd, fieldnames=list(rows[0]))
        wr.writeheader()
        wr.writerows(rows)


def fmt(number, digits=2):
    return "—" if number is None else f"{number:.{digits}f}"


def effect(row, field):
    return f"{fmt(row[field+'_mean'])} [{fmt(row[field+'_lo'])}, {fmt(row[field+'_hi'])}]"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trials", type=Path, nargs="+")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--candidate", default=REFERENCE)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    rows = read_rows(args.trials)
    paired, daily = compare(rows, args.candidate)
    write_csv(args.out/"paired.csv", paired)
    write_csv(args.out/"paired-days.csv", daily)
    write_csv(args.out/"solver-summary.csv", summary(rows))
    dates = len({r["date"] for r in rows})
    cases = len({r["case_id"] for r in rows})
    series = len({r["series"] for r in rows})
    lines = ["# Synthetic fixed-fleet results", "",
             f"{len(rows):,} trial records cover {cases} series-days, {dates} calendar dates and {series} independently seeded series. "
             "Seed replicates share the same day. The primary table contains ordinary recurring days at one second, pooled over the two fleet rules. "
             "Costs and reliability are averaged within each series-day before comparison. "
             "Positive cost effects favor the frozen designed selector; reliability is a difference in percentage points.", "",
             "| Start | Reference | Both / designed only / ref only / neither / unavailable | Matched days | "
             "Cost saving % [95% interval] | Day W/T/L | Feasible difference pp [95% interval] |",
             "|---|---|---|---:|---:|---:|---:|"]
    for r in paired:
        if r["stratum"]!="recurring" or float(r["deadline_ms"])!=1000 or r["fleet_policy"]!="all":
            continue
        counts="/".join(str(r[k]) for k in ("both","candidate_only","reference_only","neither","unavailable"))
        wtl="/".join(str(r[k]) for k in ("day_wins","day_ties","day_losses"))
        lines.append(f"| {r['start']} | {r['reference']} | {counts} | {r['cost_days']} | {effect(r,'percent')} | {wtl} | {effect(r,'feasibility')} |")
    lines += ["", "The 95% intervals resample complete independent series 10,000 times. Four synthetic series "
              "provide limited information about between-series variation. Cells with fewer than two contributing series have no interval. "
              "Detailed CSVs split fleet policies, unchanged controls, stress runs, infeasibility tests and longer deadlines. "
              "Latency percentiles in the solver summary describe observed events. The censored column counts eligible trials without a timely feasible plan. "
              "Unavailable comparator rows do not enter paired reliability or cost. No operator data, business threshold or approved deadline was supplied."]
    (args.out/"results.md").write_text("\n".join(lines)+"\n")


if __name__=="__main__":
    main()
