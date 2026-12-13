#!/usr/bin/env python3
"""Summarize recorded eight-worker repair diagnostics, replay and selection evidence."""

import argparse
from collections import Counter, defaultdict
import hashlib
import json
import math
from pathlib import Path
import re
from statistics import median

from report import fmt, percentile, write_csv


ATTRIBUTION = ('attribution', 'attribution-sampled', 'attribution-final-control', 'attribution-candidate')
PAIRED = {'screen': 'development', 'integration': 'selection', 'compare': 'development'}
REPLAY = ('traceverify', 'replay', 'replay-fusion')
SITES = ('cold', 'warm', 'perturbed_warm', 'search')
OUTCOMES = ('initially_feasible', 'repaired', 'stalled', 'interrupted')
STRATA = ('easy', 'heavy', 'initially_feasible', 'stalled', 'near_tie', 'empty_slot', 'long_tail', 'other')
TIMINGS = ('elapsed_ms', 'repair_ms', 'initial_repair_ms', 'search_repair_ms',
           'construction_ms', 'initial_local_ms', 'local_ms')
WORKERS = set(range(8))


def load(path):
    return json.loads(path.read_text(encoding='utf-8'))


def ratio(numerator, denominator):
    return numerator / denominator if denominator else None


def gmean(values):
    values = list(values)
    return math.exp(sum(map(math.log, values)) / len(values)) if values else None


def experiment_order(label):
    head = label.split('-', 1)[0]
    return (int(head) if head.isdigit() else math.inf, label)


def metadata(manifests, phase, case):
    row = manifests.get((phase, case), {})
    return dict(phase=phase, case=case, group=row.get('group'), start=row.get('start'),
                fleet=row.get('fleet'), fleet_limit=row.get('k'), customers=row.get('customers'))


def worker_index(workers):
    index = {w['worker_id']: w for w in workers}
    if len(workers) != 8 or set(index) != WORKERS:
        raise ValueError('expected workers 0–7')
    return index


def allocation(cpus):
    if len(cpus) != 8 or len(set(cpus)) != 8:
        raise ValueError('expected eight distinct CPUs')


def work_matches(*rows):
    return all(len({r[k] for r in rows}) == 1 for k in ('status', 'route_sha256', 'work_sha256'))


def distribution(values):
    values = list(values)
    return dict(worker_count=len(values), total=sum(values),
                median_worker=median(values) if values else None,
                p95_worker=percentile(values, .95), max_worker=max(values, default=None))


def flatten(fields):
    for key, value in fields.items():
        if isinstance(value, dict):
            for child, number in flatten(value):
                yield f'{key}.{child}', number
        else:
            yield key, value


def profile_workers(profile, fixed):
    if profile['schema'] != 1 or profile['mode'] != fixed['mode'] or profile['sample_every'] < 1:
        raise ValueError('unsupported repair diagnostics')
    workers = worker_index(profile['workers'])
    fixed_workers = worker_index(fixed['stats']['workers'])
    for worker_id, w in workers.items():
        if w['seed'] != fixed_workers[worker_id]['seed']:
            raise ValueError(f"profile worker seed differs for worker {worker_id}")
        for site in SITES:
            buckets = w['buckets_by_site'][site]
            if sum(b['calls'] for b in buckets.values()) != w['sites'][site]:
                raise ValueError(f'profile site count differs for worker {worker_id}')
        for outcome in OUTCOMES:
            b = w['buckets'][outcome]
            for key in ('calls', 'sampled', 'elapsed_ns'):
                if sum(w['buckets_by_site'][s][outcome][key] for s in SITES) != b[key]:
                    raise ValueError(f'profile outcome count differs for worker {worker_id}')
            if not 0 <= b['sampled'] <= b['calls']:
                raise ValueError(f'invalid sample count for worker {worker_id}')
        calls = sum(w['sites'].values())
        sampling_period = profile['sample_every']
        expected_samples = len(range(-worker_id % sampling_period, calls, sampling_period))
        if calls != fixed_workers[worker_id]['repairs'] or sum(w['cold_attempts']) != w['sites']['cold']:
            raise ValueError(f'profile calls do not match fixed-work totals for worker {worker_id}')
        if sum(b['sampled'] for b in w['buckets'].values()) != expected_samples:
            raise ValueError(f'profile sample count differs from schedule for worker {worker_id}')
        if profile['mode'] == 'timers':
            regions = sum(w['regions_ns'].values()) + w['unattributed_ns']
            elapsed = sum(b['elapsed_ns'] for b in w['buckets'].values())
            if regions != elapsed:
                raise ValueError(f'profile region time differs for worker {worker_id}')
    return workers


def outcome_row(site, outcome, calls, sampled, elapsed):
    return dict(site=site, outcome=outcome, calls=calls, sampled_calls=sampled,
                unsampled_calls=calls - sampled, sample_fraction=ratio(sampled, calls),
                sampled_elapsed_ns=elapsed,
                ns_per_sampled_call=ratio(elapsed, sampled) if elapsed is not None else None)


def outcome_rows(worker, timed):
    for site, buckets in [('all', worker['buckets']), *worker['buckets_by_site'].items()]:
        values = [(b['calls'], b['sampled'], b['elapsed_ns']) for b in buckets.values()]
        calls, sampled, elapsed = map(sum, zip(*values))
        yield outcome_row(site, 'all', calls, sampled, elapsed if timed else None)
        for outcome, b in buckets.items():
            yield outcome_row(site, outcome, b['calls'], b['sampled'], b['elapsed_ns'] if timed else None)
        successful = [buckets[k] for k in ('initially_feasible', 'repaired')]
        yield outcome_row(site, 'successful', sum(b['calls'] for b in successful),
                          sum(b['sampled'] for b in successful),
                          sum(b['elapsed_ns'] for b in successful) if timed else None)


def read_profile(path, context, fixed, tables):
    profile = load(path)
    workers = profile_workers(profile, fixed)
    timed = profile['mode'] == 'timers'
    context = dict(context, sample_every=profile['sample_every'])
    outcome_groups = defaultdict(list)
    metric_groups = defaultdict(list)
    cold_attempts = Counter()
    for worker_id, worker in sorted(workers.items()):
        worker_context = dict(context, worker=worker_id, worker_seed=worker['seed'])
        for row in outcome_rows(worker, timed):
            tables['profile-worker-outcomes'].append(dict(worker_context, **row))
            outcome_groups[row['site'], row['outcome']].append(row)
        fields = {'warm_bypasses': worker['warm_bypasses']}
        if timed:
            fields['region_ns'] = dict(worker['regions_ns'], unattributed=worker['unattributed_ns'])
        else:
            fields.update(worker['counters'])
        for name, value in flatten(fields):
            tables['profile-worker-metrics'].append(dict(worker_context, metric=name, value=value))
            metric_groups[name].append(value)
        for attempt, calls in enumerate(worker['cold_attempts']):
            if calls:
                cold_attempts[attempt] += calls
                tables['profile-cold-attempts'].append(dict(worker_context, attempt=attempt, calls=calls))
    for attempt, calls in sorted(cold_attempts.items()):
        tables['profile-cold-attempts'].append(dict(context, worker='all', attempt=attempt, calls=calls))
    outcomes = {}
    for (site, outcome), rows in outcome_groups.items():
        calls = sum(r['calls'] for r in rows)
        sampled = sum(r['sampled_calls'] for r in rows)
        elapsed = sum(r['sampled_elapsed_ns'] for r in rows) if timed else None
        totals = outcome_row(site, outcome, calls, sampled, elapsed)
        outcomes[site, outcome] = totals
        summary = dict(context, **totals, **{k: v for k, v in distribution(
            r['calls'] for r in rows).items() if k != 'total'})
        if timed:
            # Elapsed percentiles describe cumulative time per worker, with unsampled calls omitted.
            summary.update({f'{k}_elapsed_ns': v for k, v in distribution(
                r['sampled_elapsed_ns'] for r in rows).items() if k.endswith('worker')})
        tables['profile-outcomes'].append(summary)
    sums = {name: sum(values) for name, values in metric_groups.items()}
    histogram_size = sum(value for name, value in sums.items() if name.startswith('live_pair_histogram.'))
    for name, values in metric_groups.items():
        row = dict(context, metric=name, **distribution(values))
        if name.startswith('live_pair_histogram.'):
            row['fraction_of_histogram'] = ratio(row['total'], histogram_size)
        tables['profile-metrics'].append(row)
    if not timed:
        hits, misses = (sums.get(k, 0) for k in ('insertion_cache_hits', 'insertion_cache_misses'))
        total_sampled = outcomes['all', 'all']['sampled_calls']
        tables['profile-rates'].append(dict(context, sampled_calls=total_sampled, cache_hits=hits,
            cache_misses=misses, cache_hit_fraction=ratio(hits, hits + misses),
            accepted_inter=sums['accepted_inter'], accepted_intra=sums['accepted_intra'],
            accepted_occupancy=sums['accepted_occupancy'], shifted_customers=sums['shifted_customers'],
            inter_transfers=sums.get('inter_transfers'),
            transfers_per_inter_move=ratio(sums['inter_transfers'], sums['accepted_inter']) if 'inter_transfers' in sums else None,
            routes_per_sampled_call=ratio(sums['feasible_routes'] + sums['overloaded_routes'], total_sampled)))
    return outcomes, sums


def fixed_dispatch(context, row, tables):
    stats = row['stats']
    if stats['configuration']['threads'] != 8:
        raise ValueError('expected eight fixed-work threads')
    workers = worker_index(stats['workers'])
    for worker_id, w in sorted(workers.items()):
        if abs(w['repair_ms'] - w['initial_repair_ms'] - w['search_repair_ms']) > 1e-4:
            raise ValueError(f'fixed-work repair time does not reconcile for worker {worker_id}')
        tables['fixed-workers'].append(dict(context, worker=worker_id, worker_seed=w['seed'],
            winning_start=w.get('winning_start'), start_used=w['start'], warm_start=w['warm_start'],
            warm_start_attempted=w['warm_start_attempted'], first_checked_ms=w['first_checked_ms'],
            **{k: w[k] for k in (*TIMINGS[1:], 'search_ms', 'selector_ms', 'check_ms', 'iterations',
                                 'completed_iterations', 'construction_attempts', 'repairs',
                                 'failed_repairs', 'accepted_moves')}))
    completed = sum(w['completed_iterations'] for w in workers.values())
    summary = dict(context, iterations_per_worker=row['iterations'], elapsed_ms=row['elapsed_ms'],
        status=row['status'], work_sha256=row['work_sha256'], route_sha256=row['route_sha256'],
        active_workers=sum(w['iterations'] > 0 for w in workers.values()), completed_iterations=completed,
        completed_iterations_per_second=ratio(completed * 1000, row['elapsed_ms']),
        first_checked_ms=stats['timings']['first_checked_feasible_ms'],
        shutdown_overrun_ms=stats['timings']['shutdown_overrun_ms'])
    for key in TIMINGS[1:]:
        values = {i: w[key] for i, w in workers.items()}
        summary.update({f'{key}_{k}': v for k, v in distribution(values.values()).items()
                        if k != 'worker_count'})
        summary[f'{key}_max_worker_id'] = max(values, key=values.get)
    tables['fixed-dispatches'].append(summary)
    return summary


def retained_corpus(path, context, tables):
    with path.open(encoding='ascii') as stream:
        header = next(stream).split()
        if len(header) != 5 or header[:2] != ['AILS-REPAIR', '1']:
            raise ValueError('unsupported repair corpus')
        counts = Counter()
        worker_ids = set()
        for line in stream:
            fields = line.split(maxsplit=16)
            worker, site, result, moves, stratum = (int(fields[i]) for i in (0, 2, 12, 13, 15))
            if worker not in WORKERS or result not in (0, 1) or not 0 <= stratum < len(STRATA) \
                    or not 0 <= site < len(SITES):
                raise ValueError('invalid corpus summary fields')
            outcome = 'stalled' if result else (OUTCOMES[1] if moves else OUTCOMES[0])
            counts[worker, SITES[site], outcome, STRATA[stratum]] += 1
            worker_ids.add(worker)
    count = counts.total()
    if not 0 < count <= 4096:
        raise ValueError('invalid corpus size')
    for (worker, site, outcome, stratum), n in sorted(counts.items()):
        tables['corpus-mix'].append(dict(context, instance_sha256=header[2], worker=worker,
            site=site, outcome=outcome, stratum=stratum, retained=n))
    return count, len(worker_ids)


def read_attribution(root, manifests, tables, issues):
    for source in ATTRIBUTION:
        folder = root / source
        phases = {phase for phase, _ in manifests if phase in ('development', 'generator-check')}
        phases.update(p.name for p in folder.glob('*') if p.is_dir())
        if not folder.is_dir():
            continue
        for phase in sorted(phases):
            phase_dir = folder / phase
            cases = {case for p, case in manifests if p == phase}
            cases.update(p.name for p in phase_dir.glob('*') if p.is_dir())
            for case in sorted(cases):
                location = phase_dir / case
                context = dict(metadata(manifests, phase, case), source=source)
                summary = dict(context, fixed_recorded=False, counters_recorded=False,
                               timers_recorded=False, retained=0)
                tables['attribution-cases'].append(summary)
                path = location / 'fixed.json'
                if not path.is_file():
                    continue
                try:
                    rows = {r['mode']: r for r in load(path)}
                    if not {'plain', 'counters', 'timers'} <= rows.keys() or not work_matches(*rows.values()):
                        raise ValueError('fixed work or outputs differ between profile arms')
                    summary['fixed_recorded'] = True
                    for mode, row in rows.items():
                        context_mode = dict(context, mode=mode, seed=row['seed'])
                        result = fixed_dispatch(context_mode, row, tables)
                        if mode == 'plain':
                            summary.update(elapsed_ms=row['elapsed_ms'],
                                initial_repair_ms=result['initial_repair_ms_total'],
                                search_repair_ms=result['search_repair_ms_total'],
                                first_checked_ms=result['first_checked_ms'],
                                active_workers=result['active_workers'])
                        if mode == 'capture' and row['stats'].get('capture'):
                            captured=worker_index(row['stats']['capture']['workers'])
                            seen=0
                            retained=0
                            for stratum in STRATA:
                                n=sum(w['strata_seen'][stratum] for w in captured.values())
                                saved=sum(w['strata_saved'][stratum] for w in captured.values())
                                if not 0 <= saved <= n:
                                    raise ValueError('invalid capture reservoir')
                                seen += n
                                retained += saved
                                tables['capture-distribution'].append(dict(context, stratum=stratum,
                                    seen=n, retained=saved, retention=ratio(saved,n)))
                            if seen != sum(w['repairs'] for w in row['stats']['workers']):
                                raise ValueError('incomplete capture coverage')
                            if retained != (location/'corpus.bin').read_bytes().count(b'\n')-1:
                                raise ValueError('retained capture records differ from metadata')
                        if mode == 'capture' and (location / 'corpus.bin').is_file():
                            summary['retained'], summary['capture_workers'] = retained_corpus(
                                location / 'corpus.bin', context_mode, tables)
                        if mode not in ('counters', 'timers'):
                            continue
                        summary[f'{mode}_wall_ratio'] = ratio(row['elapsed_ms'], rows['plain']['elapsed_ms'])
                        profile_path = location / f'{mode}.json'
                        if not profile_path.is_file():
                            continue
                        outcomes, metrics = read_profile(profile_path, context_mode, row, tables)
                        summary[f'{mode}_recorded'] = True
                        all_calls = outcomes['all', 'all']
                        summary.update({f'{mode}_{k}': all_calls[k] for k in (
                            'calls', 'sampled_calls', 'sample_fraction')})
                        for site in SITES:
                            summary[f'{site}_calls'] = outcomes[site, 'all']['calls']
                        summary['warm_bypasses'] = metrics['warm_bypasses']
                        if mode == 'timers':
                            for site in SITES:
                                summary[f'{site}_sampled_ns'] = outcomes[site, 'all']['sampled_elapsed_ns']
                            first = max((name for name in metrics if name.startswith('region_ns.')),
                                        key=metrics.get)
                            summary['largest_region'] = first.removeprefix('region_ns.') if metrics[first] else None
                            summary['largest_region_ns'] = metrics[first]
                            summary['sampled_elapsed_ns'] = all_calls['sampled_elapsed_ns']
                except (ValueError, KeyError, TypeError, IndexError, StopIteration) as error:
                    issues.append(f'{source}/{phase}/{case}: {error}')


def paired_case(context, pairs, seeds, reps, tables):
    row = dict(context, expected_pairs=len(seeds) * reps, recorded_pairs=len(pairs),
               active_pairs=sum(a['active'] > 0 and b['active'] > 0 for a, b in pairs))
    for metric in TIMINGS:
        by_seed = defaultdict(list)
        zero = Counter()
        for a, b in pairs:
            first, second = a[metric], b[metric]
            if first > 0 and second > 0:
                by_seed[a['seed']].append(second / first)
            else:
                zero['both' if first == second else ('control' if first == 0 else 'test')] += 1
        row[f'{metric}_ratio'] = gmean(median(values) for values in by_seed.values())
        row[f'{metric}_positive_pairs'] = sum(map(len, by_seed.values()))
        for state in ('both', 'control', 'test'):
            row[f'{metric}_zero_{state}'] = zero[state]
    tables['paired-cases'].append(row)
    return row


def read_paired(root, manifests, tables, issues):
    for source, phase in PAIRED.items():
        freezes = (root / source).glob('*/settings.json')
        for freeze in sorted(freezes, key=lambda p: experiment_order(p.parent.name)):
            experiment = freeze.parent.name
            try:
                settings = load(freeze)
                allocation(settings['cpus'])
                a_mask, b_mask = settings['masks']
                seeds, reps = settings['seeds'], settings['reps']
                case_rows = []
                for case in settings['cases']:
                    context = dict(metadata(manifests, phase, case), source=source,
                                   experiment=experiment, control_mask=a_mask, test_mask=b_mask)
                    pairs = []
                    for seed in seeds:
                        for rep in range(reps):
                            path = freeze.parent / f'{case}-{seed}-{rep}.json'
                            if not path.is_file():
                                continue
                            try:
                                a, b = load(path)
                                if (a['mask'], b['mask']) != (a_mask, b_mask) or {a['order'], b['order']} != {0, 1}:
                                    raise ValueError('arm mask or launch order differs')
                                if any((row['case'], row['seed'], row['rep']) != (case, seed, rep)
                                       for row in (a, b)) or not work_matches(a, b):
                                    raise ValueError('pair identities, fixed work or outputs differ')
                                if any(not math.isfinite(row[k]) or row[k] < 0
                                       for row in (a, b) for k in TIMINGS):
                                    raise ValueError('non-finite or negative timing')
                                block = dict(context, seed=seed, rep=rep,
                                    work_sha256=a['work_sha256'], route_sha256=a['route_sha256'],
                                    **{f'{arm}_{k}': row[k] for arm, row in [('control', a), ('test', b)]
                                       for k in (*TIMINGS, 'order', 'active', 'status', 'repairs', 'failed_repairs')})
                                pairs.append((a, b))
                                tables['paired-blocks'].append(block)
                            except (ValueError, KeyError, TypeError) as error:
                                issues.append(f'{source}/{experiment}/{path.name}: {error}')
                    case_rows.append(paired_case(context, pairs, seeds, reps, tables))
                result = freeze.parent / 'result.json'
                recorded_result = load(result) if result.is_file() else {}
                # Equal-weight ratios summarize paired comparisons with the same metric in each arm.
                by_group = defaultdict(list)
                for row in case_rows:
                    by_group[row['group'] or 'unknown'].append(row)
                cohorts = {'all': case_rows, **(by_group if len(by_group) > 1 else {})}
                for cohort, cases in cohorts.items():
                    summary = dict(source=source, experiment=experiment, cohort=cohort,
                                   control_mask=a_mask, test_mask=b_mask, expected_cases=len(cases),
                                   cases_with_pairs=sum(r['recorded_pairs'] > 0 for r in cases),
                                   complete_cases=sum(r['recorded_pairs'] == r['expected_pairs'] for r in cases),
                                   recorded_pairs=sum(r['recorded_pairs'] for r in cases),
                                   expected_pairs=sum(r['expected_pairs'] for r in cases),
                                   result_recorded=bool(recorded_result))
                    for label, metric in [('wall', 'elapsed_ms'), ('repair', 'repair_ms'),
                                          ('initial', 'initial_repair_ms'), ('search', 'search_repair_ms')]:
                        ratios = [r[f'{metric}_ratio'] for r in cases if r[f'{metric}_ratio'] is not None]
                        summary[f'{label}_ratio'] = gmean(ratios)
                        summary[f'{label}_cases'] = len(ratios)
                        if cohort == 'all' and recorded_result:
                            interval = recorded_result.get(label, {})
                            summary.update({f'{label}_archived_{key}': interval.get(key)
                                            for key in ('ratio', 'lo', 'hi')})
                    tables['paired-experiments'].append(summary)
            except (ValueError, KeyError, TypeError) as error:
                issues.append(f'{source}/{experiment}/settings.json or result.json: {error}')


def replay_fields(line):
    return dict(field.split('=', 1) for field in line.split())


def parse_replay(arm, settings):
    verified = int(replay_fields(arm['verified'])['verified_states'])
    if not 0 < verified <= 4096:
        raise ValueError('invalid verified corpus size')
    if not arm['output']:
        return dict(verified_states=verified, timed=False), {}
    first, *rest = arm['output'].strip().splitlines()
    header = replay_fields(first)
    cpus = []
    for group in header['cpus'].split(','):
        bounds = group.split('-')
        cpus.extend(range(int(bounds[0]), int(bounds[-1]) + 1))
    allocation(cpus)
    n, repeats = int(header['states']), int(header['repeats'])
    if (set(cpus) != set(settings['cpus']) or int(header['workers']) != 8 or n != verified
            or repeats != settings['repeats'] or repeats <= 0):
        raise ValueError('replay header differs from settings or verified corpus')
    workers = []
    for line in rest:
        fields = replay_fields(line)
        digest = fields.pop('digest')
        if not re.fullmatch(r'[0-9a-fA-F]{16}', digest):
            raise ValueError('invalid replay digest')
        w = {k: int(v) for k, v in fields.items()}
        if not 0 <= w['repair_ns'] <= w['wall_ns'] or w['states'] <= 0:
            raise ValueError('invalid replay worker measurements')
        worker_id = w.pop('worker')
        workers.append(dict(w, worker_id=worker_id, digest=digest.lower()))
    workers = worker_index(workers)
    totals = dict(verified_states=verified, timed=True, repeats=repeats)
    if sum(w['states'] for w in workers.values()) != n * repeats:
        raise ValueError('replay shard sizes differ from corpus and repeats')
    for metric in ('wall_ns', 'repair_ns'):
        distances = distribution(w[metric] for w in workers.values())
        if int(header[f'slowest_shard_{metric}']) != distances['max_worker']:
            raise ValueError('replay header differs from slowest shard')
        totals.update({f'{metric}_{k}': v for k, v in distances.items() if k != 'worker_count'})
        totals[f'{metric}_max_worker_id'] = max(workers, key=lambda w: workers[w][metric])
    return totals, workers


def read_replay(root, manifests, tables, issues):
    hashes = {}
    for source in REPLAY:
        folder = root / source
        if not (folder / 'settings.json').is_file():
            continue
        try:
            settings = load(folder / 'settings.json')
            allocation(settings['cpus'])
            expected = set(settings['corpora'])
        except (ValueError, KeyError, TypeError) as error:
            issues.append(f'{source}/settings.json: {error}')
            continue
        experiments = defaultdict(list)
        for path in sorted(folder.glob('*.json')):
            if path.stem == 'settings':
                continue
            experiment, _, case = path.stem.partition('-')
            try:
                if case not in expected:
                    raise ValueError('unknown corpus')
                corpus_path = root / 'attribution' / 'development' / case / 'corpus.bin'
                if corpus_path.is_file():
                    if case not in hashes:
                        hashes[case] = hashlib.sha256(corpus_path.read_bytes()).hexdigest()
                    if hashes[case] != settings['corpora'][case]:
                        raise ValueError('corpus does not match replay settings')
                arms = sorted(load(path), key=lambda arm: arm['mask'])
                if len(arms) != 2 or arms[0]['mask'] == arms[1]['mask']:
                    raise ValueError('expected two distinct replay arms')
                if experiment.isdigit():
                    number = int(experiment)
                    control = 1 << 7 if number in (9, 10, 11) else 0
                    if number <= 0 or [a['mask'] for a in arms] != [control, control | (1 << (number - 1))]:
                        raise ValueError('replay arm masks differ from experiment')
                (a, wa), (b, wb) = [parse_replay(arm, settings) for arm in arms]
                if a['verified_states'] != b['verified_states'] or a['timed'] != b['timed']:
                    raise ValueError('replay arms have different verified or timed support')
                if a['timed'] and any((wa[i]['states'], wa[i]['digest']) !=
                                      (wb[i]['states'], wb[i]['digest']) for i in WORKERS):
                    raise ValueError('replay shard sizes or digests differ between arms')
                context = dict(metadata(manifests, 'development', case), source=source,
                               experiment=experiment, corpus_sha256=settings['corpora'][case])
                pair = dict(context, verified_states=a['verified_states'], timed=a['timed'],
                            control_mask=arms[0]['mask'], test_mask=arms[1]['mask'])
                for label, arm, totals, workers in [('control', arms[0], a, wa), ('test', arms[1], b, wb)]:
                    arm_context = dict(context, arm=label, mask=arm['mask'])
                    tables['replay-arms'].append(dict(arm_context, **totals))
                    for _, w in sorted(workers.items()):
                        tables['replay-workers'].append(dict(arm_context, **w))
                for metric in ('wall_ns', 'repair_ns'):
                    key = f'{metric}_max_worker'
                    pair[f'{metric}_slowest_ratio'] = ratio(b[key], a[key]) if a['timed'] else None
                tables['replay-cases'].append(pair)
                experiments[experiment].append(pair)
            except (ValueError, KeyError, TypeError, IndexError) as error:
                issues.append(f'{source}/{path.name}: {error}')
        for experiment, cases in sorted(experiments.items(), key=lambda pair: experiment_order(pair[0])):
            tables['replay-experiments'].append(dict(source=source, experiment=experiment,
                expected_cases=len(expected), verified_cases=len(cases),
                timed_cases=sum(r['timed'] for r in cases),
                slowest_wall_ratio=gmean(r['wall_ns_slowest_ratio'] for r in cases
                                         if r['wall_ns_slowest_ratio'] is not None),
                slowest_repair_ratio=gmean(r['repair_ns_slowest_ratio'] for r in cases
                                           if r['repair_ns_slowest_ratio'] is not None)))


def table(headers, rows):
    def line(fields):
        return '| ' + ' | '.join('—' if field is None else str(field) for field in fields) + ' |'
    return [line(headers), line(['---'] * len(headers)), *map(line, rows), '']


def percent_change(value):
    return f'{100 * (value - 1):+.2f}%' if value is not None else '—'


def coverage(rows, mode):
    available = [r for r in rows if r[f'{mode}_recorded']]
    calls = sum(r[f'{mode}_calls'] for r in available)
    sampled = sum(r[f'{mode}_sampled_calls'] for r in available)
    return f'{len(available)}/{len(rows)} cases, {sampled:,}/{calls:,} calls'


def median_wall_change(rows, mode):
    values = [r[f'{mode}_wall_ratio'] for r in rows if r.get(f'{mode}_wall_ratio') is not None]
    return percent_change(median(values)) if values else '—'


def render(tables, issues):
    lines = ['# Eight-worker repair diagnostics', '',
        'This report summarizes saved fixed-work diagnostics, replay and selection runs. Timing values are '
        'shown by case or as ratios of matched arms. Partial cohorts show recorded and expected counts. '
        'A dash marks an unavailable measurement or an undefined ratio.', '', '## Attribution', '']
    all_cases = tables['attribution-cases']
    if all_cases:
        groups = defaultdict(list)
        for row in all_cases:
            groups[row['source'], row['phase'], row['group'] or 'unclassified', row['start'] or 'unknown'].append(row)
        lines += table(['Run', 'Phase', 'Group', 'Start', 'Matched cases', 'Counter coverage', 'Timer coverage',
                        'Median counter wall change', 'Median timer wall change'],
            ((*key, f"{sum(r['fixed_recorded'] for r in rows)}/{len(rows)}", coverage(rows, 'counters'),
              coverage(rows, 'timers'), median_wall_change(rows, 'counters'), median_wall_change(rows, 'timers'))
             for key, rows in sorted(groups.items())))
        lines += ['Wall change compares each diagnostic dispatch with its plain arm. Each case contributes '
                  'one pair per mode. Coverage counts include all calls and the sampled subset. Counter '
                  'frequencies describe observed samples with no extrapolation.', '',
                  '### Initial and AILS repair by public case', '']
        public = [r for r in all_cases if r['group'] == 'public-x' and r['fixed_recorded']]
        if public:
            lines += table(['Run', 'Case', 'Fleet limit', 'Initial repair ms', 'AILS repair ms', 'Workers in AILS',
                            'First checked ms', 'Largest sampled region', 'Region share', 'Replay states'],
                ((r['source'], r['case'], r['fleet_limit'], fmt(r['initial_repair_ms']), fmt(r['search_repair_ms']),
                  r['active_workers'], fmt(r['first_checked_ms']), r.get('largest_region'),
                  f"{100 * r['largest_region_ns'] / r['sampled_elapsed_ns']:.1f}%"
                  if r.get('sampled_elapsed_ns') else None, r['retained'])
                 for r in sorted(public, key=lambda r: (r['source'], r['fleet_limit'], r['case']))))
        lines += ['Initial and AILS repair above are sums of plain-arm worker times. The sampled timer arm '
                  'records exclusive regions and unattributed elapsed time across sites. Sampling gives '
                  'uneven coverage across sites and outcomes, especially in short warm starts.', '',
                  '### Repair calls on warm days', '']
        warm_groups = [(key, [r for r in rows if 'search_calls' in r])
                       for key, rows in sorted(groups.items()) if key[-1] == 'warm']
        if warm_groups:
            lines += table(['Run', 'Phase', 'Group', 'Cases with profiles', 'Warm bypasses', 'Cold calls',
                            'Warm calls', 'Perturbed warm calls', 'AILS calls'],
                ((*key[:3], len(rows), *[sum(r[field] for r in rows)
                    for field in ('warm_bypasses', *(f'{site}_calls' for site in SITES))])
                 for key, rows in warm_groups))
        else:
            lines += ['No warm cases are identified by the available manifests.', '']
        lines += ['All cases and call sites are in the CSVs. The `warm` and `perturbed_warm` sites cover '
                  'warm-start repair calls, and `search` covers AILS after initialization. A warm bypass '
                  'records a start accepted without a repair call. Outcome-specific mean elapsed time '
                  'uses the sum of elapsed time for that outcome divided by the sampled count for that '
                  'outcome. `repaired` covers successful calls that applied a move, with initially feasible '
                  'calls recorded separately. `successful` includes both.', '',
                  'Worker percentiles describe per-worker cumulative values within one dispatch. Cache '
                  'hit rate uses hits divided by hits plus misses. Shifted customers are recorded across '
                  'repair operations. The two final profiles also count transfers inside inter-route moves. Corpus '
                  'strata describe retained replay states. Profiler site and outcome counts describe naturally '
                  'occurring calls. See capture-distribution.csv for the final controls and candidate before and after sampling.', '']
    else:
        lines += ['No attribution records are available.', '']
    lines += ['## Replay', '']
    if tables['replay-experiments']:
        lines += table(['Run', 'Experiment', 'Verified cases', 'Timed cases', 'Slowest shard wall ratio',
                        'Slowest shard repair ratio'],
            ((r['source'], r['experiment'], f"{r['verified_cases']}/{r['expected_cases']}", r['timed_cases'],
              fmt(r['slowest_wall_ratio']), fmt(r['slowest_repair_ratio'])) for r in tables['replay-experiments']))
        lines += ['Wall time includes state restoration and checking the replay digest. Repair time measures '
                  'the repair call. The slowest shard is the maximum of eight worker totals within each arm. '
                  'Each timed case contributes one matched ratio to its experiment. Trace-only runs show '
                  'verification coverage.', '']
    else:
        lines += ['No replay records are available.', '']
    for source, heading in [('screen', 'Individual experiments'), ('compare', 'Combined development comparison'),
                            ('integration', 'Selection and removals')]:
        lines += [f'## {heading}', '']
        experiments = [r for r in tables['paired-experiments'] if r['source'] == source]
        if experiments:
            lines += table(['Experiment', 'Cohort', 'Control mask', 'Test mask', 'Complete cases',
                            'Pairs', 'Wall ratio', 'Repair ratio', 'Initial ratio', 'AILS ratio'],
                ((r['experiment'], r['cohort'], r['control_mask'], r['test_mask'],
                  f"{r['complete_cases']}/{r['expected_cases']}", f"{r['recorded_pairs']}/{r['expected_pairs']}",
                  *[fmt(r[f'{label}_ratio']) for label in ('wall', 'repair', 'initial', 'search')])
                 for r in experiments))
        else:
            lines += ['No paired results are available.', '']
    lines += ['Paired ratios compare test divided by control. Each case uses the median repetition ratio '
              'within each seed and the geometric mean across seeds. Cohort ratios give each eligible case '
              'equal weight. Zero-timing support and archived intervals are available in the CSVs. '
              'An unfinished cohort ratio summarizes its recorded pairs only.', '']
    if issues:
        lines += ['## Record errors', '', *[f'- {issue}' for issue in issues], '']
    lines += ['## CSV files', '', *[f'- [{name}.csv]({name}.csv)' for name, rows in sorted(tables.items()) if rows], '']
    return '\n'.join(lines)


def analyze(evidence, inputs, output):
    manifests = {}
    if inputs:
        for phase in ('development', 'generator-check', 'selection'):
            path = inputs / phase / 'manifest.json'
            if path.is_file():
                manifests.update({(phase, case['id']): case for case in load(path)['cases']})
    tables, issues = defaultdict(list), []
    read_attribution(evidence, manifests, tables, issues)
    read_replay(evidence, manifests, tables, issues)
    read_paired(evidence, manifests, tables, issues)
    output.mkdir(parents=True, exist_ok=True)
    for name, rows in tables.items():
        if rows:
            write_csv(output / f'{name}.csv', rows)
    (output / 'diagnostics.md').write_text(render(tables, issues), encoding='utf-8')
    return issues


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('evidence', 'inputs', 'output'):
        parser.add_argument(f'--{arg}', type=Path, required=arg != 'inputs')
    args = parser.parse_args()
    if not args.evidence.is_dir():
        parser.error(f'evidence directory does not exist: {args.evidence}')
    if args.inputs and not args.inputs.is_dir():
        parser.error(f'input manifest directory does not exist: {args.inputs}')
    issues = analyze(args.evidence, args.inputs, args.output)
    print(f'Wrote {args.output / "diagnostics.md"} with {len(issues)} record errors')
    return bool(issues)


if __name__ == '__main__':
    raise SystemExit(main())
