"""Build an isolated benchmark executable from a disposable source mirror."""
import argparse
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from instrument import instrument
from stalled import stalled


def build(out, tests):
    here = Path(__file__).resolve().parent
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        model = root / "vrpddp"
        shutil.copytree(here.parents[2] / "src/vrpddp", model)
        instance = model / "model.rs"
        instance.write_text(instance.read_text().replace("    fn savings(", "    pub(crate) fn savings("))
        ils = model / "ils"
        for name in ("controller", "local", "state", "rng"):
            path = ils / (name + ".rs")
            source = path.read_text()
            if name == "controller":
                source = instrument(source) + stalled(source)
            else:
                for struct in ("Local", "Model", "State", "Rng", "Profile", "Fragment", "RouteScore", "Score", "Loads", "Arcs"):
                    source = source.replace(f"pub(super) struct {struct}", f"pub(in crate::vrpddp) struct {struct}")
            if name == "rng":
                source += """
impl Rng {
    pub(super) fn initial_words(&self) -> [u32; 4] {
        self.0
    }
}
"""
            path.write_text(source)
        path = ils / "mod.rs"
        path.write_text(path.read_text().replace("\nmod ", "\npub(super) mod "))
        with (model / "mod.rs").open("a") as stream:
            stream.write("\npub(crate) mod assignment;\n")
        dest = model / "assignment"
        dest.mkdir()
        for file in here.glob("*.rs"):
            shutil.copyfile(file, dest / file.name)
        (root / "bench.rs").write_text(
            "#![allow(dead_code, unused_imports, private_interfaces)]\n"
            "mod vrpddp;\nfn main() { vrpddp::assignment::main(); }\n"
        )
        subprocess.run(["rustc", "--edition=2021", "-O", *(["--test"] if tests else []),
                        str(root / "bench.rs"), "-o", str(out)], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--test", action="store_true")
    args = parser.parse_args()
    build(args.output, args.test)
