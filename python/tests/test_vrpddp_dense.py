"""Check dense enumeration against independently validated route permutations."""

import itertools
import json
import time
import unittest

from vrp_craft import vrpddp
from vrp_craft.route_pool import RoutePool
from vrp_craft.vrpddp_dense import add_dense


def fixture(delivery, pickup):
    return vrpddp._instance({
        "num_customers": 3,
        "vehicle_capacity": 4,
        "customers": [
            {"id": node, "delivery_demand": d, "pickup_demand": p}
            for node, (d, p) in enumerate(zip(delivery, pickup), 1)
        ],
        "distance_matrix": [
            [0, 3, 8, 4],
            [3, 2, 1, 7],
            [8, 1, 0, 2],
            [4, 7, 2, 1],
        ],
    })


class DenseRoutes(unittest.TestCase):
    def test_cheapest_order_matches_brute_force(self):
        for delivery, pickup in (
            ([2, 1, 3], [1, 3, 2]),
            ([0, 2, 4], [3, 0, 4]),
            ([1, 1, 2], [1, 2, 1]),
        ):
            with self.subTest(delivery=delivery, pickup=pickup):
                data = fixture(delivery, pickup)
                expected = {}
                for size in range(1, 2 * data.n + 1):
                    for route in itertools.permutations(range(1, 2 * data.n + 1), size):
                        try:
                            cost = vrpddp._route_cost(data, route)
                        except ValueError:
                            continue
                        key = frozenset(route)
                        expected[key] = min(expected.get(key, cost), cost)

                pool, stats = RoutePool(), {}
                add_dense(data, pool, time.monotonic() + 2, stats)
                actual = {frozenset(route): cost for cost, route in pool}
                self.assertEqual(actual, expected)
                self.assertEqual(stats["status"], "complete")
                self.assertEqual(stats["enumerated"], len(expected))
                self.assertEqual(stats["services_covered"], 2 * data.n)
                for cost, route in pool:
                    self.assertEqual(cost, vrpddp._route_cost(data, route))
                json.dumps(stats, allow_nan=False)

    def test_pickup_order_and_initial_delivery_load(self):
        data = fixture([1, 1, 2], [1, 4, 1])
        pool = RoutePool()
        add_dense(data, pool, time.monotonic() + 2, {})
        routes = {frozenset(route): route for _, route in pool}
        # Backhaul 5 cannot precede any delivery aboard at the start.
        self.assertEqual(routes[frozenset((5, 3))], (3, 5))
        # Backhaul 4 could fit first, but it cannot be followed by its own delivery.
        self.assertEqual(routes[frozenset((4, 1))], (1, 4))

    def test_expired_deadline_leaves_pool_untouched(self):
        data = fixture([1, 1, 2], [1, 2, 1])
        route = (1, 4)
        incumbent = (vrpddp._route_cost(data, route), route)
        pool, stats = RoutePool(), {}
        pool.extend([incumbent])
        add_dense(data, pool, time.monotonic() - 1, stats)
        self.assertEqual(list(pool), [incumbent])
        self.assertEqual(stats["status"], "time_limit")
        self.assertEqual(stats["offered"], 0)

    def test_column_truncation_keeps_feasible_candidates_and_warm_cover(self):
        data = fixture([1, 1, 2], [1, 2, 1])
        incumbent = [
            (vrpddp._route_cost(data, (i, i + data.n)), (i, i + data.n))
            for i in range(1, data.n + 1)
        ]
        pool, stats = RoutePool(max_columns=2), {}
        pool.extend(incumbent)
        add_dense(data, pool, time.monotonic() + 2, stats)
        self.assertEqual(stats["status"], "column_limit")
        self.assertLessEqual(stats["offered"], 2)
        self.assertLessEqual(len(pool), 2)
        for cost, route in pool:
            self.assertEqual(cost, vrpddp._route_cost(data, route))
        self.assertEqual(pool.optimize(incumbent, seconds=0), incumbent)


if __name__ == "__main__":
    unittest.main()
