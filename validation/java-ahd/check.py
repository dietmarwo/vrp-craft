#!/usr/bin/env python3
"""Compare reconstructed Java AHD end to end with the native Rust solver."""

import argparse
from collections import Counter
import itertools
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "parity"))

from check import (  # noqa: E402
    CASES as BASE_CASES, DIAGNOSTICS, EVENTS, ROOT, Case, compare, read_instance, records, run, verify,
)

SELECTORS = ("seed", "pfd", "ddd", "en")
AHD_EVENTS = EVENTS | {"selector", "selector_rng"}


class SparseCase(Case):
    @property
    def file(self):
        return "validation/java-ahd/fixtures/sparse-line.vrp"


CASES = BASE_CASES + (
    Case("X-n101-k25", 7, 6, 10, 3, 10),
    SparseCase("sparse-line", 0, 4, 6, 3),
)


def java_command(case, selector):
    baseline = case.java_command()
    return baseline[:2] + [
        "-Dreplay.trace=true", *baseline[2:4], "target/java/ahd.jar",
        *baseline[5:], "-selector", selector,
    ]


def check_selector_records(events, selector, iterations):
    selections = []
    removed = {}
    counts = Counter()
    for event in events:
        if event[0] == "selector":
            selections.append(event)
        elif event[0] == "removed":
            removed[event[1]] = event[2]
    if len(selections) != iterations:
        raise ValueError(f"{selector}: expected {iterations} selector calls, got {len(selections)}")
    for step, event in enumerate(selections, 1):
        _, iteration, name, quota, status, raw, chosen = event
        if iteration != str(step) or name != selector:
            raise ValueError(f"unexpected selection event {event}")
        ids = list(map(int, chosen.split(","))) if chosen else []
        if len(ids) != int(quota) or len(set(ids)) != len(ids) or any(id <= 0 for id in ids):
            raise ValueError(f"invalid chosen customer sequence {event}")
        if (status == "ok" and raw != chosen
                or status == "completed" and ids != list(range(1, int(quota) + 1))
                or status not in {"ok", "completed"}):
            raise ValueError(f"invalid selector adaptation {event}")
        if removed.get(iteration) != chosen:
            raise ValueError(f"removal order did not follow chosen sequence {event}")
        counts[status] += 1
        if status == "completed":
            raw_ids = list(map(int, raw.split(","))) if raw else []
            if not raw_ids:
                counts["no_raw_sequence"] += 1
            if 0 in raw_ids:
                counts["depot"] += 1
            if len(set(raw_ids)) != len(raw_ids):
                counts["duplicate"] += 1
    return counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--selector", choices=SELECTORS, help="qualify one published selector")
    parser.add_argument("--case", type=int, choices=range(len(CASES)), help="run one numbered case")
    parser.add_argument("--sweep", type=int, default=0, metavar="N",
                        help="also qualify N seeds on each of the three inputs")
    parser.add_argument("--rust-binary", type=Path, help="existing replay binary with move-replay")
    parser.add_argument("--java-only", action="store_true", help="skip the Rust comparison")
    args = parser.parse_args()
    if args.sweep < 0 or args.case is not None and args.sweep:
        parser.error("choose either --case or a nonnegative --sweep")
    run(["bash", "validation/java-ahd/build.sh"])
    binary = args.rust_binary
    if not args.java_only and binary is None:
        cargo_target = ROOT / "target/java-ahd-replay"
        run(["cargo", "build", "--bin", "replay", "--features", "move-replay",
             "--target-dir", str(cargo_target)])
        binary = cargo_target / "debug/replay"
    elif binary is not None:
        binary = binary.resolve()

    chosen = (args.selector,) if args.selector is not None else SELECTORS
    cases = CASES if args.case is None else (CASES[args.case],)
    if args.sweep:
        cases += tuple(
            Case(name, 104729 * index - 4096, 6, varphi, 3)
            for name, varphi in (("X-n10", 9), ("E-n22-k4", 20), ("X-n101-k25", 40))
            for index in range(args.sweep)
        )
    totals = {selector: Counter() for selector in chosen}
    errors = 0
    for selector, case in itertools.product(chosen, cases):
        java_args = java_command(case, selector)
        rust_args = None if args.java_only else case.rust_command(binary) + ["true", selector]
        try:
            java = records(run(java_args), AHD_EVENTS | DIAGNOSTICS)
            instance = read_instance(ROOT / case.file)
            verify(java, instance, case.iterations)
            counts = check_selector_records(java, selector, case.iterations)
            if args.java_only:
                if java != records(run(java_args), AHD_EVENTS | DIAGNOSTICS):
                    raise ValueError("two seeded Java runs produced different traces")
                count = len(java)
            else:
                rust = records(run(rust_args), AHD_EVENTS | DIAGNOSTICS)
                count = compare(java, rust, False, AHD_EVENTS)
                verify(rust, instance, case.iterations)
            totals[selector].update(counts)
            totals[selector].update(cases=1, events=count,
                                    moves=sum(event[0] == "move" for event in java),
                                    openings=sum(event[0] == "open" for event in java))
            print(f"{selector}, {case.label}: {count} events, "
                  f"{counts['completed']} fallback(s); route checks passed", flush=True)
        except (RuntimeError, ValueError, subprocess.TimeoutExpired) as error:
            errors += 1
            print(f"{selector}, {case.label}: {error}", file=sys.stderr)
            print(f"Java: {' '.join(java_args)}", file=sys.stderr)
            if rust_args is not None:
                print(f"Rust: {' '.join(rust_args)}", file=sys.stderr)
    print("selector\tcases\tevents\tmoves\topenings\tvalid\tfallbacks\tdepot\tduplicate\tno_raw")
    for selector, total in totals.items():
        fields = ("cases", "events", "moves", "openings", "ok", "completed",
                  "depot", "duplicate", "no_raw_sequence")
        print(selector, *(total[field] for field in fields), sep="\t")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
