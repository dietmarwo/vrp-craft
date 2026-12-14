"""Exercise the installed VRPDDP Python API and its in-process Rust backend."""

import unittest
from unittest.mock import patch

from vrp_craft import vrpddp


class NativeVrpddp(unittest.TestCase):
    def setUp(self):
        self.instance = {
            "num_customers": 2,
            "vehicle_capacity": 10,
            "customers": [
                {"id": 1, "delivery_demand": 4, "pickup_demand": 3},
                {"id": 2, "delivery_demand": 3, "pickup_demand": 4},
            ],
            "distance_matrix": [[0, 5, 7], [5, 0, 2], [7, 2, 0]],
        }

    def solve_native(self, **options):
        stats = {}
        with patch.object(vrpddp, "_run_cli", side_effect=AssertionError("expected native solve")):
            result = vrpddp.solve(self.instance, time_limit=None, iterations=5, stats=stats, **options)
        self.assertEqual(stats["rust_status"], "completed")
        cost = vrpddp.validate_solution(self.instance, result)
        self.assertEqual(stats["cost"], cost)
        return result

    def test_native_solve(self):
        result = self.solve_native(seed=19)
        self.assertEqual(result["objective_value"], 14)
        self.assertEqual(len(result["routes"]), 1)

    def test_native_warm_start(self):
        warm = {"routes": [[0, 2, 4, 1, 3, 0]], "objective_value": 14}
        result = self.solve_native(seed=23, warm_start=warm)
        self.assertEqual(result["objective_value"], warm["objective_value"])
        self.assertEqual(result["routes"], warm["routes"])


if __name__ == "__main__":
    unittest.main()
