"""Run fixed-work native ILS ablations using isolated release builds."""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "benchmarks" / "vrpddp"))

from generate import DEFAULT_SIZES, encoded, instance
from verify import measure


CONTROLLER = "src/vrpddp/ils/controller.rs"
LOCAL = "src/vrpddp/ils/local.rs"
STATE = "src/vrpddp/ils/state.rs"
CLI = "src/bin/vrpddp.rs"
INPUTS = ("Cargo.toml", "Cargo.lock", "build.rs", "LICENSE", "candidates", "src")
ARMS = ("reference", "hard_capacity", "no_history", "no_exhaustive_best", "no_perturbation")
MODES = ("joint", "separate")

# The driver preserves the normal native JSON parser, serializer and checker.
# Only this isolated copy dispatches to the experimental strategy.
CLI_EDITS = (
    ('use ails_rust::vrpddp::{solve, Instance, Options, Route, Solution};',
     'use ails_rust::vrpddp::{solve_traced, Instance, Options, Route, Solution, Strategy};'),
    ('''    if let Some(limit) = args.options.time_limit {
        let output_margin = (limit / 50).min(Duration::from_millis(150));
        args.options.time_limit = Some(limit.saturating_sub(started.elapsed() + output_margin));
    }
''', ''),
    ('    let Some(mut args) = args()? else {', '    let Some(args) = args()? else {'),
    ('    let outcome = solve(&inst, &args.options, warm.as_ref())?;',
     '''    let strategy: Strategy = env::var("VRPDDP_ABLATION_MODE")?.parse()?;
    let (outcome, traces) = solve_traced(&inst, &args.options, warm.as_ref(), strategy)?;
    if let Some(worker) = traces.first() {
        let trace = &worker.trace;
        let feasible = trace.first_feasible.map(|(iteration, time)| (iteration, time.as_secs_f64()));
        let best = trace.best_events.iter()
            .map(|&(iter, time, cost)| format!("[{iter},{},{cost}]", time.as_secs_f64()))
            .collect::<Vec<_>>().join(",");
        let updates = trace.penalty_updates.iter()
            .map(|&(iter, penalty, feasible)| format!("[{iter},{penalty},{feasible}]"))
            .collect::<Vec<_>>().join(",");
        let first = feasible.map_or("null".into(), |(iter, time)| format!("[{iter},{time}]"));
        let candidates = trace.feasible_candidates;
        let full = trace.full_scans;
        let restricted = trace.restricted_scans;
        let restarts = trace.restarts;
        eprintln!(
            r#"{{"first_feasible":{first},"feasible_candidates":{candidates},"full_scans":{full},"restricted_scans":{restricted},"restarts":{restarts},"best_events":[{best}],"penalty_updates":[{updates}],"attempted_moves":{:?},"accepted_moves":{:?}}}"#,
            trace.attempted_moves, trace.accepted_moves
        );
    }'''),
)

# The hard-capacity arm ranks every overloaded proposed route behind all
# feasible routes. It keeps an initially feasible cover and rolls back a
# perturbation if no eligible feasible insertion remains. With no overloads
# in the trajectory, neither the controller nor the local search applies a
# soft penalty. The initial seed and instance are shared among all arms.
HARD_CAPACITY_EDITS = {
    STATE: (
        ('(excess as f64 * coefficient) as i128',
         '''if excess != 0 {
            // Exceeds the distance bound established by Model::new.
            1_i128 << 110
        } else {
            0
        }'''),
        ('fn trunc_penalty(excess: i128, coefficient: f64) -> i128 {',
         'fn trunc_penalty(excess: i128, _coefficient: f64) -> i128 {'),
    ),
    CONTROLLER: (
        ('    let mut current = State::random(&model, &mut rng);',
         '''    let mut current = State::random(&model, &mut rng);
    if !current.score().feasible() {
        let routes = (1..=inst.n()).map(|i| match mode {
            IlsMode::Joint => vec![i],
            IlsMode::Separate => vec![i, i + inst.n()],
        }).collect();
        current = State::new(&model, routes);
    }'''),
        ('if let Some(feasible_in_batch) = penalties.register(feasible) {',
         'if let Some(feasible_in_batch) = None::<u64> {'),
    ),
    LOCAL: (
        ('        let remove = self.removal_order(state, count);',
         '        let original = state.clone();\n        let remove = self.removal_order(state, count);'),
        ('            let (route, pos) = self.insertion(model, state, node, coefficient);',
         '''            let Some((route, pos)) = self.insertion(model, state, node, coefficient) else {
                *state = original;
                self.promising.fill(false);
                return;
            };'''),
        ('coefficient: f64) -> Position {\n        let delta',
         'coefficient: f64) -> Option<Position> {\n        let delta'),
        ('        best\n    }\n}\n\nfn neighbours',
         '        (delta(best) < (1_i128 << 109)).then_some(best)\n    }\n}\n\nfn neighbours'),
    ),
}

EDITS = {
    "reference": {},
    "hard_capacity": HARD_CAPACITY_EDITS,
    "no_history": {
        CONTROLLER: ((
            'accepted = candidate_cost < historical_cost || candidate_cost < current_cost;',
            'accepted = candidate_cost < current_cost;',
        ),),
    },
    "no_exhaustive_best": {
        CONTROLLER: ((
            '''|candidate| {
                    local.improve(
                        &model,
                        candidate,
                        penalty,
                        true,
                        &mut rng,
                        end,
                        &mut outcome.trace,
                    )
                },''',
            '|_| false,',
        ),),
    },
    "no_perturbation": {
        LOCAL: ((
            'let count = 1 + rng.index(25);',
            'let _count = 1 + rng.index(25);',
        ), (
            '            self.perturb(model, state, coefficient, count);\n',
            '',
        )),
    },
}


def replace(tree, relative, edits):
    path = tree / relative
    content = path.read_text(encoding="utf-8")
    for before, after in edits:
        matches = content.count(before)
        if matches != 1:
            raise ValueError(f"{relative}: expected one copy of {before!r}, found {matches}")
        content = content.replace(before, after, 1)
    path.write_text(content, encoding="utf-8")


def source_digest(tree):
    digest = sha256()
    for path in sorted(path for path in tree.rglob("*") if path.is_file()):
        digest.update(path.relative_to(tree).as_posix().encode() + b"\0")
        digest.update(sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def snapshot(source, destination):
    destination.mkdir()
    for name in INPUTS:
        original = source / name
        if original.is_dir():
            shutil.copytree(original, destination / name)
        else:
            shutil.copy2(original, destination / name)


def compile_arm(frozen, directory, arm):
    tree = directory / arm
    snapshot(frozen, tree)
    for path, edits in (EDITS[arm] | {CLI: CLI_EDITS}).items():
        replace(tree, path, edits)
    digest = source_digest(tree)
    target = directory / f"{arm}-target"
    command = ["cargo", "build", "--locked", "--offline", "--release", "--bin", "vrpddp",
               "--target-dir", str(target)]
    env = os.environ.copy()
    for variable in ("AILS_CANDIDATE_FILE", "AILS_TUNED_FILE"):
        env.pop(variable, None)
    subprocess.run(command, cwd=tree, env=env, check=True)
    binary = target / "release" / "vrpddp"
    return binary, digest, sha256(binary.read_bytes()).hexdigest()


def read_case(regime, count, seed, directory):
    case = instance(regime, count, seed)
    content = encoded(case)
    digest = sha256(content.encode()).hexdigest()
    path = directory / f"{digest}.json"
    path.write_text(content, encoding="utf-8")
    return path, case, digest


def run_case(binary, mode, case_path, stats_path, seed, iterations, cpu, seconds):
    command = [str(binary), "--instance", str(case_path), "--stats", str(stats_path),
               "--no-cooperate", "--seed", str(seed)]
    if seconds is None:
        command.extend(["--no-time-limit", "--iterations", str(iterations)])
    else:
        command.extend(["--time-limit", str(seconds)])
    if cpu is not None:
        command = ["taskset", "-c", str(cpu), *command]
    run = subprocess.run(command, check=True, capture_output=True, text=True,
                         env=os.environ | {"VRPDDP_ABLATION_MODE": mode})
    try:
        trace = json.loads(run.stderr)
        solution = json.loads(run.stdout)
        stats = json.loads(stats_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as error:
        raise ValueError(f"invalid native output for {case_path}: {run.stderr}") from error
    if seconds is None and stats["iterations"] != iterations:
        raise ValueError(f"{case_path}: expected {iterations} iterations, got {stats}")
    return trace, stats, solution


def check_installed_reference(case, witness, native_trace, native_stats, mode, seed, iterations):
    from vrp_craft.vrpddp import solve

    stats = {}
    result = solve(case, time_limit=None, workers=1, seed=seed, iterations=iterations,
                   cooperate=False, pool_limit=0, stats=stats, strategy=mode)
    if result != witness:
        raise ValueError("installed vrp-craft returned a different fixed-work witness")
    for key in ("iterations", "cost", "accepted", "improvements", "pool_size"):
        if stats[key] != native_stats[key]:
            raise ValueError(f"installed vrp-craft differs on {key}")
    trace = json.loads(json.dumps(stats["ils_workers"][0]))
    for key, value in native_trace.items():
        actual = trace[key]
        if key == "first_feasible":
            value, actual = [item[0] if item is not None else None for item in (value, actual)]
        if key == "best_events":
            value, actual = [[(iteration, cost) for iteration, _, cost in rows]
                             for rows in (value, actual)]
        if actual != value:
            raise ValueError(f"installed vrp-craft differs on {key}")


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=ROOT)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--arm", action="append", choices=ARMS)
    parser.add_argument("--mode", action="append", choices=MODES)
    parser.add_argument("--regime", action="append", choices=DEFAULT_SIZES)
    parser.add_argument("--customers", type=int)
    parser.add_argument("--case-seed", action="append", type=int)
    parser.add_argument("--solver-seed", type=int, default=530)
    work = parser.add_mutually_exclusive_group()
    work.add_argument("--iterations", type=int, default=700)
    work.add_argument("--seconds", type=float)
    parser.add_argument("--cpu", type=int)
    parser.add_argument("--check-installed", action="store_true",
                        help="check fixed-work reference rows against this Python's vrp-craft")
    args = parser.parse_args()
    if args.iterations <= 0 or args.seconds is not None and args.seconds <= 0:
        parser.error("iterations and seconds must be positive")
    if args.check_installed and args.seconds is not None:
        parser.error("--check-installed compares fixed-work runs only")
    return args


def main():
    args = parse_args()
    toolchain = subprocess.check_output(["rustc", "-Vv"], text=True)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix="vrpddp-ablation-") as work:
        directory = Path(work)
        frozen = directory / "source"
        snapshot(args.source.resolve(), frozen)
        frozen_digest = source_digest(frozen)
        regimes = args.regime or list(DEFAULT_SIZES)
        cases = []
        for regime in regimes:
            for seed in args.case_seed or [20271219]:
                count = args.customers or DEFAULT_SIZES[regime]
                case_path, case, digest = read_case(regime, count, seed, directory)
                cases.append((regime, seed, case_path, case, digest))

        with args.output.open("x", encoding="utf-8") as output:
            for arm in args.arm or ARMS:
                binary, arm_digest, binary_digest = compile_arm(frozen, directory, arm)
                for regime, seed, case_path, case, digest in cases:
                    for mode in args.mode or MODES:
                        trace, stats, witness = run_case(
                            binary, mode, case_path, directory / "stats.json", args.solver_seed,
                            args.iterations, args.cpu, args.seconds,
                        )
                        checked = measure(case, witness)
                        if checked["cost"] != stats["cost"]:
                            raise ValueError("native statistics disagree with the checked witness")
                        if arm == "hard_capacity" and trace["feasible_candidates"] != stats["iterations"]:
                            raise ValueError("hard-capacity search registered an overloaded candidate")
                        installed_check = args.check_installed and arm == "reference"
                        if installed_check:
                            check_installed_reference(
                                case, witness, trace, stats, mode, args.solver_seed, args.iterations,
                            )
                        row = dict(
                            arm=arm, regime=regime, mode=mode, instance_sha256=digest,
                            case_seed=seed, solver_seed=args.solver_seed,
                            customers=case["num_customers"], cpu=args.cpu, rustc=toolchain,
                            source_sha256=frozen_digest, arm_sha256=arm_digest,
                            binary_sha256=binary_digest, seconds_limit=args.seconds,
                            iterations_limit=args.iterations if args.seconds is None else None,
                            installed_reference_checked=installed_check, stats=stats, trace=trace,
                            checked=checked, witness=witness,
                        )
                        output.write(encoded(row))
                        output.flush()


if __name__ == "__main__":
    main()
