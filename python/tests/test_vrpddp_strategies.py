"""Native-only routing strategies, output conversion and budget guardrails."""
import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path

from vrp_craft import vrpddp as v


def sample(capacity=10):
    return {
        "num_customers": 3,
        "vehicle_capacity": capacity,
        "customers": [
            {"id": i, "delivery_demand": d, "pickup_demand": p}
            for i, d, p in [(2, 2, 8), (3, 0, 0), (1, 8, 2)]
        ],
        "distance_matrix": [[0, 5, 5, 2], [5, 0, 1, 3], [5, 1, 0, 3], [2, 3, 3, 0]],
    }


class Strategies(unittest.TestCase):
    def test_encoding(self):
        x = sample()
        a = v.encode_routes(x, [[1, 2, 3]], joint=True)
        b = v.encode_routes(x, [[4, 1, 5, 2, 6, 3]])
        self.assertEqual(a, b)
        self.assertEqual(v.validate_solution(x, b), 11)
        x["distance_matrix"][1][1] = 3
        self.assertEqual(v.encode_routes(x, [[1, 2, 3]], joint=True)["objective_value"], 14)
        for routes in ([[1, 1, 2]], [[1, 3]], [[True, 2, 3]], [[2, 1, 3]], [[0, 1, 2, 3]]):
            with self.assertRaises(ValueError):
                v.encode_routes(x, routes, joint=True)

    def test_deterministic_native_and_modes(self):
        x = sample()
        for name in ("joint", "separate", "dual", "joint_classic", "separate_classic", "adaptive"):
            workers = 1 if name in ("joint", "separate") else 2
            a, b = {}, {}
            options = dict(strategy=name, workers=workers, iterations=45, time_limit=None, seed=530)
            z = v.solve(x, stats=a, **options)
            self.assertEqual(z, v.solve(x, stats=b, **options))
            self.assertEqual(v.validate_solution(x, z), a["cost"])
            self.assertEqual(a["iterations"], b["iterations"])
            self.assertEqual(a["iterations"], workers * 45)
            self.assertEqual(len(a["ils_workers"]), 2 if name in ("dual", "adaptive") else 1)
            for trace in a["ils_workers"]:
                self.assertEqual(trace["iterations"], 45)
                self.assertGreater(sum(trace["attempted_moves"]), 0)
            if name == "adaptive":
                self.assertEqual([r["mode"] for r in a["ils_workers"]], ["separate"] * 2)

    def test_budget_and_validation(self):
        x = sample()
        warm = v.encode_routes(x, [[1, 2, 3]], joint=True)
        for kwargs in (dict(strategy="dual"), dict(strategy="joint", workers=2),
                       dict(strategy="unknown"), dict(strategy="separate", binary="x")):
            with self.assertRaises(ValueError):
                v.solve(x, time_limit=0, **kwargs)
        for limit in [0, 0.00001, .03]:
            answer = v.solve(x, strategy="dual", workers=2, warm_start=warm, time_limit=limit)
            self.assertLessEqual(v.validate_solution(x, answer), warm["objective_value"])
        with self.assertRaises(ValueError):
            v.solve(x, strategy="joint", warm_start=dict(warm, objective_value=12))

    def test_classic_extension_contract(self):
        x = v._instance(sample())
        self.assertEqual(len(v._native_solve(
            x.capacity, x.delivery, x.pickup, x.distance, iterations=0
        )), 6)
        self.assertEqual(v.solve(sample(), iterations=0), v.solve(sample(), iterations=0, strategy="classic"))

    def test_strategy_names_and_command_line(self):
        self.assertEqual(v.STRATEGIES[0], "classic")
        for bad in (None, 1, "Dual", ["dual"]):
            with self.assertRaises(ValueError):
                v.solve(sample(), strategy=bad, time_limit=0)
        with tempfile.TemporaryDirectory() as folder:
            data, out, info = (Path(folder) / name for name in ("in.json", "out.json", "stats.json"))
            data.write_text(json.dumps(sample()))
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as stop:
                v.main(["--instance", str(data), "--strategy", "unknown"])
            self.assertEqual(stop.exception.code, 2)
            with contextlib.redirect_stderr(io.StringIO()) as error:
                self.assertEqual(v.main(["--instance", str(data), "--strategy", "dual"]), 1)
            self.assertIn("workers=2", error.getvalue())
            self.assertEqual(v.main([
                "--instance", str(data), "--output", str(out), "--stats", str(info),
                "--strategy", "dual", "--workers", "2", "--no-time-limit", "--iterations", "20",
            ]), 0)
            answer = json.loads(out.read_text())
            self.assertEqual(v.validate_solution(sample(), answer), answer["objective_value"])
            self.assertEqual([w["mode"] for w in json.loads(info.read_text())["ils_workers"]],
                             ["joint", "separate"])
