"""Exercise the shared route pool with exact-coverage and fleet constraints."""

import importlib.util
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from vrp_craft import route_pool


class RoutePoolTests(unittest.TestCase):
    def test_deduplicates_by_service_set_and_preserves_order(self):
        pool = route_pool.RoutePool(max_columns=2)
        pool.extend([(10, (2, 1)), (8, (1, 2)), (6, (1, 2)), (9, (3,)), (1, (4,))])
        self.assertEqual(len(pool), 2)
        self.assertEqual(set(pool), {(6, (1, 2)), (1, (4,))})
        self.assertFalse(pool.add(7, (2, 1)))
        self.assertTrue(pool.add(5, (2, 1)))
        self.assertEqual(set(pool), {(5, (2, 1)), (1, (4,))})
        self.assertTrue(pool.add(1, (2,)))
        self.assertTrue(pool.add(0, (3,)))
        self.assertTrue(pool.add(-1, (4,)))
        self.assertEqual(set(pool), {(-1, (4,)), (0, (3,))})

    def test_tight_pool_retains_incumbent_columns_and_cheaper_reordering(self):
        incumbent = [(10, (8, 2)), (10, (11,))]
        routes = [(5, (2, 8)), (1, (50,)), (1, (2,))]
        self.assertEqual(
            route_pool.optimize(routes, incumbent, seconds=1, max_columns=1, use_highs=False),
            [(5, (2, 8)), (10, (11,))],
        )

    def test_zero_budget_does_not_consume_candidates(self):
        def candidates():
            raise AssertionError("zero-budget optimization must return immediately")
            yield

        incumbent = [(10, (1, 2, 3))]
        self.assertEqual(route_pool.optimize(candidates(), incumbent, seconds=0), incumbent)

    def test_rejects_duplicate_coverage_and_infeasible_incumbent_fleet(self):
        with self.assertRaisesRegex(ValueError, "distinct positive"):
            route_pool.RoutePool().add(10, [2, 2])
        with self.assertRaisesRegex(ValueError, "exactly once"):
            route_pool.optimize([], [(10, [1]), (2, [1, 2])], seconds=1)
        with self.assertRaisesRegex(ValueError, "exceeds max_routes"):
            route_pool.optimize([], [(10, [1])], seconds=1, max_routes=0)

    def test_python_neighborhood_repartitions_three_routes(self):
        incumbent = [(12, (node, node + 7)) for node in range(1, 8)]
        candidates = [(3, (1, 9)), (5, (2, 10)), (4, (3, 8)), (1, (1, 3, 10))]
        stats = {}
        selected = route_pool.optimize(
            candidates,
            incumbent,
            seconds=1,
            use_highs=False,
            stats=stats,
        )
        self.assertEqual(sum(cost for cost, _ in selected), 60)
        services = sorted(node for _, stops in selected for node in stops)
        self.assertEqual(services, list(range(1, 15)))
        self.assertEqual(stats["neighborhood_improvements"], 1)

    def test_fleet_cap_in_python_neighborhood(self):
        incumbent = [(10, (1, 2)), (5, (3,))]
        routes = [(3, (1,)), (2, (2,)), (1, (3,)), (6, (2, 3))]
        result = route_pool.optimize(routes, incumbent, seconds=1, max_routes=2, use_highs=False)
        self.assertEqual(set(result), {(3, (1,)), (6, (2, 3))})
        unrestricted = route_pool.optimize(routes, incumbent, seconds=1, use_highs=False)
        self.assertEqual(set(unrestricted), {(3, (1,)), (2, (2,)), (1, (3,))})

    def test_repartition_fleet_bound_preserves_first_equal_cover(self):
        costs = [20, 20, 0, 1, 1, 1]
        masks = [0b00111, 0b11000, 0b00001, 0b10011, 0b01100, 0b10011]
        warm = [0, 1]
        self.assertEqual(
            route_pool._repartition(costs, masks, range(6), 0b11111, 2, warm, float("inf")),
            [3, 4],
        )

    def test_discards_invalid_worker_selection(self):
        incumbent = [(4, (1, 2, 3))]
        candidates = [(0, (1, 2)), (0, (2, 3))]
        stats = {}
        invalid = {"status": "optimal", "selected": [1, 2]}
        with patch.object(route_pool, "_run_master", return_value=invalid):
            result = route_pool.optimize(candidates, incumbent, seconds=1, stats=stats)
        self.assertEqual(result, incumbent)
        self.assertEqual(stats["status"], "rejected")

    def test_worker_is_hard_bounded(self):
        incumbent = [(4, (1, 2, 3))]
        candidates = [(0, (1, 2)), (0, (2, 3))]
        stats = {}
        with tempfile.TemporaryDirectory() as directory:
            worker = Path(directory) / "worker.py"
            worker.write_text("import time\ntime.sleep(5)\n", encoding="utf-8")
            started = time.monotonic()
            with patch.object(route_pool, "__file__", str(worker)):
                result = route_pool.optimize(candidates, incumbent, seconds=0.2, stats=stats)
            elapsed = time.monotonic() - started
        self.assertEqual(result, incumbent)
        self.assertEqual(stats["status"], "time_limit")
        self.assertLess(elapsed, 0.8)

    def test_worker_timeout_preserves_completed_lp_snapshot(self):
        incumbent = [(4, (2, 4, 6))]
        candidates = [(0, (2, 4)), (0, (4, 6))]
        worker_source = (
            "import time\n"
            'print(\'{"status":"time_limit","lp_bound":2,"duals":[1,0,1]}\', flush=True)\n'
            'print(\'{"status":\', end="", flush=True)\n'
            "time.sleep(5)\n"
        )
        stats = {}
        with tempfile.TemporaryDirectory() as directory:
            worker = Path(directory) / "worker.py"
            worker.write_text(worker_source, encoding="utf-8")
            with patch.object(route_pool, "__file__", str(worker)):
                result = route_pool.optimize(candidates, incumbent, seconds=0.35, stats=stats)
        self.assertEqual(result, incumbent)
        self.assertEqual(stats["status"], "time_limit")
        self.assertEqual(stats["lp_bound"], 2)
        self.assertEqual(stats["duals"], {2: 1, 4: 0, 6: 1})


@unittest.skipUnless(importlib.util.find_spec("highspy"), "optional HiGHS is unavailable")
class HighsRoutePoolTests(unittest.TestCase):
    @staticmethod
    def no_neighborhoods(costs, masks, warm, max_routes, deadline, rng, stats):
        return warm

    def test_master_preserves_exact_sparse_coverage_and_returns_duals(self):
        incumbent = [(8, (19,)), (8, (3,)), (8, (9,))]
        candidates = [(4, (3, 9)), (5, (9, 19)), (6, (3, 19))]
        stats = {}
        with patch.object(route_pool, "_neighborhoods", self.no_neighborhoods):
            result = route_pool.optimize(
                candidates,
                incumbent,
                seconds=2,
                max_routes=3,
                stats=stats,
            )
        self.assertEqual(set(result), {(8, (19,)), (4, (3, 9))})
        self.assertEqual(set(stats["duals"]), {3, 9, 19})
        self.assertAlmostEqual(stats["lp_bound"], 7.5)
        self.assertIn("vehicle_dual", stats)
        self.assertEqual(stats["status"], "optimal")

    def test_restricted_master_keeps_incumbent_and_does_not_claim_optimality(self):
        incumbent = [(8, (1, 2)), (7, (3,))]
        candidates = [(2, (1,)), (2, (2, 3)), (100, (1, 3)), (100, (2,))]
        stats = {}
        with patch.object(route_pool, "_neighborhoods", self.no_neighborhoods):
            result = route_pool.optimize(
                candidates,
                incumbent,
                seconds=2,
                max_routes=2,
                max_ip_columns=3,
                stats=stats,
            )
        self.assertEqual(set(result), {(2, (1,)), (2, (2, 3))})
        self.assertEqual(stats["active_columns"], 4)
        self.assertEqual(stats["status"], "feasible")

    def test_master_enforces_binding_fleet_limit(self):
        incumbent = [(10, (1, 2)), (5, (3,))]
        candidates = [(3, (1,)), (2, (2,)), (1, (3,)), (6, (2, 3))]
        stats = {}
        with patch.object(route_pool, "_neighborhoods", self.no_neighborhoods):
            result = route_pool.optimize(
                candidates,
                incumbent,
                seconds=2,
                max_routes=2,
                stats=stats,
            )
        self.assertEqual(set(result), {(3, (1,)), (6, (2, 3))})
        self.assertAlmostEqual(stats["lp_bound"], 9)
        self.assertLess(stats["vehicle_dual"], 0)


if __name__ == "__main__":
    unittest.main()


def test_repartition_traces_winning_column_and_preserves_fallback():
    from vrp_craft.route_pool import _repartition

    costs = [10, 10, 3, 4, 3, 4]
    masks = [3, 12, 5, 10, 9, 6]
    warm = [0, 1]
    args = (costs, masks, range(6), 15)
    assert _repartition(*args, 2, warm, float("inf")) == [2, 3]
    assert _repartition(*args, 1, warm, float("inf")) == warm
    assert _repartition(*args, 2, warm, 0) == warm
