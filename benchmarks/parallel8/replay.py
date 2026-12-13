#!/usr/bin/env python3
"""Fixed-work oracle. Compare all eight private results with a clean serial build."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def route_fingerprint(raw):
    result = 0xCBF29CE484222325
    for line in raw.splitlines():
        if not line.startswith(b"route "):
            continue
        customers = list(map(int, line.split()[2:]))
        if customers:
            for number in [len(customers), *customers]:
                for byte in number.to_bytes(8, "little", signed=True):
                    result = ((result ^ byte) * 0x100000001B3) & ((1 << 64) - 1)
    return result


def execute(args):
    proc = subprocess.run(args, capture_output=True, timeout=90)
    if proc.returncode not in (0, 3):
        raise RuntimeError(f"{args}: {proc.stderr.decode()}")
    fields = dict(item.split("=", 1) for item in proc.stderr.decode().splitlines()[-1].split()
                  if "=" in item)
    return proc.stdout, fields


def fixtures():
    sample = ROOT / "vendor/ails-java/data/E-n22-k4.vrp"
    for selector, seed, count in (("en", 0, 0), ("baseline", 41, 3), ("pfd", 1 << 48, 7),
                                  ("ddd", (1 << 64) - 1, 11), ("seed", 0, 10),
                                  ("designed", 77, 9), ("tuned", 55, 8)):
        yield sample, ["--exact-routes", "4"], selector, seed, count
    yield sample, ["--max-routes", "5", "--unrounded"], "en", 42, 13
    yield ROOT / "fixtures/lower-row.vrp", ["--exact-routes", "2"], "ddd", 1, 8
    yield ROOT / "benchmarks/public/data/X-n101-k25.vrp", ["--max-routes", "25"], "en", 41001, 5
    train = ROOT / "evidence/operational/inputs/train"
    for i, day in enumerate(json.loads((train / "manifest.json").read_text())["days"]):
        policy = "--exact-routes" if day["fleet_policy"] == "exactly" else "--max-routes"
        yield train / day["instance"], [policy, str(day["fleet"]), "--previous",
                                       str(train / day["previous"])], "en", 41001 + i, 4


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def compare(reference, native):
    results = []
    with tempfile.TemporaryDirectory() as tmp:
        for i, (path, opts, selector, seed, count) in enumerate(fixtures()):
            stats = Path(tmp) / f"{i}.json"
            args = ["solve", path, *opts, "--selector", selector, "--iterations", str(count)]
            winning_bytes, _ = execute([native, *args, "--seed", str(seed), "--threads", "8",
                                        "--strategy", "independent", "--parallel-stats", stats])
            workers = json.loads(stats.read_text())["workers"]
            require([w["worker_id"] for w in workers] == list(range(8)), (path, workers))
            require(workers[0]["seed"] == seed, (path, "changed master seed"))
            require(len({((w["seed"] + offset) % (1 << 48)) for w in workers
                         for offset in range(5)}) == 40, (path, "overlapping streams"))
            eligible = []
            for w in workers:
                raw, fields = execute([reference, *args, "--seed", str(w["seed"])])
                for key in ("iterations", "repairs", "failed_repairs", "accepted_moves",
                            "warm_start", "restarts"):
                    require(str(w[key]) == fields[key], (path, key, w, fields))
                if not raw:
                    require(w["best_cost"] is None and w["best_route_hash"] is None,
                            (path, "unexpected result", w))
                    continue
                cost = float(raw.splitlines()[-1].split()[1])
                require(w["best_cost"] == cost and w["best_route_hash"] == route_fingerprint(raw),
                        (path, "worker result", w, cost, route_fingerprint(raw)))
                eligible.append((cost, w["worker_id"], raw))
            best = min(eligible) if eligible else (None, None, b"")
            require(best[2] == winning_bytes, (path, "winner differs from replay", best[:2]))
            results.append(dict(instance=path.name, seed=seed, selector=selector, iterations=count,
                                winner=best[1], cost=best[0], feasible_workers=len(eligible),
                                sha256=hashlib.sha256(winning_bytes).hexdigest()))
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    results = compare(args.reference.resolve(), args.candidate.resolve())
    if args.out:
        args.out.write_text(json.dumps(results, indent=2) + "\n")
    print(f"{len(results)} fixed-work dispatches, {len(results)*8} worker replays matched")
