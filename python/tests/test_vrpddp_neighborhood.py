"""Larger restricted VRPDDP repair and its feasible fallback."""

import importlib.util
import json
import random
import time
import unittest
from unittest.mock import patch

from vrp_craft import vrpddp
from vrp_craft.route_pool import RoutePool
from vrp_craft.vrpddp_coop import _repair
from vrp_craft.vrpddp_neighborhood import repair_large


def _cycle(size, frozen=2):
    n = size + frozen
    distance = [[0 if i == j else 12 for j in range(n + 1)] for i in range(n + 1)]
    for i in range(1, size + 1):
        next_i = i % size + 1
        distance[i][next_i] = distance[next_i][i] = 1
    instance = {
        "num_customers": n,
        "vehicle_capacity": 1,
        "customers": [{"id": i, "delivery_demand": 1, "pickup_demand": 1} for i in range(1, n + 1)],
        "distance_matrix": distance,
    }
    data = vrpddp._instance(instance)
    routes = [(i, (i + 1) % size + 1 + n) for i in range(1, size + 1)]
    routes.extend((i, i + n) for i in range(size + 1, n + 1))
    warm = vrpddp._encode_solution(data, routes)
    pool = RoutePool()
    for i in range(1, size + 1):
        route = (i, i % size + 1 + n)
        pool.add(vrpddp._route_cost(data, route), route)
    return instance, data, warm, pool


class LargeRepair(unittest.TestCase):
    @unittest.skipUnless(importlib.util.find_spec("highspy"), "requires HiGHS")
    def test_exact_cycle_improves_only_with_the_entire_cluster(self):
        for size in (8, 24):
            with self.subTest(size=size):
                instance, data, warm, pool = _cycle(size)
                short = _repair(data, warm, pool, {}, random.Random(5), 6, time.monotonic() + 1, {})
                self.assertIs(short, warm)
                report = {}
                better = repair_large(
                    data, warm, pool, {}, random.Random(5), size, time.monotonic() + 2, report
                )
                self.assertEqual(report["status"], "optimal")
                self.assertEqual(report["routes"], size)
                self.assertEqual(report["services"], size * 2)
                self.assertEqual(report["columns"], size * 2)
                self.assertEqual(report["crossing_columns"], size)
                self.assertEqual(better["routes"][:2], warm["routes"][-2:])
                self.assertEqual(
                    vrpddp.validate_solution(instance, better), warm["objective_value"] - 11 * size
                )
                json.dumps(report, allow_nan=False)

    def test_unsupported_or_expired_call_keeps_the_incumbent(self):
        _, data, warm, pool = _cycle(7, frozen=0)
        report = {}
        repaired = repair_large(
            data, warm, pool, {}, random.Random(5), 8, time.monotonic() + 1, report
        )
        self.assertIs(repaired, warm)
        self.assertEqual(
            report,
            {"status": "skipped", "requested_routes": 8, "routes": 0, "reason": "too_few_routes"},
        )

        _, data, warm, pool = _cycle(8)
        report = {}
        repaired = repair_large(data, warm, pool, {}, random.Random(5), 8, time.monotonic(), report)
        self.assertIs(repaired, warm)
        self.assertEqual(report["status"], "time_limit")

    def test_limited_or_invalid_master_result_keeps_the_incumbent(self):
        _, data, warm, pool = _cycle(8)
        for status, invalid in (("time_limit", False), ("unavailable", False), ("optimal", True)):
            with self.subTest(status=status):
                report = {}

                def master(candidates, inside, *, status=status, invalid=invalid, **options):
                    self.assertEqual(len(candidates), 8)
                    self.assertEqual(len(inside), 8)
                    options["stats"]["status"] = status
                    return inside[:-1] if invalid else inside

                with patch("vrp_craft.vrpddp_neighborhood.optimize", side_effect=master):
                    repaired = repair_large(
                        data, warm, pool, {}, random.Random(5), 8, time.monotonic() + 1, report
                    )
                self.assertIs(repaired, warm)
                self.assertEqual(report["status"], "rejected" if invalid else status)

    def test_limited_master_can_return_a_checked_improvement(self):
        instance, data, warm, pool = _cycle(8)
        report = {}

        def master(candidates, inside, **options):
            options["stats"]["status"] = "time_limit"
            return candidates

        with patch("vrp_craft.vrpddp_neighborhood.optimize", side_effect=master):
            repaired = repair_large(
                data, warm, pool, {}, random.Random(5), 8, time.monotonic() + 1, report
            )
        self.assertLess(vrpddp.validate_solution(instance, repaired), warm["objective_value"])
        self.assertEqual(report["status"], "time_limit")
