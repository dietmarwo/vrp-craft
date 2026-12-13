"""Check diagnostics attribution and partial evidence with fixtures, without running a solver."""

from collections import defaultdict
import json
from pathlib import Path
import tempfile
import unittest

from analysis import OUTCOMES, SITES, TIMINGS, parse_replay, read_paired, read_profile


def profile_worker(worker_id):
    by_site = {site: {outcome: dict(calls=0, sampled=0, elapsed_ns=0) for outcome in OUTCOMES}
               for site in SITES}
    if worker_id == 0:
        by_site['cold']['initially_feasible'].update(calls=1, sampled=1, elapsed_ns=10)
        by_site['search']['stalled'].update(calls=1)
        by_site['search']['repaired'].update(calls=1, sampled=1, elapsed_ns=90)
    buckets = {outcome: {key: sum(by_site[s][outcome][key] for s in SITES)
                         for key in ('calls', 'sampled', 'elapsed_ns')} for outcome in OUTCOMES}
    return dict(worker_id=worker_id, seed=worker_id + 100, warm_bypasses=0,
                sites={s: sum(b['calls'] for b in by_site[s].values()) for s in SITES},
                cold_attempts=[0, 0, 1] if worker_id == 0 else [],
                regions_ns={'application': 70 if worker_id == 0 else 0},
                unattributed_ns=30 if worker_id == 0 else 0,
                buckets=buckets, buckets_by_site=by_site)


class DiagnosticsTest(unittest.TestCase):
    def test_sampled_time_uses_outcome_specific_denominator(self):
        workers = [profile_worker(i) for i in range(8)]
        fixed = dict(mode='timers', stats={'workers': [dict(worker_id=w['worker_id'], seed=w['seed'],
            repairs=sum(w['sites'].values())) for w in workers]})
        tables = defaultdict(list)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'timers.json'
            path.write_text(json.dumps(dict(schema=1, mode='timers', sample_every=2, workers=workers)))
            outcomes, _ = read_profile(path, {'case': 'fixture'}, fixed, tables)
        self.assertEqual(outcomes['all', 'all']['sampled_calls'], 2)
        self.assertEqual(outcomes['all', 'all']['unsampled_calls'], 1)
        self.assertEqual(outcomes['search', 'repaired']['ns_per_sampled_call'], 90)
        self.assertEqual(outcomes['all', 'successful']['ns_per_sampled_call'], 50)
        self.assertIsNone(outcomes['search', 'stalled']['ns_per_sampled_call'])
        self.assertEqual([(r['worker'], r['attempt'], r['calls']) for r in tables['profile-cold-attempts']],
                         [(0, 2, 1), ('all', 2, 1)])

    def test_timed_replay_validates_slowest_shard_and_total(self):
        settings = dict(cpus=list(range(8)), repeats=3)
        workers = '\n'.join(f'worker={i} states=3 repair_ns={i + 1} wall_ns={2 * i + 2} digest={i:016x}'
                            for i in reversed(range(8)))
        header = ('cpus=0-7 workers=8 repeats=3 states=8 slowest_shard_wall_ns=16 '
                  'slowest_shard_repair_ns=8')
        arm = dict(verified='verified_states=8\n', output=f'{header}\n{workers}\n')
        summary, shards = parse_replay(arm, settings)
        self.assertEqual(summary['wall_ns_max_worker_id'], 7)
        self.assertEqual(summary['wall_ns_max_worker'], 16)
        self.assertEqual(summary['repair_ns_total'], 36)
        self.assertEqual(shards[0]['states'], 3)
        with self.assertRaisesRegex(ValueError, 'slowest shard'):
            parse_replay(dict(arm, output=arm['output'].replace('wall_ns=16', 'wall_ns=17', 1)), settings)
        verified, shards = parse_replay(dict(arm, output=''), settings)
        self.assertFalse(verified['timed'])
        self.assertEqual(shards, {})

    def test_partial_selection_retains_expected_blocks_and_zero_timing(self):
        tables, issues = defaultdict(list), []
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            matrix = root / 'integration' / 'full'
            matrix.mkdir(parents=True)
            (matrix / 'settings.json').write_text(json.dumps(dict(
                cpus=list(range(8)), masks=[0, 1], seeds=[52011], cases=['case'], reps=2)))
            common = dict(case='case', seed=52011, rep=0, active=8, status=0, route_sha256='routes',
                          work_sha256='work', repairs=16, failed_repairs=0)
            a = dict(common, order=1, mask=0, **dict.fromkeys(TIMINGS, 10))
            b = dict(common, order=0, mask=1, **dict.fromkeys(TIMINGS, 8))
            a['initial_repair_ms'] = b['initial_repair_ms'] = 0
            (matrix / 'case-52011-0.json').write_text(json.dumps([a, b]))
            read_paired(root, {}, tables, issues)
        self.assertEqual(issues, [])
        row, = tables['paired-cases']
        self.assertEqual(row['initial_repair_ms_zero_both'], 1)
        self.assertIsNone(row['initial_repair_ms_ratio'])
        summary, = tables['paired-experiments']
        self.assertEqual(summary['expected_pairs'], 2)
        self.assertEqual(summary['recorded_pairs'], 1)
        self.assertEqual(summary['complete_cases'], 0)
        self.assertAlmostEqual(summary['wall_ratio'], 0.8)


if __name__ == '__main__':
    unittest.main()
