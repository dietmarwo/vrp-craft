#!/usr/bin/env python3
"""Replay accepted AILS-II moves and independently check arc and load deltas."""

import argparse
from collections import Counter
import csv
from pathlib import Path

from check import CASES, ROOT, compare, equal_float, read_instance, records, run

TYPES = ("SHIFT", "SWAP", "Cross", "CrossInverted", "SWAPStar", "TwoOpt")
FIXTURE = Path(__file__).with_name("accepted_moves.csv")


def inspect(trace, instance):
    counts = Counter()

    def path(raw):
        ids = [int(value) for value in raw.split(",")]
        if (len(ids) < 2 or ids[0] != 0 or ids[-1] != 0
                or any(not 0 < node < len(instance.demands) for node in ids[1:-1])):
            raise ValueError(f"invalid route in move snapshot: {raw}")
        cost = sum(instance.costs[a][b] for a, b in zip(ids, ids[1:]))
        load = sum(instance.demands[node] for node in ids[1:-1])
        return ids[1:-1], cost, load

    for event in trace:
        if event[0] == "open":
            counts["open"] += 1
            continue
        if event[0] != "move":
            continue
        (_, iteration, phase, scope, kind, slot_a, slot_b, endpoints,
         reported_cost, evaluation, gain, old_a, old_b, new_a, new_b, da, db) = event
        where = f"iteration {iteration} {phase} {scope} {kind} {endpoints}"
        if kind not in TYPES:
            raise ValueError(f"{where}: unknown move")
        counts[kind] += 1
        oa, ob, na, nb = map(path, (old_a, old_b, new_a, new_b))
        if sorted(oa[0] + ob[0]) != sorted(na[0] + nb[0]):
            raise ValueError(f"{where}: affected routes lost or duplicated customers")
        if (na[2] - oa[2], nb[2] - ob[2]) != (int(da), int(db)):
            raise ValueError(f"{where}: reported load delta disagrees with snapshots")
        if scope == "intra" and slot_a == slot_b and oa == ob and na == nb:
            delta = na[1] - oa[1]
        elif scope == "inter" and slot_a != slot_b:
            delta = na[1] + nb[1] - oa[1] - ob[1]
        else:
            raise ValueError(f"{where}: inconsistent route slots or snapshots")
        if float(reported_cost) != delta:
            raise ValueError(f"{where}: reported cost delta {reported_cost}, recomputed {delta}")

        if phase == "repair" and scope == "inter":
            old_excess = sum(max(route[2] - instance.capacity, 0) for route in (oa, ob))
            new_excess = sum(max(route[2] - instance.capacity, 0) for route in (na, nb))
            expected_gain = old_excess - new_excess
            if expected_gain <= 0:
                raise ValueError(f"{where}: repair move does not reduce excess")
            expected_evaluation = (delta + (delta >= 0)) / expected_gain
        else:
            expected_gain = 0
            expected_evaluation = delta
        if int(gain) != expected_gain or not equal_float(evaluation, expected_evaluation):
            raise ValueError(f"{where}: gain or candidate score disagrees with snapshots")
    return counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rust-binary", type=Path, help="existing move-replay binary")
    args = parser.parse_args()
    binary = args.rust_binary
    run(["bash", "validation/java/build.sh"])
    if binary is None:
        run(["cargo", "build", "--features", "move-replay", "--bin", "replay",
             "--target-dir", "target/move-replay"])
        binary = ROOT / "target/move-replay/debug/replay"
    with FIXTURE.open(newline="") as frozen:
        expected = list(csv.DictReader(frozen))
    if len(expected) != len(CASES):
        raise ValueError(f"{FIXTURE.name}: expected one row per fixed case")

    totals = Counter()
    for case, row in zip(CASES, expected):
        if row["instance"] != case.name or int(row["seed"]) != case.seed:
            raise ValueError(f"{FIXTURE.name}: fixture order differs from fixed cases")
        instance = read_instance(ROOT / case.file)
        java = records(run(case.java_command()))
        rust = records(run(case.rust_command(binary.resolve())))
        compare(java, rust, phase_only=False)
        counts = inspect(java, instance)
        native = inspect(rust, instance)
        frozen_counts = {kind: int(row[kind]) for kind in (*TYPES, "open")}
        if any(counts[kind] != frozen_counts[kind] or native[kind] != frozen_counts[kind]
               for kind in (*TYPES, "open")):
            raise ValueError(f"{case.label}: expected {frozen_counts}, Java {counts}, Rust {native}")
        totals.update(counts)
        print(f"{case.label}: {sum(counts[kind] for kind in TYPES)} accepted moves "
              f"matched and independently checked, {counts['open']} route openings matched")
    if any(totals[kind] == 0 for kind in TYPES):
        raise ValueError("the fixed cases must exercise all six move types")
    print(f"Total: {sum(totals[kind] for kind in TYPES)} accepted moves; "
          + ", ".join(f"{kind} {totals[kind]}" for kind in TYPES))


if __name__ == "__main__":
    main()
