#!/usr/bin/env python3
"""Build, seal, reproduce and audit the eight-CPU qualification."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

from resources import cpu_list

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PIN = "be55b6b35d1c0ba2e4bf06043146f5a1d4a43e92"
PROTOCOL = HERE / "protocol.md"


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_new(path, data):
    with path.open("x", encoding="utf-8") as out:
        json.dump(data, out, indent=2, sort_keys=True)
        out.write("\n")


def invoke(*args, cwd=ROOT):
    print("+", *args, flush=True)
    subprocess.run(args, check=True, cwd=cwd)


def read(*args, cwd=ROOT):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def sources():
    items = [ROOT / name for name in ("Cargo.toml", "Cargo.lock", "build.rs",
             "benchmarks/public/manifest.csv", "benchmarks/operational/problem.py",
             "benchmarks/operational/run.py", "benchmarks/operational/workload.py")]
    for path, pattern in [(ROOT / "src", "*.rs"), (ROOT / "candidates", "*.ails"),
                          (HERE, "*.py"), (ROOT / "tests", "*.rs")]:
        items.extend(path.rglob(pattern))
    items.extend([PROTOCOL, HERE / "selection.md"])
    return {str(p.relative_to(ROOT)): sha(p) for p in sorted(items)}


def binaries(bundle):
    return {name: bundle / "bin" / name for name in ("p8", "native")}


def check_selectors(binary):
    ids = {}
    for name in ("designed", "tuned"):
        invoke(binary, "candidate-check", name)
        info = dict(token.split("=", 1) for token in read(binary, "candidate-info", name).split())
        if info["candidate_sha256"] != sha(ROOT / "candidates" / f"frozen-{name}.ails"):
            raise ValueError(f"unrecognized compiled selector {name}")
        ids[name] = info
    return ids


def build(bundle, base):
    bundle.mkdir(parents=True, exist_ok=True)
    bins = binaries(bundle)
    (bundle / "bin").mkdir(exist_ok=True)
    if read("git", "rev-parse", "HEAD", cwd=base) != PIN:
        raise ValueError(f"reference checkout must be {PIN}")
    if read("git", "status", "--porcelain", "--untracked-files=normal", cwd=base):
        raise ValueError("reference checkout must be clean")
    if (bundle / "freeze.json").exists():
        raise ValueError("refusing to rebuild sealed binaries")
    args = ["cargo", "build", "--release", "--locked", "--offline", "--bin", "ails-rust"]
    if os.environ.get("CARGO_TARGET_DIR"):
        raise ValueError("unset CARGO_TARGET_DIR to build into isolated target directories")
    before = sources()
    for source, name in [(base, "p8"), (ROOT, "native")]:
        invoke(*args, cwd=source)
        shutil.copy2(source / "target/release/ails-rust", bins[name])
    if sources() != before:
        raise ValueError("working sources changed during compilation, discard the build and repeat")
    info = {"reference_revision": PIN, "command": args, "rustc": read("rustc", "-vV"),
            "cargo": read("cargo", "-V"), "python": sys.version,
            "flags": {k: os.environ.get(k) for k in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")},
            "selectors": {n: check_selectors(p) for n, p in bins.items()},
            "binary_sha256": {n: sha(p) for n, p in bins.items()},
            "solver_sources": {k: v for k, v in before.items()
                               if k.startswith(("src/", "candidates/", "Cargo.", "build.rs"))}}
    if (bundle / "build.json").exists():
        (bundle / "build.json").unlink()
    write_new(bundle / "build.json", info)


def protocol(bundle, finalist, cpus, cooperation_base):
    if len(cpu_list(cpus)) != 8:
        raise ValueError("the CPU list must contain exactly eight distinct IDs")
    info = json.loads((bundle / "build.json").read_text())
    src = sources()
    if info["reference_revision"] != PIN or info["solver_sources"] != {
        k: v for k, v in src.items() if k.startswith(("src/", "candidates/", "Cargo.", "build.rs"))
    }:
        raise ValueError("solver source no longer matches build record")
    files = [bundle / "build.json"]
    for name, path in binaries(bundle).items():
        if sha(path) != info["binary_sha256"][name]:
            raise ValueError(f"binary {name} differs from build record")
        files.append(path)
    inputs = bundle / "inputs/qualification"
    if not (inputs / "manifest.json").is_file():
        raise ValueError("no qualification inputs")
    files.extend(p for p in sorted(inputs.rglob("*")) if p.is_file())
    arms = ["P8", "I8"] + ([] if finalist == "I8" else [finalist])
    return {"schema": 1, "reference_revision": PIN, "sources": src,
            "artifacts": {str(p.relative_to(bundle)): sha(p) for p in files},
            "protocol": {"arms": arms, "finalist": finalist, "cooperation_base": cooperation_base,
                         "cpus": cpus, "seeds": list(range(43001, 43006)),
                         "order_seed": 702403, "planned_trials": len(arms) * 1080,
                         "planned_seconds": len(arms) * 1380, "bootstrap_seed": 63001,
                         "resamples": 10000, "primary": "public K, cold, 1000 ms"}}


def verify(bundle):
    path = bundle / "freeze.json"
    freeze = json.loads(path.read_text())
    rule = freeze["protocol"]
    actual = protocol(bundle, rule["finalist"], rule["cpus"], rule["cooperation_base"])
    if actual != freeze:
        changes = [p for category in ("sources", "artifacts")
                   for p in set(actual[category]) | set(freeze[category])
                   if actual[category].get(p) != freeze[category].get(p)]
        raise ValueError(f"qualification freeze mismatch {changes}")
    print(f"Verified freeze {sha(path)}", flush=True)
    return rule


def command(bundle, rule, resume):
    bins = binaries(bundle)
    args = [sys.executable, HERE / "run.py", "--manifest", bundle / "inputs/qualification/manifest.json",
            "--output", bundle / "qualification", "--reference", bins["p8"], "--candidate",
            bins["native"], "--checker", bins["p8"], "--cpus", rule["cpus"],
            "--build-info", bundle / "build.json", "--order-seed", str(rule["order_seed"])]
    for arm in rule["arms"]:
        args.extend(["--arm", arm])
    if "C8" in rule["arms"]:
        args.extend(["--cooperation-base", rule["cooperation_base"]])
    if resume:
        args.append("--resume")
    return args


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("action", choices=("build", "seal", "verify", "run", "audit", "reproduce"))
    ap.add_argument("directory", type=Path)
    ap.add_argument("--base", type=Path, help="clean pinned git worktree for building the reference")
    ap.add_argument("--finalist", choices=("I8", "D8", "H8", "F8", "C8"))
    ap.add_argument("--cooperation-base", choices=("independent", "diverse", "portfolio", "portfolio-alternate"),
                    default="independent")
    ap.add_argument("--cpus", default="0-7")
    ap.add_argument("--resume", action="store_true")
    opts = ap.parse_args()
    bundle = opts.directory.resolve()
    if opts.action in ("build", "reproduce"):
        if not opts.base:
            ap.error("--base required for reference build")
        if opts.action == "reproduce" and bundle.exists():
            ap.error("reproduce requires a fresh directory")
        build(bundle, opts.base.resolve())
        if opts.action == "build":
            return
        invoke(sys.executable, HERE / "workload.py", "build", bundle / "inputs",
               "--checker", binaries(bundle)["p8"])
    if opts.action in ("seal", "reproduce"):
        if not opts.finalist:
            ap.error("--finalist required to seal the selected method")
        if (bundle / "qualification").exists():
            ap.error("cannot freeze after opening qualification")
        write_new(bundle / "freeze.json", protocol(bundle, opts.finalist, opts.cpus, opts.cooperation_base))
    rule = verify(bundle)
    if opts.action in ("run", "reproduce"):
        invoke(*command(bundle, rule, opts.resume))
        verify(bundle)
    if opts.action in ("audit", "run", "reproduce"):
        out = bundle / "qualification"
        bins = binaries(bundle)
        settings = json.loads((out / "settings.json").read_text())
        if (settings["arms"] != rule["arms"] or settings["phase"] != "qualification"
                or settings["build_info"] != json.loads((bundle / "build.json").read_text())
                or settings["cpu_mask"] != sorted(cpu_list(rule["cpus"]))
                or settings["order_seed"] != rule["order_seed"]
                or settings["rotate_portfolio"] or settings["profile"]
                or settings["restarts"] != 8 or settings["launch_reserve_ms"] != 4
                or settings["reference_commit"] != PIN
                or ("C8" in rule["arms"] and settings["cooperation_base"] != rule["cooperation_base"])
                or len(settings["blocks"]) * len(rule["arms"]) != rule["planned_trials"]
                or sorted({b["seed"] for b in settings["blocks"]}) != rule["seeds"]):
            raise ValueError("trial schedule differs from frozen protocol")
        invoke(sys.executable, HERE / "audit.py", out, "--manifest", bundle / "inputs/qualification/manifest.json",
               "--reference", bins["p8"], "--candidate", bins["native"], "--checker", bins["p8"])
        print("Finalist", rule["finalist"], "planned trials", rule["planned_trials"])


if __name__ == "__main__":
    main()
