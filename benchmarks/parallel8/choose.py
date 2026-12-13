#!/usr/bin/env python3
"""Select a finalist using complete selection blocks and no qualification data."""
import argparse
from collections import Counter
import json
from pathlib import Path

from audit import read_run, require
from report import ARM_ORDER, compare, outcome


def select(run):
    require(run.settings["phase"] == "selection" and not run.missing_blocks,
            "selection needs a complete selection run")
    arms = run.settings["arms"]
    require("I8" in arms and set(arms) <= set(ARM_ORDER[1:]) and len(arms) in (2, 3),
            "use I8 and one or two challengers")
    rows = run.complete_trials
    require(all(row["status"] != "fatal" for row in run.all_trials), "fatal selection trial")
    require(len(rows) == 320 * len(arms) and run.workload["seeds"] == list(range(42001, 42006)),
            "selection requires the full five-seed schedule")
    comparisons, _, _, _ = compare(rows)
    counts = Counter((r["arm"], r["case"]["group"], r["deadline_ms"]) for r in rows if outcome(r))
    decisions = {}
    ranking = []
    for row in comparisons:
        if (row["workload"], row["stratum"], row["deadline_ms"], row["reference"]) != (
                "public-x", "all", 1000, "I8"):
            continue
        arm = row["candidate"]
        require(row["pairs"] == 40 and row["cases"] == 8, "wrong selection slice")
        delta = row["candidate_only"] - row["reference_only"]
        synthetic = counts[arm, "synthetic", 250] - counts["I8", "synthetic", 250]
        saving = row["percent_mean"]
        eligible = (not row["complete_instance_losses"] and delta >= 0 and synthetic >= 0
                    and saving is not None and (saving > 0 or (delta > 0 and saving == 0)))
        decisions[arm] = {"qualified_for_confirmation": eligible,
                          "public_feasible_delta": delta, "synthetic_feasible_delta": synthetic,
                          "lost_instances": row["complete_instance_losses"], "public_saving_pct": saving,
                          "paired_feasible": row["joint"]}
        if eligible:
            ranking.append((delta, saving, -ARM_ORDER.index(arm), arm))
    require(set(decisions) == set(arms) - {"I8"}, "missing comparison")
    return {"decisions": decisions, "finalist": max(ranking)[-1] if ranking else "I8"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    args = parser.parse_args()
    print(json.dumps(select(read_run(args.run)), indent=2, sort_keys=True))
