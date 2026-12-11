"""Deterministic campaign and independent worker safety regressions."""

from pathlib import Path
import random
import tempfile
import unittest
from unittest.mock import patch

from campaign import (DESIGN_NAMES, Ledger, early_decision, judge_decision, parents_for, public_rows,
                      source_shape)
from worker import solve


class CampaignTest(unittest.TestCase):
    def test_paper_manifest(self):
        rows = public_rows()
        self.assertEqual([row['id'] for row in rows], list(DESIGN_NAMES))
        self.assertEqual(sum(int(row['dimension']) * 3 for row in rows) * 2, 28014)

    def test_parent_selection_and_tie_order(self):
        population = [{"candidate_id": key, "score": score}
                      for key, score in (('c', 1), ('b', 0), ('a', 0))]
        one = parents_for(population, 'inspired', random.Random(95))
        two = parents_for(population[::-1], 'inspired', random.Random(95))
        self.assertEqual(one, two)
        self.assertEqual(len({parent['candidate_id'] for parent in one}), 2)
        self.assertEqual(parents_for(population, 'independent', random.Random(95)), [])

    def test_dedup(self):
        a = b"AILS-CANDIDATE 1\nkind=designed\nstrategy=rank\nanchor=demand\nscore=0.0 depot -\n"
        b = b"AILS-CANDIDATE 1\n# nice\nanchor=demand\nstrategy=rank\nscore=0 depot  -\nkind=designed\n"
        self.assertEqual(source_shape(a), source_shape(b))
        self.assertNotEqual(source_shape(a), source_shape(b.replace(b'0 depot', b'1 depot')))

    def test_vote_and_probabilistic_cutoff(self):
        ballots = [{"model": "fixture", "version": "1", "prompt": "test", "usage": {},
                    "sample_seed": i, "decision": value}
                   for i, value in enumerate(('reject', 'reject', 'evaluate'))]
        self.assertTrue(judge_decision(ballots)['reject'])
        self.assertFalse(judge_decision(ballots[1:] + [{**ballots[2], 'sample_seed': 3}])['reject'])
        self.assertFalse(early_decision(9, 9, 0.1, 0)['reject'])
        self.assertEqual(early_decision(9, 8, 0.1, 0.01)['probability'], 0.1)
        self.assertEqual(early_decision(15, 8, 0.1, 0.10)['probability'], 0.15)
        self.assertEqual(early_decision(21, 8, 0.1, 0.19)['probability'], 0.2)
        self.assertFalse(early_decision(21, 8, 0.1, 0.201)['reject'])

    def test_recover_ledger_after_interruption(self):
        with tempfile.TemporaryDirectory() as output:
            path = Path(output)
            before = Ledger(path)
            before.record_proposal('proposal:0', {'candidate': 'fixture'}, judge_calls=3)
            good = before.start('cached', 'solve', 10, phase='train')
            before.finish(good, {'process': {'cpu_seconds': 0.5}})
            before.start('pending', 'solve', 10, phase='train')
            restarted = Ledger(path)
            self.assertEqual(restarted.completed['cached']['process']['cpu_seconds'], 0.5)
            self.assertNotIn('pending', restarted.completed)
            self.assertAlmostEqual(restarted.work['solver_core_hours'], 10.5 / 3600)
            self.assertEqual(restarted.completed['proposal:0'], {'candidate': 'fixture'})
            self.assertEqual(restarted.work['proposal_calls'], 1)
            self.assertEqual(restarted.work['judge_calls'], 3)
            self.assertEqual(restarted.attempts[-1]['state'], 'interrupted')
            retry = restarted.start('pending', 'solve', 10, phase='train')
            restarted.finish(retry, {'process': {'cpu_seconds': 0.25}})
            checked = Ledger(path)
            self.assertEqual(checked.work['solver_launches'], 3)
            self.assertEqual(checked.completed['pending']['process']['cpu_seconds'], 0.25)

    def test_reject_incomplete_incorrect_crashed_and_invalid_solver(self):
        process = {"timeout": False, "returncode": 0, "stderr": "iterations=3 selector_calls=3",
                   "stdout": "AILS-ROUTES 1 external-ids\nroute 1 2\ncost 4\n"}
        case = {"path": 'fixture', "limit": 3, "fleet": None, "previous": None, "capacity": 2,
                "coords": {1: (0, 0), 2: (2, 0)}, "demand": {1: 0, 2: 1}, "reference_cost": 4}
        for fields, want in (({}, 'ok'), ({'timeout': True}, 'timeout'), ({'returncode': -6}, 'crash'),
                             ({'returncode': 5}, 'invalid_selector'),
                             ({'stderr': 'iterations=2 selector_calls=2'}, 'invalid_output'),
                             ({'stderr': 'iterations=3 selector_calls=0'}, 'invalid_output'),
                             ({'stdout': process['stdout'].replace('route 1', 'route 2')}, 'invalid_output'),
                             ({'stdout': process['stdout'].replace('cost 4', 'cost 3')}, 'invalid_output')):
            with self.subTest(want=want, fields=fields), patch('worker.run', return_value=process | fields):
                observed = solve('fixture-binary', case, 0, {'mode': 'iterations'}, 0, 1)
                self.assertEqual(observed['status'], want)


if __name__ == '__main__':
    unittest.main()
