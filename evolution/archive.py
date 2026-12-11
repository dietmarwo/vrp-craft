#!/usr/bin/env python3
"""Export campaign records without Cargo targets or intermediate executables."""

import argparse
import gzip
import json
from pathlib import Path
import shutil


def export(source, output):
    if output.exists():
        raise ValueError(f"archive already exists: {output}")
    output.mkdir(parents=True)
    for name in ('protocol.json', 'summary.json'):
        shutil.copyfile(source / name, output / name)
    shutil.copytree(source / 'requests', output / 'requests')
    with (output / 'attempts.jsonl.gz').open('wb') as file:
        with gzip.GzipFile(filename='', fileobj=file, mode='wb', mtime=0) as compressed:
            for path in sorted((source / 'attempts').glob('*.json')):
                value = json.loads(path.read_bytes())
                compressed.write((json.dumps(value, sort_keys=True, separators=(',', ':')) + '\n').encode())
    frozen = source / 'frozen'
    for name in ('designed.ails', 'manifest.json'):
        if (frozen / name).is_file():
            target = output / 'frozen'
            target.mkdir(exist_ok=True)
            shutil.copyfile(frozen / name, target / name)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    export(args.source, args.output)
