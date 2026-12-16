"""End-to-end native population search and statistics."""

import json
import tempfile
import unittest
from pathlib import Path

from vrp_craft import vrpddp


def fixture(n=15):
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


@unittest.skipUnless(vrpddp._native_traced, "needs the in-process extension")
class Population(unittest.TestCase):
    def test_stages(self):
        data = fixture()
        for strategy in ("population_inherit", "population_relink", "population"):
            stats = {}
            opts = {
                "workers": 2,
                "seed": 13,
                "iterations": 55,
                "time_limit": None,
                "strategy": strategy,
            }
            result = vrpddp.solve(data, stats=stats, **opts)
            self.assertEqual(result, vrpddp.solve(data, **opts))
            self.assertEqual(stats["cost"], vrpddp.validate_solution(data, result))
            self.assertEqual(stats["iterations"], 110)
            pop, control = stats["ils_workers"]
            self.assertEqual((pop["mode"], control["mode"]), ("population", "separate"))
            self.assertNotIn("population", control)
            p = pop["population"]
            self.assertEqual(p["paired"] + p["same_route_apart"] + p["cross_route"], 15)
            self.assertGreater(p["inheritances"], 0)
            self.assertGreater(p["decodes"], 0)
            self.assertEqual("guide_steps" in p, strategy != "population_inherit")
            self.assertEqual("repair_proofs" in p, strategy == "population")
            json.dumps(stats, allow_nan=False)

    def test_warm_validation_and_budget(self):
        data = fixture()
        opts = {"strategy": "population", "workers": 2}
        initial = vrpddp.solve(data, iterations=30, time_limit=None, **opts)
        for duration in (0, 0.000001, 0.03):
            sol = vrpddp.solve(data, warm_start=initial, time_limit=duration, **opts)
            self.assertLessEqual(vrpddp.validate_solution(data, sol), initial["objective_value"])
        with self.assertRaises(ValueError):
            vrpddp.solve(data, strategy="population", workers=1)
        with self.assertRaises(ValueError):
            vrpddp.solve(data, warm_start=dict(initial, objective_value=-1), **opts)

    def test_cli(self):
        data = fixture()
        with tempfile.TemporaryDirectory() as folder:
            inp, out, log = [Path(folder) / item for item in ("in", "out", "stats")]
            inp.write_text(json.dumps(data), encoding="utf-8")
            args = [
                "--instance",
                str(inp),
                "--output",
                str(out),
                "--stats",
                str(log),
                "--strategy",
                "population",
                "--workers",
                "2",
                "--iterations",
                "25",
                "--no-time-limit",
            ]
            self.assertEqual(vrpddp.main(args), 0)
            answer = json.loads(out.read_text(encoding="utf-8"))
            stats = json.loads(log.read_text(encoding="utf-8"))
            self.assertEqual(stats["cost"], vrpddp.validate_solution(data, answer))
            self.assertIn("population", stats["ils_workers"][0])

    def test_protected_joint(self):
        data = fixture()
        stats = {}
        opts = {"workers": 2, "iterations": 30, "time_limit": None, "seed": 530}
        result = vrpddp.solve(data, strategy="population_joint", stats=stats, **opts)
        self.assertEqual(vrpddp.validate_solution(data, result), stats["cost"])
        control = {}
        vrpddp.solve(data, strategy="dual", stats=control, **opts)
        population, joint = stats["ils_workers"]
        self.assertGreater(population["population"]["repair_proofs"], 0)
        self.assertEqual(joint["mode"], "joint")
        self.assertEqual(joint["cost"], control["ils_workers"][0]["cost"])
        self.assertLessEqual(stats["cost"], joint["cost"])
