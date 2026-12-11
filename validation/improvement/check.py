#!/usr/bin/env python3
"""Replay repair and local search from the same randomized state in Java and Rust."""
import argparse
import math
import os
from pathlib import Path
import random
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
PROJECT = HERE.parent.parent


def build(work):
    java_sources = sorted((PROJECT / "vendor/ails-java/src").rglob("*.java"))
    subprocess.run(
        [os.environ.get("JAVAC", "javac"), "-encoding", "UTF-8", "-d", work,
         HERE / "PhaseReplay.java", *java_sources],
        check=True,
    )
    cargo_target = work / "cargo"
    subprocess.run(
        [os.environ.get("CARGO", "cargo"), "build", "--lib",
         "--manifest-path", PROJECT / "Cargo.toml", "--target-dir", cargo_target],
        check=True,
    )
    rust_replay = work / "rust-replay"
    subprocess.run(
        [os.environ.get("RUSTC", "rustc"), "--edition=2021", HERE / "replay.rs",
         "--extern", f"ails_rust={cargo_target}/debug/libails_rust.rlib",
         "-L", f"dependency={cargo_target}/debug/deps", "-o", rust_replay],
        check=True,
    )
    return [os.environ.get("JAVA", "java"), "-cp", work, "PhaseReplay"], [rust_replay]


def write_fixture(path, rng):
    n = 15
    capacity = 16
    points = [(rng.randrange(15), rng.randrange(15)) for _ in range(n)]
    demand = [0] + [rng.randrange(1, 8) for _ in range(n - 1)]
    lines = [
        f"DIMENSION : {n}",
        f"CAPACITY : {capacity}",
        "EDGE_WEIGHT_TYPE : EUC_2D",
        "NODE_COORD_SECTION",
    ]
    lines.extend(f"{i} {x} {y}" for i, (x, y) in enumerate(points, 1))
    lines.append("DEMAND_SECTION")
    lines.extend(f"{i} {d}" for i, d in enumerate(demand, 1))
    lines.extend(["DEPOT_SECTION", "1", "-1", "EOF"])
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return capacity, demand


def generate_states(rng, capacity, demand, count):
    dimension = len(demand)
    for phase in ("L", "R"):
        for _ in range(count):
            order = list(range(1, dimension))
            rng.shuffle(order)
            if phase == "L":
                routes = [[] for _ in range(6)]
                for node in order:
                    eligible = [
                        route for route in routes
                        if sum(demand[k] for k in route) + demand[node] <= capacity
                    ]
                    rng.choice(eligible).append(node)
                mask = "".join(
                    rng.choices("01", weights=(3, 7), k=dimension + len(routes))
                )
            else:
                routes = [[] for _ in range(math.ceil(sum(demand) / capacity))]
                for node in order:
                    rng.choice(routes).append(node)
                mask = "1" * (dimension + len(routes))
            encoded = ";".join(",".join(map(str, route)) for route in routes)
            yield f"{phase} {mask} {encoded}"


def invoke(command, args, states):
    process = subprocess.run(
        [*command, *args], input="\n".join(states) + "\n",
        text=True, capture_output=True,
    )
    if process.returncode:
        raise RuntimeError(f"{command[0]} exited with {process.returncode}\n{process.stderr}")
    return [
        line.split("\t")[1:] for line in process.stdout.splitlines()
        if line.startswith("result\t")
    ]


def compare(work, java, rust, fixtures, states_per_phase):
    rng = random.Random(463760)
    for rounded in ("true", "false"):
        matched = 0
        objective_differences = 0
        for fixture_index in range(fixtures):
            fixture = work / "random.vrp"
            capacity, demand = write_fixture(fixture, rng)
            states = list(generate_states(rng, capacity, demand, states_per_phase))
            varphi = rng.randrange(2, len(demand))
            args = [fixture, str(varphi), rounded]
            expected = invoke(java, args, states)
            actual = invoke(rust, args, states)
            for index, (state, oracle, native) in enumerate(
                zip(states, expected, actual, strict=True)
            ):
                objective_j, routes_j = oracle
                objective_r, routes_r = native
                tolerance = 0.0 if rounded == "true" else 1e-9
                objective_j, objective_r = float(objective_j), float(objective_r)
                if routes_j != routes_r or not math.isclose(
                    objective_j, objective_r, rel_tol=0.0, abs_tol=tolerance
                ):
                    raise RuntimeError(
                        f"Diverged for {rounded=}, {fixture_index=}, {index=}, {varphi=}\n"
                        f"State {state}\nJava {oracle}\nRust {native}\n"
                        f"{fixture.read_text(encoding='utf-8')}"
                    )
                objective_differences += objective_j != objective_r
                matched += 1
        print(
            f"{rounded=} matched {matched} route outputs, "
            f"{objective_differences} objective differences within absolute tolerance 1e-9"
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="run all 2,400 states")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ails-improvement-") as directory:
        work = Path(directory)
        java, rust = build(work)
        compare(work, java, rust, 10 if args.full else 2, 60 if args.full else 5)


if __name__ == "__main__":
    main()
