#!/usr/bin/env python3
"""Compare Rust and Java on frozen and randomized selector snapshots."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import random
import struct
import subprocess
import tempfile


SELECTORS = ("seed", "pfd", "ddd", "en")
HEADER = (
    "case\tselector\tquota\twork_limit\trandom\tdistances\tknn\troutes\tdemands\tineligible"
)
HERE = Path(__file__).resolve().parent
PROJECT = HERE.parent.parent


def pack_rows(rows):
    return ";".join(",".join(map(str, row)) or "-" for row in rows)


def generated_cases(path, count):
    # Generation seed is independent of the Java-compatible selector seeds.
    cases = random.Random(260223092)
    with path.open("w") as fixture:
        print(HEADER, file=fixture)
        for selector in SELECTORS:
            for index in range(count):
                size = cases.randint(2, 22)
                coords = [(cases.randrange(13), cases.randrange(13)) for _ in range(size)]
                unit = cases.choice((0.25, 1, 2, 5))
                distances = [
                    [unit * (abs(x - ox) + abs(y - oy)) for ox, oy in coords]
                    for x, y in coords
                ]
                demand = [0] + [cases.randrange(50) for _ in coords[1:]]
                customer_order = list(range(1, size))
                cases.shuffle(customer_order)
                routes = [[customer_order[0]]]
                for customer in customer_order[1:]:
                    if cases.randrange(4) == 0:
                        routes.append([])
                    routes[-1].append(customer)
                quota = cases.randint(0, min(5, size - 1))
                neighbors = []
                for customer, row in enumerate(distances):
                    ids = [node for node in range(1, size) if node != customer]
                    ids.sort(key=row.__getitem__)
                    # Keep rows long enough for valid full-neighborhood fixtures.
                    if customer:
                        ids.append(customer)
                    neighbors.append(ids)
                knn = pack_rows(neighbors)
                mask = "-"
                limit = 1024
                if index % 8 == 0:
                    knn = "auto"  # Raw depot entries and self-excluding rows.
                    quota = cases.randint(0, size)
                    marked = sorted(cases.sample(customer_order, cases.randrange(size)))
                    mask = ",".join(map(str, marked)) if marked else "-"
                    limit = cases.randint(8, 80)
                seed = cases.randrange(-(1 << 63), 1 << 63)
                cols = (
                    f"{selector}_{index:04}", selector, quota, limit, f"seed:{seed}",
                    pack_rows(distances), knn, pack_rows(routes), ",".join(map(str, demand)), mask,
                )
                print(*cols, sep="\t", file=fixture)


def java_draw_to_bits(draw):
    kind, _, value = draw.partition(":")
    if kind in ("f", "d"):
        return f"{kind}:" + struct.pack(f">{kind}", float.fromhex(value)).hex()
    return draw


def subprocess_rows(command):
    output = subprocess.run(command, cwd=PROJECT, check=True, text=True, stdout=subprocess.PIPE)
    return [json.loads(line) for line in output.stdout.splitlines()]


def compare_rows(label, java_rows, rust_rows):
    counts = defaultdict(Counter)
    if len(java_rows) != len(rust_rows):
        raise SystemExit(f"{label}: different record counts {len(java_rows)} and {len(rust_rows)}")
    for java, rust in zip(java_rows, rust_rows):
        java["draws"] = [java_draw_to_bits(draw) for draw in java["draws"]]
        for field in java.keys() | rust.keys():
            if java.get(field) != rust.get(field):
                raise SystemExit(
                    f"{label} case {java['case']}: field {field}\n"
                    f"Java: {java.get(field)}\nRust: {rust.get(field)}"
                )
        counts[java["selector"]][java["status"]] += 1
    print(label)
    print("selector\tsequence\tinvalid_output\texception\twork_limit\ttotal")
    for selector in SELECTORS:
        statuses = counts[selector]
        print(selector, *(statuses[status] for status in ("sequence", "invalid_output", "exception", "work_limit")),
              sum(statuses.values()), sep="\t")
    return counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cases", type=int, default=1600, help="generated seeded cases per selector")
    args = parser.parse_args()
    if args.cases < 1:
        parser.error("--cases must be positive")
    # An explicit target directory keeps the binary location stable if Cargo
    # is otherwise configured to use a shared build directory.
    target = PROJECT / "target"
    subprocess.run(["cargo", "build", "--quiet", "--release", "--bin", "selector-replay",
                    "--target-dir", target], cwd=PROJECT, check=True)
    rust_bin = target / "release/selector-replay"
    with tempfile.TemporaryDirectory() as work:
        frozen = HERE / "fixtures/selectors.tsv"
        bridge = Path(work) / "bridge.tsv"
        with bridge.open("w") as fixture:
            subprocess.run([HERE / "bridge.sh", "--fixtures"], cwd=PROJECT, check=True, stdout=fixture)
        generated = Path(work) / "generated.tsv"
        generated_cases(generated, args.cases)
        compare_rows("Frozen selector examples", subprocess_rows([HERE / "replay.sh", frozen]),
                     subprocess_rows([rust_bin, frozen]))
        compare_rows("Native upstream Solution snapshot", subprocess_rows([HERE / "bridge.sh"]),
                     subprocess_rows([rust_bin, bridge]))
        counts = compare_rows("Generated seeded selector comparisons",
                              subprocess_rows([HERE / "replay.sh", generated]),
                              subprocess_rows([rust_bin, generated]))
        if args.cases >= 1600 and any(counts[selector]["sequence"] < 1000 for selector in SELECTORS):
            raise SystemExit("Fewer than 1000 successful generated comparisons for a selector")


if __name__ == "__main__":
    main()
