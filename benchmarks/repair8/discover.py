"""Eight-worker paired screening. Each JSON block can be independently resumed."""
import argparse
import collections
import json
import math
import os
from pathlib import Path
import random
import statistics
import subprocess

from fixed import trial, digest, equal, atomic, mask_check


def selected(mask):
    return [i for i in range(1,21) if mask & (1 << (i-1))]


def bit(i):
    return 1 << (i-1)


def cases(root,phase):
    return json.loads((root/phase/'manifest.json').read_text())['cases']


def launch(binary,folder,case,seed,n,mask,**kw):
    path=folder/case['instance']
    previous=folder/case['previous'] if case['previous'] else None
    if digest(path)!=case['instance_sha256'] or (previous and digest(previous)!=case['previous_sha256']):
        raise ValueError('changed input')
    fleet=['--exact-routes' if case['fleet']=='exact' else '--max-routes',str(case['k'])]
    return trial(binary,path,seed,n,True,mask=mask,fleet=fleet,previous=previous,**kw)[0]


def summary(row):
    workers=row.pop('stats')['workers']
    row['active']=sum(w['iterations']>0 for w in workers)
    for key in ('repair_ms','initial_repair_ms','search_repair_ms','repairs','failed_repairs',
                'construction_ms','accepted_moves','local_ms','initial_local_ms'):
        row[key]=sum(w[key] for w in workers)
    return row


def gmean(ratios):
    return math.exp(statistics.mean(map(math.log,ratios))) if ratios else None


def stats(rows,metric,exclude=None):
    buckets=collections.defaultdict(list)
    for a,b in rows:
        if a[metric]>0 and b[metric]>0 and a['instance']!=exclude:
            buckets[(a['case'],a['seed'])].append(b[metric]/a[metric])
    instance=collections.defaultdict(list)
    for (name,seed),values in buckets.items():
        instance[name].append(statistics.median(values))
    vals={name:gmean(v) for name,v in instance.items()}
    if not vals:
        return {}
    rng=random.Random(63011)
    means=sorted(statistics.mean(rng.choices(list(map(math.log,vals.values())),k=len(vals))) for _ in range(10000))
    return dict(ratio=gmean(vals.values()),lo=math.exp(means[249]),hi=math.exp(means[9749]),by_case=vals)


def paired(args,folder,label,a,b,group,seeds,reps,control=None):
    folder.mkdir(exist_ok=True,parents=True)
    rng=random.Random(51011)
    orders=[(case,seed,rep,(i+j+rep)%2) for i,case in enumerate(group)
            for j,seed in enumerate(seeds) for rep in range(reps)]
    rng.shuffle(orders)
    configs=[(control or args.binary,a),(args.binary,b)]
    sig=dict(binaries=[digest(p) for p,_ in configs],masks=[a,b],seeds=list(seeds),
             cases=[c['id'] for c in group],reps=reps,cpus=mask_check())
    lock=folder/'settings.json'
    if lock.exists() and json.loads(lock.read_text())!=sig:
        raise ValueError(f'different setup {folder}')
    atomic(lock,sig)
    rows=[]
    for case,seed,rep,reverse in orders:
        dest=folder/f"{case['id']}-{seed}-{rep}.json"
        if dest.exists():
            pair=json.loads(dest.read_text())
        else:
            pair=[None,None]
            for arm in ([1,0] if reverse else [0,1]):
                exe,mask=configs[arm]
                n=4 if case['group']=='public-x' else 3
                row=summary(launch(exe,args.inputs/args.phase,case,seed,n,mask))
                row.update(case=case['id'],rep=rep,mask=mask,order=arm^reverse)
                pair[arm]=row
            atomic(dest,pair)
        equal(pair)
        rows.append(pair)
    result=dict(label=label,control=selected(a),test=selected(b),pairs=len(rows),
                wall=stats(rows,'elapsed_ms'),repair=stats(rows,'repair_ms'),
                search=stats(rows,'search_repair_ms'),initial=stats(rows,'initial_repair_ms'))
    atomic(folder/'result.json',result)
    print(label,len(rows),*(f"{key} {result[key].get('ratio',0):.4f}" for key in ('wall','repair','search','initial')),flush=True)


def attribution(args):
    out=args.output
    for phase in ('development','generator-check'):
        for case in cases(args.inputs,phase):
            folder=out/phase/case['id']
            folder.mkdir(parents=True,exist_ok=True)
            fixed=folder/'fixed.json'
            if fixed.exists():
                continue
            rows=[]
            for mode in ['plain','counters','timers','capture']:
                if mode=='capture' and case['group']!='public-x':
                    continue
                extra=[]
                if mode=='capture':
                    extra=['--capture-repairs',folder/'corpus.bin']
                elif mode!='plain':
                    extra=['--repair-stats',folder/(mode+'.json'),'--repair-profile',mode,
                           '--repair-sample-every',str(args.sample)]
                n=16 if case['group']=='public-x' else 6
                row=launch(args.baseline if mode=='plain' else args.binary,args.inputs/phase,case,51011,n,args.mask,
                           extra=extra,env_extra={'REPAIR_CAPTURE_BUDGET':'512'})
                row.update(mode=mode)
                rows.append(row)
            equal(rows)
            atomic(fixed,rows)
            print(case['id'],*(round(r['elapsed_ms'],2) for r in rows),flush=True)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('mode',choices=['screen','integration','attribution','compare'])
    for opt in ['inputs','binary','baseline','output']:
        p.add_argument('--'+opt,type=Path,required=True)
    p.add_argument('--mask',type=int,default=0)
    p.add_argument('--sample',type=int,default=1)
    p.add_argument('--experiments',type=int,nargs='+',default=list(range(1,21)))
    p.add_argument('--reps',type=int,default=3)
    args=p.parse_args()
    if args.mode=='attribution':
        attribution(args)
        return
    args.phase='selection' if args.mode=='integration' else 'development'
    group=cases(args.inputs,args.phase)
    public=[c for c in group if c['group']=='public-x']
    if args.mode=='screen':
        for i in args.experiments:
            control=bit(8) if 9<=i<=11 else (bit(2)|bit(5) if i==20 else 0)
            paired(args,args.output/str(i),str(i),control,control|bit(i),public,range(51011,51014),args.reps)
            if i==19:
                paired(args,args.output/'19-recurring','19-recurring',0,bit(19),
                       [c for c in group if c['group']!='public-x'],range(51011,51014),1)
    elif args.mode=='compare':
        paired(args,args.output/'combined','combined',0,args.mask,public,range(51011,51014),args.reps,args.baseline)
    else:
        paired(args,args.output/'full','full',0,args.mask,group,range(52011,52016),1,args.baseline)
        for i in selected(args.mask):
            drop=bit(i)
            if i in (2,5):
                drop |= bit(20)
            if i==8:
                drop |= bit(9)|bit(10)|bit(11)
            paired(args,args.output/f'without-{i}',f'without-{i}',args.mask & ~drop,args.mask,group,range(52011,52016),1)


if __name__=='__main__':
    main()
