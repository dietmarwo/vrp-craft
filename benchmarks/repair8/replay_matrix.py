"""Validate the ordered trace before measuring eight-worker replay."""
import argparse
import json
import os
from pathlib import Path
import random
import re
import subprocess

from fixed import atomic, digest, mask_check
from discover import bit


def run(args):
    cpus=mask_check()
    corpora=sorted(args.attribution.glob('development/*/corpus.bin'))
    if len(corpora)!=8:
        raise ValueError('eight public development corpora required')
    args.output.mkdir(exist_ok=True,parents=True)
    config={'cpus':cpus,'binary':digest(args.binary),'corpora':{p.parent.name:digest(p) for p in corpora},
            'repeats':args.repeats}
    freeze=args.output/'settings.json'
    if freeze.exists() and json.loads(freeze.read_text())!=config:
        raise ValueError('replay freeze changed')
    atomic(freeze,config)
    rng=random.Random(51013)
    combinations=[(i,bit(8) if i in (9,10,11) else 0,bit(i)|(bit(8) if i in (9,10,11) else 0))
                  for i in args.experiments]
    if args.mask:
        combinations.append(('combined',0,args.mask))
    for ident,a,b in combinations:
        for j,corpus in enumerate(corpora):
            name=corpus.parent.name
            instance=args.inputs/'development/instances'/(name+'.vrp')
            dest=args.output/f'{ident}-{name}.json'
            if dest.exists():
                if sorted(item['mask'] for item in json.loads(dest.read_text()))!=[a,b]:
                    raise ValueError('mask changed')
                continue
            pair=[]
            for mask in ([a,b] if (j+int(ident=='combined'))%2 else [b,a]):
                env=dict(os.environ,REPAIR_MASK=str(mask))
                def invoke(action,*params):
                    proc=subprocess.run([args.binary,action,corpus,instance,*params],env=env,
                                        capture_output=True,text=True,timeout=300)
                    if proc.returncode:
                        raise ValueError((name,mask,action,proc.stderr))
                    return proc.stdout
                checked=invoke('verify')
                measured=invoke('bench','--repeats',str(args.repeats)) if not args.verify_only else ''
                pair.append(dict(mask=mask,verified=checked,output=measured))
            if not args.verify_only:
                signatures=[re.findall(r'digest=([a-fA-F0-9]+)',r['output']) for r in pair]
                if signatures[0]!=signatures[1] or len(signatures[0])!=8:
                    raise ValueError((name,ident,'worker checksum mismatch'))
            atomic(dest,pair)
        print(ident,'verified',len(corpora),'corpora',flush=True)


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    for key in ['attribution','inputs','binary','output']:
        p.add_argument('--'+key,type=Path,required=True)
    p.add_argument('--mask',type=int,default=0)
    p.add_argument('--experiments',type=int,nargs='*',default=list(range(1,19)))
    p.add_argument('--repeats',type=int,default=3)
    p.add_argument('--verify-only',action='store_true')
    run(p.parse_args())
