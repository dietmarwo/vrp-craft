#!/usr/bin/env python3
"""Compare fixed-work campaign decisions and every checked route in two exports."""

import argparse
import gzip
import json
from pathlib import Path


def decisions(folder):
    summary = json.loads((folder / 'summary.json').read_bytes())
    if summary['status'] != 'complete':
        raise ValueError(f'{folder}: requires a complete campaign')
    rounds = [generation['survivors'] for generation in summary['history']]
    finalists = [{key: row[key] for key in ('candidate_id', 'status', 'train_score', 'score')}
                 for row in summary['finalists']]
    chosen = summary['frozen']['candidate_sha256']
    return rounds, finalists, chosen


def verified_routes(folder):
    routes = {}
    with gzip.open(folder / 'attempts.jsonl.gz', 'rt') as archive:
        for line in archive:
            record = json.loads(line)
            if record['kind'] != 'solve' or record['state'] != 'completed':
                continue
            item, trial = record['result'], record['trial']
            case = trial['case']
            key = (trial['candidate_sha256'], record['phase'], case['id'], trial['seed'])
            if key in routes:
                raise ValueError(f'{folder}: duplicate completed trial {key}')
            routes[key] = (item['status'], item.get('cost'), item.get('routes_sha256'))
    return routes


def verify(first, second):
    if decisions(first) != decisions(second):
        raise ValueError('survivors, finalist scores or chosen candidate differ')
    first_routes = verified_routes(first)
    if first_routes != verified_routes(second):
        raise ValueError('independently checked costs, route bytes or trial statuses differ')
    return {'status': 'verified', 'verified_trials': len(first_routes),
            'matching': ['generation survivors', 'finalist scores', 'chosen candidate hash',
                         'trial statuses', 'trial costs', 'route hashes']}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('first', type=Path)
    parser.add_argument('second', type=Path)
    args = parser.parse_args()
    print(json.dumps(verify(args.first, args.second), sort_keys=True, indent=2))
