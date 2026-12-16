"""Integration checks for the optional extended cooperative solver."""

import json
import unittest
from unittest.mock import patch

from vrp_craft import vrpddp
from vrp_craft.route_pool import RoutePool


def unit_load(n=10):
    return {
        "num_customers": n,
        "vehicle_capacity": 1,
        "customers": [{"id": i, "delivery_demand": 1, "pickup_demand": 1} for i in range(1, n + 1)],
        "distance_matrix": [[abs(i - j) for i in range(n + 1)] for j in range(n + 1)],
    }


class Extended(unittest.TestCase):
    def test_zero_budget_and_default(self):
        for n in (0, 10):
            case = unit_load(n)
            for profile in ("standard", "extended"):
                info = {}
                plan = vrpddp.solve_cooperative(case, profile=profile, time_limit=0, stats=info)
                self.assertEqual(info["cost"], vrpddp.validate_solution(case, plan))
                self.assertEqual(info["epochs"], 0)
                self.assertEqual("dense" in info, profile == "extended")
                json.dumps(info, allow_nan=False)

    @unittest.skipIf(vrpddp._native_solve is None, "needs the native search")
    def test_master_pricing_and_repair_integration(self):
        case = unit_load()
        stats = {}

        def fake_master(warm, **kw):
            if "stats" in kw:
                kw["stats"].update(status="time_limit", duals={j: 10 for j in range(1, 21)})
            return warm

        with (
            patch("vrp_craft.vrpddp_coop._stage_budgets", return_value=(0.25, 0.12, 0.35)),
            patch.object(RoutePool, "optimize", side_effect=fake_master),
        ):
            answer = vrpddp.solve_cooperative(
                case, time_limit=1.1, workers=1, profile="extended", stats=stats
            )
        self.assertEqual(stats["cost"], vrpddp.validate_solution(case, answer))
        # Native search can already have admitted every feasible column.
        self.assertGreater(stats["dense"]["offered"], 0)
        self.assertGreater(stats["large_repairs"], 0)
        self.assertEqual(stats["dual_rows"], 20)
        self.assertIn("priced_negative_columns", stats)
        json.dumps(stats, allow_nan=False)
