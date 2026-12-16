"""Checked cooperative search and restricted route repair."""

import itertools
import random
import time
import unittest
from unittest.mock import patch

from vrp_craft import vrpddp
from vrp_craft import vrpddp_coop as coop
from vrp_craft.route_pool import RoutePool


def fixture(n=8):
    return {
        "num_customers": n,
        "vehicle_capacity": 2,
        "customers": [{"id": i, "delivery_demand": 1, "pickup_demand": 1} for i in range(1, n + 1)],
        "distance_matrix": [
            [0 if i == j else 10 if not i or not j else 1 + abs(i - j) for j in range(n + 1)]
            for i in range(n + 1)
        ],
    }


class Cooperative(unittest.TestCase):
    def test_zero_budget_uses_checked_warm_start(self):
        instance = fixture()
        warm = vrpddp.encode_routes(instance, [(1, 2), (3, 4), (5, 6), (7, 8)], joint=True)
        stats = {}
        result = vrpddp.solve_cooperative(instance, time_limit=0, warm_start=warm, stats=stats)
        self.assertEqual(result, warm)
        self.assertEqual(stats["profile"], "standard")
        self.assertEqual(stats["epochs"], 0)
        self.assertEqual(stats["cost"], warm["objective_value"])
        with self.assertRaises(ValueError):
            vrpddp.solve_cooperative(
                instance,
                time_limit=0,
                warm_start=dict(warm, objective_value=0),
            )
        for options in (
            {"time_limit": None},
            {"workers": 3},
            {"pool_limit": 0},
            {"profile": "other"},
        ):
            with self.assertRaises(ValueError):
                vrpddp.solve_cooperative(instance, **options)

    @unittest.skipIf(vrpddp._native_traced is None, "requires native VRPDDP strategies")
    def test_native_handoff_and_pool_bound(self):
        instance = fixture()
        stats = {}
        answer = vrpddp.solve_cooperative(instance, time_limit=1.0, pool_limit=16, stats=stats)
        self.assertEqual(vrpddp.validate_solution(instance, answer), stats["cost"])
        self.assertLess(stats["cost"], stats["initial_cost"])
        self.assertLessEqual(stats["pool_size"], 16)
        self.assertGreater(stats["worker_calls"]["dual"], 0)
        self.assertGreater(stats["worker_calls"]["classic"], 0)
        dual = next(event for event in stats["events"] if event["phase"] == "dual")
        classic = next(event for event in stats["events"] if event["phase"] == "classic")
        self.assertIn(dual["handoff"], {"elite", "safety"})
        if dual["handoff"] == "elite":
            self.assertGreater(stats["native_warm_starts"], 0)
        self.assertEqual(classic["handoff"], "classic")
        self.assertEqual(classic["warm_source"], "dual")
        self.assertEqual(classic["warm_cost"], dual["cost"])
        self.assertLessEqual(stats["elapsed_seconds"], 1.35)

    @unittest.skipIf(vrpddp._native_solve is None, "requires native VRPDDP")
    def test_one_worker_keeps_classic_handoff(self):
        stats = {}
        instance = fixture(4)
        answer = vrpddp.solve_cooperative(instance, time_limit=0.2, workers=1, stats=stats)
        self.assertEqual(vrpddp.validate_solution(instance, answer), stats["cost"])
        self.assertGreater(stats["worker_calls"]["classic"], 0)
        self.assertEqual(stats["worker_calls"]["dual"], 0)

    @unittest.skipIf(vrpddp._native_traced is None, "requires native VRPDDP strategies")
    def test_search_uses_both_workers_and_disables_recombination(self):
        instance = fixture()
        stats = {}
        with (
            patch.object(RoutePool, "optimize") as master,
            patch.object(coop, "_generate") as pricing,
            patch.object(coop, "_repair") as repair,
        ):
            answer = vrpddp.solve_cooperative(
                instance, time_limit=0.4, profile="search", stats=stats
            )
        master.assert_not_called()
        pricing.assert_not_called()
        repair.assert_not_called()
        self.assertEqual(vrpddp.validate_solution(instance, answer), stats["cost"])
        self.assertEqual(stats["master_status"], "disabled")
        self.assertEqual(stats["pricing_status"], "disabled")
        self.assertEqual(stats["master_calls"], 0)
        self.assertEqual(stats["repairs"]["calls"], 0)
        for worker in ("dual", "classic"):
            self.assertGreater(stats["worker_calls"][worker], 0)
            self.assertGreater(stats["worker_elapsed_seconds"][worker], 0)

    def test_repair_can_be_disabled_independently(self):
        data = fixture()
        with self.assertRaisesRegex(ValueError, "restricted_repair"):
            vrpddp.solve_cooperative(data, restricted_repair="no")
        info = {}
        with (
            patch.object(coop, "_stage_budgets", return_value=(0.18, 0, 0.18)),
            patch.object(RoutePool, "optimize", side_effect=lambda warm, **kw: warm) as master,
            patch.object(coop, "_repair") as repair,
        ):
            ans = vrpddp.solve_cooperative(
                data, time_limit=0.75, restricted_repair=False, stats=info
            )
        master.assert_called()
        repair.assert_not_called()
        self.assertFalse(info["restricted_repair"])
        self.assertEqual(vrpddp.validate_solution(data, ans), info["cost"])

    def test_adaptive_worker_share_respects_rate_and_exploration(self):
        neutral = {"dual": 0.0, "classic": 0.0}
        self.assertGreater(
            coop._adaptive_dual_share(neutral, True), coop._adaptive_dual_share(neutral, False)
        )
        for rates, bounds in (
            ({"dual": 0.1, "classic": 0.0}, (0.7, 0.8)),
            ({"dual": 0.0, "classic": 0.1}, (0.2, 0.3)),
        ):
            share = coop._adaptive_dual_share(rates, False)
            self.assertLess(bounds[0], share)
            self.assertLess(share, bounds[1])

    def test_adaptive_master_backs_off_and_requires_fresh_columns(self):
        info = {
            "epochs": 4,
            "native_pool_admissions": 400,
            "generated_columns": 0,
            "master_improvements": 0,
            "repairs": {"calls": 0, "improvements": 0},
        }

        def budgets(light=False, rate=0.0, stall=0, last=None, cost=1000):
            return coop._adaptive_budgets(4, 100, 400, light, rate, stall, cost, info, last)

        master, pricing, repair = budgets()
        self.assertGreater(master, 0)
        self.assertGreater(pricing, 0)
        self.assertEqual(repair, 0)
        self.assertEqual(budgets(light=True), (0.0, 0.0, 0.0))
        self.assertEqual(budgets(rate=0.005), (0.0, 0.0, 0.0))
        self.assertEqual(budgets(last=(3, 250, 1000, 1)), (0.0, 0.0, 0.0))
        self.assertEqual(budgets(last=(2, 370, 1000, 1)), (0.0, 0.0, 0.0))
        self.assertEqual(budgets(last=(1, 250, 1000, 2)), (0.0, 0.0, 0.0))
        self.assertGreater(budgets(last=(1, 250, 1000, 2), cost=950)[0], 0)

    def test_invalid_partition_preserves_incumbent(self):
        instance = fixture(3)
        data = vrpddp._instance(instance)
        warm = vrpddp.encode_routes(instance, [(1,), (2,), (3,)], joint=True)
        self.assertIs(coop._candidate(data, [(0, (1, 4))], warm), warm)

    def test_repair_freezes_other_routes(self):
        instance = fixture(4)
        data = vrpddp._instance(instance)
        warm = vrpddp.encode_routes(instance, [(i,) for i in range(1, 5)], joint=True)
        pool = RoutePool()
        for a, b in itertools.combinations(range(1, 5), 2):
            route = (a, a + data.n, b, b + data.n)
            pool.add(vrpddp._route_cost(data, route), route)
        report = {}
        repaired = coop._repair(
            data, warm, pool, {}, random.Random(5), 3, time.monotonic() + 1.0, report
        )
        self.assertEqual(report["routes"], 3)
        self.assertEqual(len(repaired["routes"]), 3)
        self.assertTrue(set(map(tuple, warm["routes"])) & set(map(tuple, repaired["routes"])))
        self.assertLess(vrpddp.validate_solution(instance, repaired), warm["objective_value"])

    def test_dual_guided_insertion_checks_load_and_improves_reduced_cost(self):
        data = vrpddp._instance(fixture(5))
        duals = {node: 8 for node in range(1, 2 * data.n + 1)}
        columns = list(coop._reduced_cost_columns(data, duals, time.monotonic() + 1.0))
        self.assertTrue(columns)
        for cost, route in columns:
            self.assertEqual(cost, vrpddp._route_cost(data, route))
            self.assertLess(cost, sum(duals[node] for node in route))
