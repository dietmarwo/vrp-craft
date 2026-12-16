"""Coverage and feasibility regressions for cooperative VRPDDP pricing."""

import json
import time
import unittest

from vrp_craft import vrpddp
from vrp_craft.route_pool import RoutePool
from vrp_craft.vrpddp_pricing import add_priced


def _fixture():
    return vrpddp._instance(
        {
            "num_customers": 3,
            "vehicle_capacity": 2,
            "customers": [
                {"id": node, "delivery_demand": 1, "pickup_demand": 1} for node in range(1, 4)
            ],
            "distance_matrix": [[0, 50, 50, 50], [50, 0, 10, 1], [50, 10, 0, 10], [50, 1, 10, 0]],
        }
    )


class Pricing(unittest.TestCase):
    def test_negative_route_and_positive_complement_form_a_better_cover(self):
        data = _fixture()
        incumbent = vrpddp._encode_solution(data, [(1, 4, 2, 5), (3, 6)])
        duals = {1: 50, 2: 50, 3: 50, 4: 5, 5: 5, 6: 50}
        pool = RoutePool()
        report = {}

        result = add_priced(data, pool, duals, incumbent, time.monotonic() + 1.0, report)

        self.assertEqual(result["objective_value"], 201)
        self.assertEqual(vrpddp._check_solution(data, result), result)
        self.assertIn((100, (2, 5)), list(pool))
        self.assertGreater(100, sum(duals[node] for node in (2, 5)))
        for cost, route in pool:
            self.assertEqual(cost, vrpddp._route_cost(data, route))
        self.assertGreater(report["priced_negative_columns"], 0)
        self.assertGreater(report["priced_complement_columns"], 0)
        self.assertGreater(report["priced_cover_improvements"], 0)
        self.assertEqual(
            report["generated_columns"],
            report["priced_negative_columns"] + report["priced_complement_columns"],
        )
        json.dumps(report, allow_nan=False)

    def test_missing_duals_and_elapsed_deadline_leave_pool_and_witness_untouched(self):
        data = _fixture()
        incumbent = vrpddp._encode_solution(data, [(1, 4, 2, 5), (3, 6)])
        duals = {node: 40 for node in range(1, 7)}
        invalid = {**duals, 1: float("nan")}
        for values, seconds in ((duals, -1.0), ({1: 40}, 1.0), (invalid, 1.0)):
            pool = RoutePool()
            self.assertIs(
                add_priced(data, pool, values, incumbent, time.monotonic() + seconds, {}),
                incumbent,
            )
            self.assertEqual(len(pool), 0)
