#!/usr/bin/env python3
"""Preserve unmodified timed-run records and compress their per-trial folders."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


def package(source, dest):
    if dest.exists():
        raise FileExistsError(dest)
    for name in ("manifest.json","trials.csv","incumbents.csv","workload","trials"):
        if not (source/name).exists():
            raise ValueError(f"{source}: missing {name}")
    manifest=json.loads((source/"manifest.json").read_text())
    for name in ("trials","incumbents"):
        if sha256((source/(name+".csv")).read_bytes()).hexdigest()!=manifest[name+"_sha256"]:
            raise ValueError(f"{source}: {name} has changed")
    dest.parent.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
        path=Path(temp)/"bundle"
        path.mkdir()
        for n in ("manifest.json","trials.csv","incumbents.csv"):
            shutil.copyfile(source/n,path/n)
        shutil.copytree(source/"workload",path/"workload")
        subprocess.run(["tar","-czf",path/"trials.tar.gz","-C",source,"trials"],check=True)
        path.rename(dest)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source",type=Path)
    parser.add_argument("destination",type=Path)
    args=parser.parse_args()
    package(args.source,args.destination)
