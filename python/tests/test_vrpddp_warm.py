"""Installed-wheel tests for constructed starts and the two-worker interface."""

import json
import tempfile
import unittest
from pathlib import Path

from vrp_craft import vrpddp


def case(n=20):
    return {
        "num_customers": n,
        "vehicle_capacity": 12,
        "customers": [
            {"id": i, "delivery_demand": i * 5 % 9, "pickup_demand": (i + 2) % 8}
            for i in range(n, 0, -1)
        ],
        "distance_matrix": [
            [(i + j + 3 * abs(i - j)) % 19 for j in range(n + 1)] for i in range(n + 1)
        ],
    }


@unittest.skipUnless(vrpddp._native_traced, "requires compiled extension")
class WarmStartTests(unittest.TestCase):
    def test_stages_and_diversity(self):
        data = case()
        seen = False
        for suffix in ("nn", "tour", "diverse", "split", "regret", "restart", "trim", "fast"):
            stats = {}
            plan = vrpddp.solve(
                data,
                strategy="warm_" + suffix,
                workers=2,
                iterations=10,
                seed=530,
                time_limit=None,
                stats=stats,
            )
            self.assertEqual(vrpddp.validate_solution(data, plan), plan["objective_value"])
            workers = stats["ils_workers"]
            self.assertEqual([w["mode"] for w in workers], ["joint", "separate"])
            self.assertTrue(all(w["warm_started"] for w in workers))
            keys = {w["warm"]["start_hash"] for w in workers}
            if suffix in ("nn", "tour"):
                self.assertEqual(len(keys), 1)
            else:
                seen |= len(keys) == 2
        self.assertTrue(seen)

    def test_external_and_invalid_inputs(self):
        data = case()
        opts = {"strategy": "warm_trim", "time_limit": 0}
        with self.assertRaises(ValueError):
            vrpddp.solve(data, **opts)
        opts["workers"] = 2
        warm = vrpddp.solve(data, strategy="dual", workers=2, iterations=25, time_limit=None)
        result = vrpddp.solve(data, warm_start=warm, **opts)
        self.assertLessEqual(result["objective_value"], warm["objective_value"])
        with self.assertRaises(ValueError):
            vrpddp.solve(data, warm_start=dict(warm, objective_value=-1), **opts)

    def test_cli(self):
        data = case()
        with tempfile.TemporaryDirectory() as root:
            src, dst, log = [Path(root) / f for f in ("data.json", "plan.json", "stats.json")]
            src.write_text(json.dumps(data))
            args = [
                "--instance",
                str(src),
                "--output",
                str(dst),
                "--stats",
                str(log),
                "--strategy",
                "warm_restart",
                "--workers",
                "2",
                "--iterations",
                "20",
                "--no-time-limit",
            ]
            self.assertEqual(vrpddp.main(args), 0)
            self.assertIn("warm", json.loads(log.read_text())["ils_workers"][1])
            vrpddp.validate_solution(data, json.loads(dst.read_text()))
