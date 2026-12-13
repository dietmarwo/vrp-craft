"""Paired fixed-work launch and baseline-only calibration. Run under taskset -c 0-7."""
import argparse
import csv
import hashlib
import json
import os
import random
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PUBLIC = ROOT / 'benchmarks/public'
KEYS = ('worker_id','seed','construction_attempts','restarts','iterations','repairs',
        'failed_repairs','accepted_moves','best_cost','best_route_hash','best_iteration',
        'selector_calls','first_checked_edges','initial_local_edges')


def sha(data):
    return hashlib.sha256(data).hexdigest()


def digest(path):
    return sha(path.read_bytes())


def atomic(path, data):
    tmp = path.with_suffix('.tmp')
    tmp.write_text(json.dumps(data, sort_keys=True, indent=1)+'\n')
    tmp.replace(path)


def confirm():
    with (PUBLIC / 'manifest.csv').open() as f:
        rows = [r for r in csv.DictReader(f) if r['set']=='X' and
                r['split']=='independent' and r['routine']=='0']
    selected = []
    for lo,hi in [(100,249),(250,499),(500,749),(750,1000)]:
        eligible = sorted((r for r in rows if lo<=int(r['customers'])<=hi),
                          key=lambda r:r['sha256'])
        for r in eligible[8:14]:
            path = PUBLIC/r['file']
            if digest(path)!=r['sha256']:
                raise ValueError(path)
            selected.append(path)
    if len(selected)!=20:
        raise ValueError('confirmation membership drift')
    return selected


def mask_check():
    cpus = sorted(os.sched_getaffinity(0))
    if len(cpus)!=8:
        raise ValueError(f'eight allowed CPUs required, got {cpus}')
    quota = Path('/sys/fs/cgroup/cpu.max')
    if quota.exists():
        n,d = quota.read_text().split()
        if n!='max' and int(n)<8*int(d):
            raise ValueError('less than eight CPUs of quota')
    return cpus


def trial(binary, path, seed, iterations, profile, extra=(), mask=None, fleet=None,
          previous=None, env_extra=None):
    mask_check()
    fleet = fleet or ['--max-routes',path.stem.split('-k')[-1]]
    with tempfile.TemporaryDirectory() as tmp:
        stats = Path(tmp)/'stats.json'
        cmd=[binary,'solve',path,*fleet,'--threads','8','--strategy','independent',
             '--selector','en','--restarts','8','--seed',str(seed),'--iterations',
             str(iterations),'--parallel-stats',stats,*extra]
        if previous:
            cmd += ['--previous',previous]
        if profile:
            cmd.append('--parallel-profile')
        env = os.environ.copy()
        env.pop('REPAIR_MASK',None)
        if mask is not None:
            env['REPAIR_MASK']=str(mask)
        env.update(env_extra or {})
        start=time.perf_counter_ns()
        proc=subprocess.run(cmd,env=env,capture_output=True,timeout=180)
        elapsed=(time.perf_counter_ns()-start)/1e6
        if proc.returncode not in (0,3):
            raise RuntimeError((cmd,proc.stderr.decode()))
        st=json.loads(stats.read_text())
        if '--capture-repairs' in extra:
            for line in proc.stderr.splitlines():
                if line.startswith(b'repair_capture='):
                    st['capture']=json.loads(line.split(b'=',1)[1])
        ws=st['workers']
        if st['configuration']['threads']!=8 or len(ws)!=8 or st['error']:
            raise RuntimeError(st)
        for w in ws:
            if abs(w['initial_repair_ms']+w['search_repair_ms']-w['repair_ms'])>1e-4:
                raise ValueError('unaccounted repair')
        sig=sha(json.dumps([[w[k] for k in KEYS] for w in ws],separators=(',',':')).encode())
        return dict(instance=path.stem,seed=seed,iterations=iterations,profile=profile,
                    elapsed_ms=elapsed,status=proc.returncode,route_sha256=sha(proc.stdout),
                    work_sha256=sig,stats=st),proc.stdout


def equal(rows):
    for key in ('status','route_sha256','work_sha256'):
        if len({r[key] for r in rows})!=1:
            raise ValueError((rows[0]['instance'],rows[0]['seed'],key))


def calibrate(binary,output):
    output.mkdir(parents=True,exist_ok=True)
    cases={}
    for path in confirm():
        log=output/(path.stem+'.json')
        if log.exists():
            record=json.loads(log.read_text())
            if record['binary']!=digest(binary) or record['instance_sha256']!=digest(path):
                raise ValueError('calibration changed')
        else:
            n=4
            attempts=[]
            for i in range(5):
                row,_=trial(binary,path,53010,n,True)
                attempts.append(row)
                t=row['elapsed_ms']
                if not row['stats']['iterations'] or 525<=t<=1700 or (n==1 and t>1700):
                    break
                if i<4:
                    n=max(1,min(100000,round(n*720/max(t,1))))
            record=dict(binary=digest(binary),instance_sha256=digest(path),attempts=attempts,iterations=n)
            atomic(log,record)
        cases[path.stem]=dict(iterations=record['iterations'],instance_sha256=digest(path))
        print(path.stem,record['iterations'],int(record['attempts'][-1]['elapsed_ms']),flush=True)
    atomic(output/'counts.json',cases)


def aa(binary,inputs,out,reps=3):
    order=random.Random(53009)
    rows=[]
    for case in json.loads((inputs/'manifest.json').read_text())['cases']:
        if case['group']!='public-x':
            continue
        for rep in range(reps):
            pair=[]
            if rep%2==0:
                arms=order.sample(['baseline','candidate'],2)
            else:
                arms=arms[::-1]
            for arm in arms:
                row,_=trial(binary,inputs/case['instance'],51011+rep,4,True)
                row.update(arm=arm,rep=rep)
                pair.append(row)
            equal(pair)
            rows.extend(pair)
            atomic(out,rows)
    ratios=[]
    for a,b in zip(rows[::2],rows[1::2]):
        ratio=b['elapsed_ms']/a['elapsed_ms']
        ratios.append(ratio if a['arm']=='baseline' else 1/ratio)
    print('A/A median wall ratio',statistics.median(ratios),flush=True)


def freeze_file(source, dest, expected):
    if not dest.exists():
        shutil.copy2(source, dest)
    if digest(dest)!=expected:
        raise ValueError(f'frozen input mismatch {dest}')


def run(baseline,candidate,checker,counts,output):
    cpus=mask_check()
    cases=json.loads(counts.read_text())
    seeds=list(range(53011,53016))
    for sub in ('bin','routes','pairs','instances'):
        (output/sub).mkdir(exist_ok=True,parents=True)
    hashes={}
    for arm,path in {'baseline':baseline,'candidate':candidate,'checker':checker}.items():
        hashes[arm]=digest(path)
        freeze_file(path,output/'bin'/arm,hashes[arm])
    paths=confirm()
    if set(cases)!={p.stem for p in paths}:
        raise ValueError('missing or extra calibrated case')
    for path in paths:
        freeze_file(path,output/'instances'/path.name,cases[path.stem]['instance_sha256'])
    settings=dict(cpus=cpus,binaries=hashes,cases=cases,seeds=seeds,reps=3)
    freeze=output/'settings.json'
    if freeze.exists() and json.loads(freeze.read_text())!=settings:
        raise ValueError('freeze mismatch')
    atomic(freeze,settings)
    rng=random.Random(53016)
    schedule=[]
    for name in sorted(cases):
        for rep in range(4):
            for i,seed in enumerate(seeds):
                reverse=(i+rep+sorted(cases).index(name))%2
                schedule.append((name,seed,rep,['baseline','candidate'][::1-2*reverse]))
    rng.shuffle(schedule)
    atomic(output/'schedule.json',schedule)
    rows=[]
    for number,(name,seed,rep,arms) in enumerate(schedule,1):
        ident=f'{name}-{seed}-{rep}'
        pair=output/'pairs'/(ident+'.json')
        path=output/'instances'/(name+'.vrp')
        if pair.exists():
            data=json.loads(pair.read_text())
            if [r['arm'] for r in data]!=arms:
                raise ValueError('arm order changed')
            for row in data:
                if (row['instance'],row['seed'],row['rep'])!=(name,seed,rep) or digest(output/row['route_file'])!=row['route_sha256']:
                    raise ValueError('corrupt saved pair')
        else:
            data=[]
            for arm in arms:
                row,route=trial(output/'bin'/arm,path,seed,cases[name]['iterations'],rep==3)
                route_file='routes/'+ident+'-'+arm+'.sol'
                (output/route_file).write_bytes(route)
                if row['status']==0:
                    subprocess.run([output/'bin/checker','check',path,output/route_file,
                                    '--max-routes',name.split('-k')[-1]],
                                   stdout=subprocess.DEVNULL,check=True)
                elif route:
                    raise ValueError('unexpected output after failed start')
                row.update(arm=arm,rep=rep,route_file=route_file,binary_sha256=hashes[arm],
                           instance_sha256=cases[name]['instance_sha256'])
                data.append(row)
            atomic(pair,data)
        equal(data)
        rows.extend(data)
        if number%10==0:
            print(number,'/',len(schedule),'verified pairs',flush=True)
    tmp=output/'rows.tmp'
    with tmp.open('w') as f:
        for row in rows:
            f.write(json.dumps(row,sort_keys=True)+'\n')
    tmp.replace(output/'rows.jsonl')


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action',choices=['calibrate','run','aa'])
    for arg in ['baseline','candidate','checker','counts','output','inputs']:
        parser.add_argument('--'+arg,type=Path,required=arg in ['baseline','output'])
    opts=parser.parse_args()
    if opts.action=='calibrate':
        calibrate(opts.baseline,opts.output)
    elif opts.action=='aa':
        aa(opts.baseline,opts.inputs,opts.output,6)
    else:
        run(opts.baseline,opts.candidate,opts.checker or opts.baseline,opts.counts,opts.output)
