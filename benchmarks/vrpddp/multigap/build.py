"""Compile the standalone harness around a scratch copy of the native routing module."""

import argparse
from pathlib import Path
import shutil
import subprocess


BRIDGE = """
thread_local! {
    static BENCHMARK_POSITION_CAP: std::cell::Cell<u64> =
        const { std::cell::Cell::new(u64::MAX) };
}

pub(super) fn benchmark_descent(
    instance: &Instance,
    incumbent: &Solution,
    seed: u64,
    end: Option<std::time::Instant>,
    work: Option<u64>,
) -> Result<(Option<Solution>, IlsTrace), String> {
    let mut trace = IlsTrace::default();
    let Some(mut descent) = ils::Descent::new(instance, IlsMode::Separate, seed, end) else {
        return Ok((None, trace));
    };
    BENCHMARK_POSITION_CAP.set(work.unwrap_or(u64::MAX));
    let candidate = descent.polish(Some(incumbent), false, &mut trace);
    BENCHMARK_POSITION_CAP.set(u64::MAX);
    candidate.map(|result| (result, trace))
}
"""

POSITION_GUARD = """        #[cfg(p2_work)]
        if crate::vrpddp::BENCHMARK_POSITION_CAP.get() <= trace.candidate_positions {
            return false;
        }
"""

LOOP_GUARD = """                #[cfg(p2_work)]
                if crate::vrpddp::BENCHMARK_POSITION_CAP.get() <= trace.candidate_positions {
                    return false;
                }
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True, help="vrp-craft checkout root")
    parser.add_argument("--out", type=Path, required=True, help="Scratch directory")
    parser.add_argument("--rustc", default="rustc")
    parser.add_argument("--only", choices=("benchmark", "benchmark-work", "oracle"))
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    scratch = args.out / "source"
    native = scratch / "vrpddp"
    here = Path(__file__).resolve().parent
    shutil.copytree(args.source / "src" / "vrpddp", native, dirs_exist_ok=True)
    for file in here.glob("*.rs"):
        shutil.copyfile(file, scratch / file.name)
    module = native / "mod.rs"
    module.write_text(module.read_text() + BRIDGE)
    local = native / "ils" / "local.rs"
    code = local.read_text()
    position = "        trace.candidate_positions += 1;"
    assert code.count(position) == 1
    loop = "            for i in 0..self.order.len() {\n"
    assert code.count(loop) == 1
    local.write_text(code.replace(position, POSITION_GUARD + position).replace(loop, loop + LOOP_GUARD))
    base = [args.rustc, "--edition=2021", "-C", "opt-level=3", "-C", "debuginfo=0",
            str(scratch / "main.rs")]
    for name, config in (
        ("benchmark", []),
        ("benchmark-work", ["--cfg", "p2_work"]),
        ("oracle", ["--test", "--cfg", "p2_oracle"]),
    ):
        if args.only is None or args.only == name:
            subprocess.run([*base, *config, "-o", str(args.out / name)], check=True)


if __name__ == "__main__":
    main()
