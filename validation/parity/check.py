#!/usr/bin/env python3
"""Compare the Java and Rust iteration-budget AILS-II traces."""

import argparse
from dataclasses import dataclass
import hashlib
import itertools
import math
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
JAVA_FIXTURES = ROOT / "validation" / "java" / "fixtures"
EVENTS = {"rng", "state", "removed", "ordered", "adapt", "result"}
DIAGNOSTICS = {"move", "open"}
FEASIBLE_PHASES = {"repair", "local", "reference", "best"}


@dataclass(frozen=True)
class Case:
    name: str
    seed: int
    iterations: int
    varphi: int
    gamma: int
    knn_limit: int = 100

    @property
    def file(self):
        return f"vendor/ails-java/data/{self.name}.vrp"

    @property
    def label(self):
        return f"{self.name}, seed {self.seed}, {self.iterations} iterations"

    def java_command(self, seeded=True):
        args = ["java"]
        if seeded:
            args += [f"-Dreplay.seed={self.seed}", "-Dreplay.moves=true"]
        jar = "seeded.jar" if seeded else "pristine.jar"
        return args + [
            "-jar", f"target/java/{jar}", "-file", self.file, "-rounded", "true",
            "-limit", str(self.iterations), "-stoppingCriterion", "Iteration",
            "-best", "-1", "-varphi", str(self.varphi), "-gamma", str(self.gamma),
            "-knnLimit", str(self.knn_limit),
        ]

    def rust_command(self, binary):
        return [
            str(binary), self.file, str(self.seed), str(self.iterations),
            str(self.varphi), str(self.gamma), str(self.knn_limit),
        ]


SNAPSHOT = Case("E-n22-k4", 0, 1, 20, 30)
CASES = (
    Case("X-n10", 0, 1, 9, 30),
    Case("X-n10", 4096, 12, 9, 3),
    SNAPSHOT,
    Case("E-n22-k4", 4096, 12, 20, 3),
    Case("X-n101-k25", 7, 12, 40, 3),
)


def run(command):
    result = subprocess.run(
        command, cwd=ROOT, text=True, capture_output=True, timeout=60, check=False,
    )
    if result.returncode:
        raise RuntimeError(f"{' '.join(map(str, command))}\n{result.stdout}{result.stderr}")
    return result.stdout


def records(output, events=EVENTS | DIAGNOSTICS):
    return [
        tuple(line.split("\t")) for line in output.splitlines()
        if "\t" in line and line.split("\t", 1)[0] in events
    ]


@dataclass
class Instance:
    capacity: int
    demands: list
    costs: list


def read_instance(path):
    """Parse the small symmetric test corpus independently of either solver."""
    fields = {}
    sections = {}
    key = None
    for line in path.read_text().splitlines():
        line = line.strip()
        if line == "EOF":
            break
        if not line:
            continue
        if line.endswith("_SECTION"):
            key = line
            sections[key] = []
        elif key is None:
            name, value = line.split(":", 1)
            fields[name.strip()] = value.strip()
        else:
            sections[key].append(line.split())
    n = int(fields["DIMENSION"])
    demands = [int(value) for _, value in sections["DEMAND_SECTION"]]
    if len(demands) != n or sections["DEPOT_SECTION"][0] != ["1"]:
        raise ValueError(f"{path}: expected sequential demand rows and depot 1")
    if fields["EDGE_WEIGHT_TYPE"] == "EUC_2D":
        coords = [tuple(map(float, row[1:])) for row in sections["NODE_COORD_SECTION"]]
        costs = [[math.floor(math.dist(a, b) + 0.5) for b in coords] for a in coords]
    elif fields["EDGE_WEIGHT_TYPE"] == "EXPLICIT" and fields["EDGE_WEIGHT_FORMAT"] == "LOWER_ROW":
        values = [int(value) for row in sections["EDGE_WEIGHT_SECTION"] for value in row]
        if len(values) != n * (n - 1) // 2:
            raise ValueError(f"{path}: wrong matrix size")
        costs = [[0] * n for _ in range(n)]
        values = iter(values)
        for i in range(1, n):
            for j in range(i):
                costs[i][j] = costs[j][i] = next(values)
    else:
        raise ValueError(f"{path}: unsupported instance format")
    return Instance(int(fields["CAPACITY"]), demands, costs)


def verify(records, instance, iterations):
    finals = [record for record in records if record[0] == "result"]
    if len(finals) != 1:
        raise ValueError(f"expected exactly one final result, got {len(finals)}")
    if finals[0][1] != str(iterations):
        raise ValueError(f"expected {iterations} iterations, got {finals[0][1]}")
    if any(record[0] == "state" for record in records):
        phases = [(record[1], record[2]) for record in records if record[0] == "state"]
        expected = [("0", phase) for phase in ("construct", "repair", "local", "reference", "best")]
        expected += [
            (str(iteration), phase)
            for iteration in range(1, iterations + 1)
            for phase in ("perturb", "repair", "local", "reference", "best")
        ]
        if phases != expected:
            raise ValueError("state records are missing or out of phase order")
    best_states = [event for event in records if event[0] == "state" and event[2] == "best"]
    if best_states:
        best = best_states[-1]
        if finals[0][1:] != (best[1], *best[3:]):
            raise ValueError("final result disagrees with last best state")
    for record in records:
        if record[0] == "state":
            _, iteration, phase, reported_cost, routes = record
        elif record[0] == "result":
            _, iteration, reported_cost, routes = record
            phase = "best"
        else:
            continue
        customers = []
        cost = 0
        for route in routes.split(";"):
            ids = [int(value) for value in route.split(",")]
            if len(ids) < 2 or ids[0] != 0 or ids[-1] != 0:
                raise ValueError(f"{iteration} {phase}: route lacks depot endpoints {route}")
            if any(not 0 < node < len(instance.demands) for node in ids[1:-1]):
                raise ValueError(f"{iteration} {phase}: invalid internal ID in {route}")
            load = sum(instance.demands[node] for node in ids[1:-1])
            if phase in FEASIBLE_PHASES and (len(ids) < 3 or load > instance.capacity):
                raise ValueError(f"{iteration} {phase}: invalid route {route} with load {load}")
            cost += sum(instance.costs[a][b] for a, b in zip(ids, ids[1:]))
            customers.extend(ids[1:-1])
        if sorted(customers) != list(range(1, len(instance.demands))):
            raise ValueError(f"{iteration} {phase}: customers missing or duplicated")
        if cost != int(reported_cost):
            raise ValueError(f"{iteration} {phase}: recomputed cost {cost}, reported {reported_cost}")


def equal_float(expected, actual):
    a, b = float(expected), float(actual)
    return math.isclose(a, b, rel_tol=1e-12, abs_tol=1e-12) or (
        math.isnan(a) and math.isnan(b)
    )


def comparable(java, rust):
    if java == rust:
        return True
    if java is None or rust is None or java[0] != rust[0]:
        return False
    if java[0] == "adapt":
        # Math.pow and powf can differ by one ulp. Keep the integer threshold exact.
        return (len(java) == len(rust) == 8 and java[1:3] == rust[1:3]
                and java[6:] == rust[6:]
                and all(equal_float(a, b) for a, b in zip(java[3:6], rust[3:6])))
    if java[0] == "move":
        # Feasibility ratios are the only noninteger fields in rounded replay.
        return (len(java) == len(rust) == 17 and java[:9] == rust[:9]
                and java[10:] == rust[10:] and equal_float(java[9], rust[9]))
    return False


def compare(java, rust, phase_only, events=EVENTS):
    kinds = events if phase_only else events | DIAGNOSTICS
    indexed_java = [(i, event) for i, event in enumerate(java) if event[0] in kinds]
    filtered_rust = [event for event in rust if event[0] in kinds]
    for index, (expected, actual) in enumerate(itertools.zip_longest(indexed_java, filtered_rust)):
        source, event = expected if expected is not None else (len(java), None)
        if comparable(event, actual):
            continue
        details = [
            f"first difference at event {index + 1}",
            f"Java: {format_event(event)}",
            f"Rust: {format_event(actual)}",
        ]
        for recent in filtered_rust[max(0, index - 2):index]:
            details.append(f"previous matching event: {format_event(recent)}")
        if phase_only:
            context = [recent for recent in java[:source] if recent[0] in DIAGNOSTICS]
            for recent in context[-5:]:
                details.append(f"preceding Java diagnostic: {format_event(recent)}")
        raise ValueError("\n".join(details))
    return len(indexed_java)


def format_event(event):
    return repr(event) if event is not None else "<end of trace>"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--java-only", action="store_true", help="build and qualify the Java baseline")
    parser.add_argument("--rust-binary", type=Path, help="already-built replay binary")
    parser.add_argument("--phase-only", action="store_true", help="compare phase and RNG events without move diagnostics")
    parser.add_argument("--sweep", type=int, default=0, metavar="N",
                        help="also compare N seeds per instance, with six iterations each")
    parser.add_argument("--case", type=int, choices=range(len(CASES)), help="run one numbered case")
    args = parser.parse_args()
    if args.sweep < 0:
        parser.error("--sweep must be nonnegative")
    if args.case is not None and args.sweep:
        parser.error("--case and --sweep are mutually exclusive")
    run(["bash", "validation/java/build.sh"])
    binary = args.rust_binary
    if not args.java_only and binary is None:
        cargo = ["cargo", "build", "--bin", "replay"]
        if not args.phase_only:
            cargo += ["--features", "move-replay"]
        run(cargo)
        binary = ROOT / "target/debug/replay"
    elif binary is not None:
        binary = binary.resolve()

    snapshot = records((JAVA_FIXTURES / "replay-E-n22-k4-seed0.tsv").read_text())
    instance = read_instance(ROOT / SNAPSHOT.file)
    verify(records(run(SNAPSHOT.java_command(seeded=False))), instance, SNAPSHOT.iterations)
    pristine = (JAVA_FIXTURES / "pristine-E-n22-k4.txt").read_text()
    digest = hashlib.sha256((ROOT / SNAPSHOT.file).read_bytes()).hexdigest()
    if f"{digest}  {SNAPSHOT.file}" not in pristine.splitlines():
        raise ValueError("saved pristine sample instance hash has changed")
    verify(records(pristine), instance, SNAPSHOT.iterations)

    errors = 0
    total_events = 0
    total_moves = 0
    total_openings = 0
    cases = CASES if args.case is None else (CASES[args.case],)
    if args.sweep:
        cases += tuple(
            Case(name, 104729 * index - 4096, 6, varphi, 3)
            for name, varphi in (("X-n10", 9), ("E-n22-k4", 20), ("X-n101-k25", 40))
            for index in range(args.sweep)
        )
    for case in cases:
        java_command = case.java_command()
        try:
            java = records(run(java_command))
            if java != records(run(java_command)):
                raise ValueError("two seeded Java runs produced different traces")
            if case == SNAPSHOT and java != snapshot:
                raise ValueError("seeded Java trace drifted from the saved one-iteration replay")
            instance = read_instance(ROOT / case.file)
            verify(java, instance, case.iterations)
            if args.java_only:
                print(f"{case.label}: Java replay and route checks passed")
                continue
            rust_command = case.rust_command(binary)
            rust = records(run(rust_command))
            checked_events = compare(java, rust, args.phase_only)
            verify(rust, instance, case.iterations)
            total_events += checked_events
            if not args.phase_only:
                total_moves += sum(event[0] == "move" for event in rust)
                total_openings += sum(event[0] == "open" for event in rust)
            print(f"{case.label}: {checked_events} matched events; route checks passed")
        except (RuntimeError, ValueError, subprocess.TimeoutExpired) as error:
            errors += 1
            print(f"{case.label}: {error}", file=sys.stderr)
            print(f"Java: {' '.join(java_command)}", file=sys.stderr)
            if not args.java_only:
                print(f"Rust: {' '.join(case.rust_command(binary))}", file=sys.stderr)
    if not args.java_only and not errors:
        print(f"{len(cases)} cases, {sum(case.iterations for case in cases)} iterations, "
              f"{total_events} matched events", end="")
        if not args.phase_only:
            print(f", including {total_moves} applied moves and {total_openings} route openings",
                  end="")
        print()
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
