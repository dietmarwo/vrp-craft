#!/usr/bin/env python3
"""Compare verified external routes to matched native baseline seed and budget."""
import argparse
import collections
import csv
import gzip
import json
from pathlib import Path

from coverage import interval


def records(path):
    for source in sorted(path.glob("*.json.gz")):
        with gzip.open(source, "rt") as fd:
            yield json.load(fd)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("external", type=Path)
    parser.add_argument("native", type=Path)
    args = parser.parse_args()
    base = {}
    for trial in records(args.native):
        arm = next(r for r in trial["arms"] if r["selector"] == "baseline")
        base[trial["instance"], trial["seed"]] = arm
    rows = []
    for trial in records(args.external):
        row = {k: trial.get(k) for k in ("instance", "set", "seed", "budget", "solver", "status",
                                          "bks", "cost", "elapsed_ms", "peak_rss_kib")}
        comparator = base[trial["instance"], trial["seed"]]
        if comparator["iterations"] != trial["budget"]:
            raise ValueError(f"{trial['instance']}: unequal iteration count")
        row["native_cost"] = comparator["cost"]
        row["improvement_pct"] = None
        if row["status"] == "verified":
            row["improvement_pct"] = 100 * (row["native_cost"] - row["cost"]) / row["native_cost"]
        rows.append(row)
    with (args.external / "comparison.csv").open("w") as fd:
        writer = csv.DictWriter(fd, fieldnames=rows[0].keys())
        writer.writeheader()
        writer.writerows(rows)
    lines = ["# External equal-iteration comparisons", "",
             "One seed (17) per instance. The comparison uses the verified native AILS-II baseline on "
             "the identical input and budget. Positive percentages indicate a lower external cost. "
             "Intervals resample matched instances 4,000 times. Unavailable outcomes remain in the denominator. "
             "HGS and AILS iterations perform different work; use the timed routine for latency comparisons.", "",
             "| Set | External solver | Checked / scheduled | No feasible | Timeout | Memory limit | Other failures | "
             "Cheaper / tied / dearer | Mean gain vs native, % [95% interval] |",
             "|---|---|---:|---:|---:|---:|---:|---:|---:|"]
    for group in sorted({(r["set"], r["solver"]) for r in rows}):
        rows_for_group = [r for r in rows if (r["set"], r["solver"]) == group]
        counts = collections.Counter(r["status"] for r in rows_for_group)
        changes = [r["improvement_pct"] for r in rows_for_group if r["status"] == "verified"]
        wtl = [sum(v > 0 for v in changes), changes.count(0), sum(v < 0 for v in changes)]
        label = "—"
        if len(changes) == 1:
            label = f"{changes[0]:+.4f} (one pair)"
        elif changes:
            mean, low, high = interval(changes)
            label = f"{mean:+.4f} [{low:+.4f}, {high:+.4f}]"
        fields = [*group, f"{len(changes)}/{len(rows_for_group)}", counts["no_feasible_found"],
                  counts["timeout"], counts["memory_envelope"], counts["failed"],
                  "/".join(map(str, wtl)), label]
        lines.append("| " + " | ".join(map(str, fields)) + " |")
    lines += ["", "X uses 30 iterations, a 180-second watchdog and a 2,048 MiB per-trial envelope. "
              "AGS uses ten iterations, a 420-second watchdog and a 5,120 MiB Java envelope. "
              "The AGS HGS run uses a 60-second watchdog and 1,536 MiB envelope. Four dense-matrix "
              "HGS cases exceeded the configured launch estimate. Timeout is a run limit, not a proof of "
              "infeasibility. Only verified routes contribute to cost statistics. Historical wait4 measurements "
              "can include the Python launcher's inherited RSS floor. Use evidence/pristine and the routine "
              "RSS rerun for direct per-process memory comparisons."]
    (args.external / "comparison.md").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
