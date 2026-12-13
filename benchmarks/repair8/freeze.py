"""Build and freeze the selected native release before looking at confirmation results."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess

from fixed import atomic, digest, mask_check, ROOT


def source(root):
    files=[root/name for name in ('Cargo.toml','Cargo.lock','build.rs')]
    for directory in ('src','candidates','.cargo'):
        files+=list(p for p in (root/directory).rglob('*') if p.is_file())
    return {p.relative_to(root).as_posix():digest(p) for p in sorted(files)}


def capture(root,*command):
    return subprocess.check_output(command,cwd=root,text=True).strip()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--baseline-tree',type=Path,required=True)
    p.add_argument('--output',type=Path,required=True)
    p.add_argument('--selection',type=Path,required=True)
    opts=p.parse_args()
    out=opts.output.resolve()
    base=opts.baseline_tree.resolve()
    if (out/'build.json').exists():
        raise ValueError('use a fresh freeze destination')
    (out/'bin').mkdir(exist_ok=True,parents=True)
    selection=json.loads(opts.selection.read_bytes())
    if f"pub const CANDIDATE_MASK: u32 = {selection['mask']};" not in (ROOT/'src/repair_flags.rs').read_text():
        raise ValueError('compiled candidate switches differ from selection')
    toolchain={'rustc':capture(ROOT,'rustc','-vV'),'cargo':capture(ROOT,'cargo','-V')}
    flags=['RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','CARGO_PROFILE_RELEASE_LTO',
           'CARGO_PROFILE_RELEASE_CODEGEN_UNITS','CARGO_BUILD_TARGET','RUSTC']
    config=dict(cpus=mask_check(),toolchain=toolchain,selection=selection,
                environment={k:os.environ.get(k) for k in flags},
                selection_sha256=digest(opts.selection),builds={})
    for role,tree in [('baseline',base),('candidate',ROOT)]:
        sources=source(tree)
        command=['cargo','build','--release','--locked','--offline','--bin','ails-rust']
        if role=='candidate':
            command+=['--features','repair-candidate']
        target=out/('target-'+role)
        subprocess.run(command,cwd=tree,env=dict(os.environ,CARGO_TARGET_DIR=str(target)),check=True)
        if source(tree)!=sources:
            raise ValueError('source changed during build')
        binary=out/'bin'/role
        shutil.copy2(target/'release/ails-rust',binary)
        config['builds'][role]=dict(binary_sha256=digest(binary),sources=sources,
                                    command=command,head=capture(tree,'git','rev-parse','HEAD'))
        if role=='baseline' and digest(binary)!='edf7b8c8fbfbe2788d836e902da68ab2923f10b3e1a81341aebb87e8c0b27ac0':
            archived=json.loads((ROOT/'evidence/repair8/build.json').read_bytes())['builds']['baseline']
            if sources!=archived['sources']:
                raise ValueError('native baseline source differs from original release')
            print('Source hashes match. This fresh baseline has a different executable hash. '
                  'Rust can embed absolute source paths. Keep this freeze separate from the archived run.')
    atomic(out/'build.json',config)
    for role,entry in config['builds'].items():
        print(role,entry['binary_sha256'])


if __name__=='__main__':
    main()
