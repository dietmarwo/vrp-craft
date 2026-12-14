import copy
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import time
import unittest

from generate import encoded, instance
from verify import measure


ROOT = Path(__file__).resolve().parents[2]
BINARY = Path(os.environ.get("VRPDDP_BINARY", ROOT / "target/release/vrpddp")).resolve()
BRIDGE = ROOT / "python/vrp_craft/vrpddp.py"
SPEC = importlib.util.spec_from_file_location("_vrpddp_source_test", BRIDGE)
vrpddp = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = vrpddp
SPEC.loader.exec_module(vrpddp)


def tiny_input():
    return {
        "num_customers": 3,
        "vehicle_capacity": 10,
        "customers": [
            {"id": 2, "delivery_demand": 2, "pickup_demand": 9},
            {"id": 3, "delivery_demand": 9, "pickup_demand": 2},
            {"id": 1, "delivery_demand": 8, "pickup_demand": 8},
        ],
        "distance_matrix": [[0, 50, 50, 50], [50, 0, 1, 1], [50, 1, 0, 1], [50, 1, 1, 0]],
    }


def tiny_warm_start():
    depot = dict(node_id=0, role="depot", customer_id=0, delivery=0, pickup=0)
    return {
        "objective_value": 202,
        "routes": [[0, 1, 2, 5, 0], [0, 3, 6, 4, 0]],
        "routes_detailed": [
            [depot.copy(),
             dict(node_id=1, role="linehaul", customer_id=1, delivery=8, pickup=0),
             dict(node_id=2, role="linehaul", customer_id=2, delivery=2, pickup=0),
             dict(node_id=5, role="backhaul", customer_id=2, delivery=0, pickup=9),
             depot.copy()],
            [depot.copy(),
             dict(node_id=3, role="linehaul", customer_id=3, delivery=9, pickup=0),
             dict(node_id=6, role="backhaul", customer_id=3, delivery=0, pickup=2),
             dict(node_id=4, role="backhaul", customer_id=1, delivery=0, pickup=8),
             depot.copy()],
        ],
    }


class IndependentChecks(unittest.TestCase):
    def test_accepts_split_and_rejects_serialization_mismatches(self):
        data = tiny_input()
        warm = tiny_warm_start()
        self.assertEqual(measure(data, warm), dict(cost=202, route_count=2,
                                                   split_customers=1, split_fraction=1 / 3))
        self.assertEqual(vrpddp.validate_solution(data, warm), 202)

        wrong_cost = copy.deepcopy(warm)
        wrong_cost["objective_value"] = 201
        wrong_detail = copy.deepcopy(warm)
        wrong_detail["routes_detailed"][0][1]["delivery"] = 9
        wrong_route = copy.deepcopy(warm)
        wrong_route["routes"][1][1] = 1
        for invalid in [wrong_cost, wrong_detail, wrong_route]:
            with self.subTest(invalid=invalid):
                with self.assertRaises(ValueError):
                    measure(data, invalid)
                with self.assertRaises(ValueError):
                    vrpddp.validate_solution(data, invalid)

    def test_generated_matrix_is_seeded_and_has_expected_load_regime(self):
        for regime in ["low", "mixed", "high"]:
            with self.subTest(regime=regime):
                generated = instance(regime, 12, 781)
                self.assertEqual(encoded(generated), encoded(instance(regime, 12, 781)))
                self.assertNotEqual(encoded(generated), encoded(instance(regime, 12, 782)))
                matrix = generated["distance_matrix"]
                self.assertEqual(matrix, [list(row) for row in zip(*matrix)])
                self.assertTrue(all(row[i] == 0 for i, row in enumerate(matrix)))
                self.assertEqual(len(matrix), 13)
        heavy = instance("high", 12, 781)["customers"]
        self.assertTrue(all(max(row["delivery_demand"], row["pickup_demand"]) >= 77 for row in heavy))

    @unittest.skipUnless(importlib.util.find_spec("highspy"), "optional highspy is unavailable")
    def test_highs_recombines_known_feasible_columns(self):
        data = tiny_input()
        model = vrpddp._instance(data)
        incumbent = vrpddp._encode_solution(model, [[1, 4], [2, 5], [3, 6]])
        self.assertEqual(measure(data, incumbent)["cost"], 300)
        solution, status = vrpddp._recombine(model, incumbent, [[1, 2, 5], [3, 6, 4], [3]],
                                             time.monotonic() + 2)
        self.assertEqual(status, "optimal")
        self.assertEqual(measure(data, solution)["cost"], 202)


@unittest.skipUnless(BINARY.is_file(), "build cargo --release --bin vrpddp or set VRPDDP_BINARY")
class BinaryRoundTrips(unittest.TestCase):
    def test_rust_stdin_stdout_preserve_checker_schema(self):
        data = tiny_input()
        result = subprocess.run([str(BINARY), "--iterations", "0"], input=encoded(data),
                                text=True, capture_output=True, timeout=5, check=True)
        solution = json.loads(result.stdout)
        self.assertEqual(measure(data, solution)["cost"], 300)
        self.assertEqual(vrpddp.validate_solution(data, solution), 300)

    def test_direct_binary_rejects_malformed_inputs(self):
        data = tiny_input()
        unbalanced = copy.deepcopy(data)
        unbalanced["distance_matrix"][1][0] = 2
        duplicate = copy.deepcopy(data)
        duplicate["customers"][1]["id"] = duplicate["customers"][0]["id"]
        for payload in ["{", encoded(unbalanced), encoded(duplicate), encoded(data) + "{}"]:
            with self.subTest(payload=payload):
                result = subprocess.run([str(BINARY), "--iterations", "0"], input=payload,
                                        text=True, capture_output=True, timeout=5)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, "")
                self.assertTrue(result.stderr)

    def test_python_cli_reads_and_reemits_a_warm_start(self):
        data = tiny_input()
        warm = tiny_warm_start()
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            source, warm_path, output, stats = (directory / name for name in
                                                ("input.json", "warm.json", "output.json", "stats.json"))
            source.write_text(encoded(data), encoding="utf-8")
            warm_path.write_text(encoded(warm), encoding="utf-8")
            subprocess.run([sys.executable, vrpddp.__file__, "--instance", str(source),
                            "--warm-start", str(warm_path), "--output", str(output),
                            "--stats", str(stats), "--binary", str(BINARY), "--time-limit", "2",
                            "--iterations", "0"], capture_output=True, timeout=5, check=True)
            self.assertEqual(measure(data, json.loads(output.read_text()))["cost"], 202)
            result = json.loads(stats.read_text())
            self.assertEqual(result["cost"], 202)
            self.assertEqual(result["iterations"], 0)

    @unittest.skipUnless(importlib.util.find_spec("highspy"), "optional highspy is unavailable")
    def test_highs_path_produces_a_checked_incumbent(self):
        data = tiny_input()
        stats = {}
        solution = vrpddp.solve(data, binary=BINARY, time_limit=2, iterations=40, master=True,
                                pool_limit=64, stats=stats)
        self.assertEqual(measure(data, solution)["cost"], stats["cost"])
        self.assertLessEqual(stats["cost"], stats["rust_cost"])
        self.assertIn(stats["master_status"], {"optimal", "time_limit", "feasible"})


if __name__ == "__main__":
    unittest.main()
