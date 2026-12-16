"""Public API regression tests with original small passenger examples."""

import copy
import unittest
from unittest.mock import patch

from vrp_craft import darp


def instance(n=2):
    def node(i):
        return {
            "node_id": i,
            "x": float(i if i <= 2 * n else 0),
            "y": 0.0,
            "service_duration": 1 if 0 < i <= 2 * n else 0,
            "earliest_time": 0,
            "latest_time": 100,
            "load": 0 if i in (0, 2 * n + 1) else (1 if i <= n else -1),
        }

    return {
        "num_users": n,
        "num_vehicles": 2,
        "vehicle_capacity": 2,
        "maximum_ride_time": 50,
        "maximum_route_duration": 90,
        "nodes": [node(i) for i in range(2 * n + 2)],
    }


class DarpTests(unittest.TestCase):
    def test_wait_before_pickup(self):
        data = instance(1)
        data["nodes"][2]["earliest_time"] = 40
        data.update(maximum_route_duration=10, maximum_ride_time=3)
        routes = {"0": [0, 1, 2, 3], "1": [0, 3]}
        answer = darp.evaluate(data, routes)
        self.assertEqual(darp.validate_solution(data, answer), 4)
        self.assertGreaterEqual(answer["service_times"]["1"], 36)
        self.assertGreaterEqual(answer["service_times"]["depot_start_0"], 32)
        self.assertLessEqual(answer["ride_times"]["1"], 3)
        self.assertEqual(answer, darp.solve(data, warm_start=answer, time_limit=0))
        self.assertEqual(answer, darp.solve(data, warm_start=routes, time_limit=0))

    def test_reject_corruption(self):
        data = instance()
        answer = darp.evaluate(data, {"0": [0, 1, 2, 3, 4, 5], "1": [0, 5]})
        for section, key, val in [
            ("routes", "0", [0, 2, 3, 1, 4, 5]),
            ("routes", "1", [0, 2, 4, 5]),
            ("ride_times", "1", -1),
            ("service_times", "2", float("nan")),
            ("service_times", "depot_end_0", 0),
            ("service_times", "1", 95.0),
        ]:
            with self.subTest(section=section, key=key):
                bad = copy.deepcopy(answer)
                bad[section][key] = val
                with self.assertRaises(ValueError):
                    darp.validate_solution(data, bad)
        with self.assertRaises(ValueError):
            darp.solve(data, warm_start=dict(answer, objective_value=0))
        with self.assertRaises(ValueError):
            darp.evaluate(data, {"0": [0, 1, 4, 5], "1": [0, 2, 3, 5]})
        data["vehicle_capacity"] = 1
        with self.assertRaises(ValueError):
            darp.validate_solution(data, answer)

    def test_order_and_budget(self):
        data = instance()
        args = {"seed": 71, "time_limit": None, "iterations": 30, "workers": 2}
        a = darp.solve(data, **args)
        self.assertIsNotNone(a)
        data["nodes"].reverse()
        self.assertEqual(a, darp.solve(data, **args))
        self.assertEqual(8, darp.validate_solution(data, a))
        for options in [
            {"workers": 3},
            {"seed": True},
            {"time_limit": -1},
            {"time_limit": 10**400},
            {"time_limit": 1e19},
            {"time_limit": None},
            {"iterations": -1},
            {"pool_size": -1},
        ]:
            with self.assertRaises(ValueError):
                darp.solve(data, **options)
        self.assertIsNone(darp.solve(data, time_limit=0))
        data["nodes"][1]["load"] = 0
        with self.assertRaises(ValueError):
            darp.solve(data, time_limit=0)

    def test_construction_selection(self):
        data = instance(4)
        with self.assertRaisesRegex(ValueError, "construction"):
            darp.solve(data, construction="unrecognized")
        for workers in (1, 2):
            args = {"time_limit": None, "iterations": 15, "workers": workers}
            standard = darp.solve(data, **args)
            self.assertEqual(standard, darp.solve(data, construction="insertion", **args))
            stats = {}
            ans = darp.solve(data, construction="fragments", stats=stats, **args)
            self.assertEqual(ans, darp.solve(data, construction="fragments", **args))
            self.assertEqual(darp.validate_solution(data, ans), ans["objective_value"])
            self.assertEqual(stats["construction"], "fragments")
            self.assertTrue(all("fragment_links" in row for row in stats["worker_stats"]))
            self.assertEqual(
                ans, darp.solve(data, construction="fragments", time_limit=0, warm_start=ans)
            )
            self.assertIsNone(darp.solve(data, time_limit=0, construction="fragments"))
            bad = copy.deepcopy(ans)
            bad["service_times"]["1"] += 200
            with self.assertRaises(ValueError):
                darp.solve(data, construction="fragments", warm_start=bad)

    def test_portfolio_workers_and_warm_bypass(self):
        data = instance(8)
        with self.assertRaisesRegex(ValueError, "two workers"):
            darp.solve(data, workers=1, construction="portfolio")
        opts = {"workers": 2, "time_limit": None, "iterations": 6, "construction": "portfolio"}
        stats = {}
        ans = darp.solve(data, stats=stats, **opts)
        self.assertIsNotNone(ans)
        darp.validate_solution(data, ans)
        first, second = stats["worker_stats"]
        self.assertGreater(first["fragment_attempts"], 0)
        self.assertEqual(second["fragment_attempts"], 0)
        data["nodes"].reverse()
        self.assertEqual(ans, darp.solve(data, **opts))
        warm = darp.solve(data, warm_start=ans, stats=stats, **opts)
        self.assertLessEqual(darp.validate_solution(data, warm), ans["objective_value"] + 1e-7)
        self.assertFalse(any(row["fragment_attempts"] for row in stats["worker_stats"]))

    def test_no_incumbent(self):
        data = instance(1)
        data["maximum_ride_time"] = 0.1
        self.assertIsNone(darp.solve(data, iterations=15, time_limit=0.1))

    def test_zero_requests(self):
        data = instance(0)
        ans = darp.solve(data, time_limit=0)
        self.assertEqual(0, darp.validate_solution(data, ans))
        self.assertEqual({"0": [0, 1], "1": [0, 1]}, ans["routes"])

    def test_master_rejection_and_preservation(self):
        data = instance()
        warm = darp.evaluate(data, {"0": [0, 1, 2, 3, 4, 5], "1": [0, 5]})

        def invalid(pool, incumbent, *, stats, **kw):
            stats.update(status="feasible")
            return [(0, (1, 2))]

        stats = {}
        with patch.object(darp.RoutePool, "optimize", invalid):
            result = darp.solve(
                data, iterations=1, time_limit=1, warm_start=warm, master=True, stats=stats
            )
        self.assertEqual(stats["master_status"], "rejected")
        self.assertEqual(darp.validate_solution(data, result), 8)


if __name__ == "__main__":
    unittest.main()
