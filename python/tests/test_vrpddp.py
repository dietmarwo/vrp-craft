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


def grid_instance(n, capacity, seed):
    """An original instance whose routes hold few services, so exact pricing applies."""
    state = seed
    def draw(bound):
        nonlocal state
        state = (state * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (state >> 33) % bound
    points = [(50, 50)] + [(draw(101), draw(101)) for _ in range(n)]
    distance = [[round(((a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2) ** 0.5) for b in points] for a in points]
    low, high = capacity // 4, capacity - 2
    customers = [
        {"id": i, "delivery_demand": low + draw(high - low), "pickup_demand": low + draw(high - low)}
        for i in range(1, n + 1)
    ]
    return {"num_customers": n, "vehicle_capacity": capacity, "customers": customers, "distance_matrix": distance}


@unittest.skipIf(vrpddp._native_price is None, "native extension not built")
class ExactPricing(unittest.TestCase):
    def test_pricing_certifies_a_small_instance(self):
        try:
            import highspy  # noqa: F401
        except ImportError:
            self.skipTest("highspy is not installed")
        instance = grid_instance(12, 60, 7)
        stats = {}
        result = vrpddp.solve(instance, time_limit=8.0, workers=2, seed=3, master=True, pricing=True, stats=stats)
        cost = vrpddp.validate_solution(instance, result)
        self.assertEqual(stats["pricing_status"], "converged")
        self.assertEqual(stats["master_status"], "optimal")
        self.assertLessEqual(stats["lower_bound"], cost)
        self.assertEqual(stats["cost"], cost)
        plain = vrpddp.solve(instance, time_limit=3.0, workers=2, seed=3, master=True)
        self.assertLessEqual(cost, plain["objective_value"])

    def test_certified_optimum_matches_exhaustive_partition(self):
        try:
            import highspy  # noqa: F401
        except ImportError:
            self.skipTest("highspy is not installed")
        for seed in (2, 9):
            instance = grid_instance(6, 30, seed)
            data = vrpddp._instance(instance)
            services = 2 * data.n
            # The cheapest ordering of every feasible service set, by extension.
            best = {}
            def extend(route):
                for node in range(1, services + 1):
                    if node in route:
                        continue
                    route.append(node)
                    try:
                        cost = vrpddp._route_cost(data, route)
                    except ValueError:
                        cost = None
                    if cost is not None:
                        mask = sum(1 << (v - 1) for v in route)
                        best[mask] = min(best.get(mask, cost), cost)
                        extend(route)
                    route.pop()
            extend([])
            full = (1 << services) - 1
            optimum = [0] + [None] * full
            for mask in range(1, full + 1):
                low = mask & -mask
                sub, value = mask, None
                while sub:
                    if sub & low and sub in best and optimum[mask ^ sub] is not None:
                        candidate = best[sub] + optimum[mask ^ sub]
                        value = candidate if value is None else min(value, candidate)
                    sub = (sub - 1) & mask
                optimum[mask] = value
            stats = {}
            result = vrpddp.solve(instance, time_limit=4.0, workers=1, seed=seed, master=True, pricing=True, stats=stats)
            self.assertEqual(result["objective_value"], optimum[full])
            self.assertEqual(stats["master_status"], "optimal")
            self.assertLessEqual(stats["lower_bound"], optimum[full])

    def test_native_pricing_returns_only_negative_routes(self):
        instance = grid_instance(8, 40, 11)
        data = vrpddp._instance(instance)
        prices = [2.0 * row[0] for row in data.distance[1:]] * 2
        routes, costs, reduced, relaxed, truncated, complete = vrpddp._native_price(
            data.capacity, data.delivery, data.pickup, data.distance, prices, threshold=0.0, limit=50,
        )
        self.assertTrue(complete)
        self.assertTrue(routes)
        self.assertLessEqual(relaxed, reduced[0])
        self.assertEqual(reduced, sorted(reduced))
        for route, cost, value in zip(routes, costs, reduced):
            self.assertEqual(vrpddp._route_cost(data, route), cost)
            self.assertAlmostEqual(cost - sum(prices[node - 1] for node in route), value)
            self.assertLess(value, 0.0)
        few = vrpddp._native_price(
            data.capacity, data.delivery, data.pickup, data.distance, prices, threshold=0.0, limit=3,
        )
        self.assertEqual(few[2], reduced[:3])
        self.assertEqual(few[4], len(routes) > 3)

    def test_pricing_declines_long_routes_and_needs_a_master(self):
        instance = grid_instance(10, 1000, 5)
        for customer in instance["customers"]:
            customer["delivery_demand"] = customer["pickup_demand"] = 10
        stats = {}
        result = vrpddp.solve(instance, time_limit=1.0, master=True, pricing=True, stats=stats)
        self.assertEqual(stats["pricing_status"], "unsupported")
        self.assertEqual(vrpddp.validate_solution(instance, result), result["objective_value"])
        with self.assertRaises(ValueError):
            vrpddp.solve(instance, time_limit=1.0, pricing=True)
        with self.assertRaises(ValueError):
            vrpddp.solve(instance, time_limit=None, iterations=5, master=True, pricing=True)


if __name__ == "__main__":
    unittest.main()
