#!/usr/bin/env python3
"""Compare matched route-elimination records, including operator attribution."""

import argparse
from collections import defaultdict
import json
from pathlib import Path
import statistics

from run import gain, summarize


def matched(rows):
    groups = defaultdict(dict)
    for row in rows:
        case = row["case"]
        group = groups[row["block"], row["budget_ms"], row["arm"]]
        if case in group:
            raise ValueError(f"duplicate measurement: {case}, {row['arm']}, {row['block']}")
        group[case] = row

    results = []
    for (block, budget, arm), group in groups.items():
        controls = groups.get((block, budget, "E0"), {})
        shortened = groups.get(("net", budget, "E0"))
        if set(group) != set(controls):
            raise ValueError(f"unequal panel for {block}/{budget}/{arm}")
        reported_gains = []
        marginal_gains = []
        for case, row in sorted(group.items()):
            control = controls[case]
            if any(row[key] != control[key] for key in ("input_sha256", "start_sha256", "full_sha256")):
                raise ValueError(f"mismatched incumbents for {case}/{block}/{budget}")
            reported_gains.append(row["gain_pct"])
            marginal_gains.append(gain(row["full_cost"], row["solution"]["objective_value"])
                                  - gain(row["full_cost"], control["solution"]["objective_value"]))
        results.append({
            "block": block, "budget_ms": budget, "arm": arm,
            "gain": summarize(reported_gains),
            "incremental_over_e0": summarize(marginal_gains),
            "incremental_win_cases": [
                case for case, delta in zip(sorted(group), marginal_gains) if delta > 0
            ],
            "deadline_failures": sum(bool(row["failure"]) for row in group.values()),
            "short_search_loss_mean_pct": None if shortened is None else statistics.mean(
                row["short_loss_pct"] for row in shortened.values()
            ),
            "raw_operator_gain": summarize([row["operator_gain_pct"] for row in group.values()]),
            "feasible_raw_closure_cases": [
                {
                    "case": case,
                    "starting_cost": row["start_cost"],
                    "raw_closure_cost": row["diagnostic"]["search"]["best_closure"]["objective_value"],
                    "retained_operator_output": not bool(row["failure"]),
                }
                for case, row in sorted(group.items())
                if row["diagnostic"] and row["diagnostic"]["search"]
                and row["diagnostic"]["search"]["best_closure"]
            ],
        })
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path, nargs="+")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    rows = [json.loads(line) for path in args.runs for line in path.read_text().splitlines()]
    args.output.write_text(json.dumps(matched(rows), indent=2) + "\n")


if __name__ == "__main__":
    main()
