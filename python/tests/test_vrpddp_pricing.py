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

    def test_unresolved_pricing_cannot_certify_the_bound(self):
        import io
        from unittest.mock import patch

        try:
            import highspy  # noqa: F401
            from vrp_craft import _native
        except ImportError:
            self.skipTest("requires HiGHS and the native extension")
        request = dict(
            capacity=1, delivery=[1], pickup=[1], distance=[[0, 1], [1, 0]],
            columns=[[2, [1, 2]]], start=[[1, 2]], workers=1,
        )
        for response in (
            ([[1, 2]], [2], [-0.1], -0.1, False, True),
            ([], [], [], 0.0, True, True),
            ([], [], [], 0.0, False, False),
        ):
            with patch("sys.stdin", io.StringIO(json.dumps(request))), patch.object(
                _native, "price_vrpddp", return_value=response
            ):
                result = vrpddp._pricing_worker(time.monotonic() + 3)
            self.assertIsNone(result["stats"]["lower_bound"])
            self.assertNotEqual(result["status"], "optimal")
            self.assertEqual(result["routes"], [[1, 2]])


class ExactPricingCertificate(unittest.TestCase):
    def setUp(self):
        import io
        from unittest.mock import patch

        try:
            import highspy
            from vrp_craft import _native
        except ImportError:
            self.skipTest("requires HiGHS and the native extension")
        self.io = io
        self.patch = patch
        self.highspy = highspy
        self.native = _native

    def run_worker(self, n=2, start=None):
        distance = [[0, 50, 50, 50], [50, 0, 10, 1], [50, 10, 0, 10], [50, 1, 10, 0]]
        distance = [row[: n + 1] for row in distance[: n + 1]]
        routes = [[j, j + n] for j in range(1, n + 1)] if start is None else start
        instance = vrpddp._Instance(n, 2, [1] * n, [1] * n, distance)
        request = dict(
            capacity=2, delivery=instance.delivery, pickup=instance.pickup, distance=distance,
            columns=[[vrpddp._route_cost(instance, route), route] for route in routes],
            start=routes, workers=1,
        )
        with self.patch("sys.stdin", self.io.StringIO(json.dumps(request))):
            result = vrpddp._pricing_worker(time.monotonic() + 5)
        cost = vrpddp._encode_solution(instance, result["routes"])["objective_value"]
        return result, cost

    def test_integral_lp_skips_mip_and_preserves_the_incumbent_on_a_tie(self):
        with self.patch.object(self.highspy.Highs, "changeColsIntegrality", side_effect=AssertionError("unexpected MIP")):
            result, cost = self.run_worker()
            self.assertEqual((result["status"], cost, result["stats"]["lower_bound"]), ("optimal", 110, 110))
            start = [[2, 4, 1, 3]]
            result, cost = self.run_worker(start=start)
            self.assertEqual((result["status"], cost, result["routes"]), ("optimal", 110, start))

    def test_fractional_lp_retains_an_integer_proof(self):
        result, cost = self.run_worker(n=3)
        self.assertEqual((result["status"], cost, result["stats"]["lower_bound"]), ("optimal", 201, 161))
        self.assertGreater(result["stats"]["master_active_columns"], 0)

    def test_stale_or_missing_duals_cannot_certify(self):
        actual_solution = self.highspy.Highs.getSolution
        for row_dual in ([], [50.0] * 4):
            def stale(solver):
                solution = actual_solution(solver)
                if not solver.getLp().integrality_:
                    solution.row_dual = row_dual
                return solution

            with self.patch.object(self.highspy.Highs, "getSolution", stale), self.patch.object(
                self.native, "price_vrpddp", return_value=([], [], [], 0.0, False, True)
            ), self.patch.object(self.highspy.Highs, "getInfo") as info:
                info.return_value.objective_function_value = 1000.0
                result, cost = self.run_worker()
            self.assertIsNone(result["stats"]["lower_bound"])
            self.assertNotEqual(result["status"], "optimal")
            self.assertEqual(cost, 200)

    def test_checked_time_limited_incumbent_closes_global_gap(self):
        actual_price = self.native.price_vrpddp
        actual_solution = self.highspy.Highs.getSolution
        actual_status = self.highspy.Highs.getModelStatus

        def restricted(*args, **kwargs):
            result = actual_price(*args, **kwargs)
            if kwargs["threshold"] >= -vrpddp._PRICING_TOLERANCE / 2:
                return (*result[:4], True, result[5])
            return result

        def no_lp_values(solver):
            solution = actual_solution(solver)
            if not solver.getLp().integrality_:
                solution.value_valid = False
            return solution

        def interrupted(solver):
            if solver.getLp().integrality_:
                return self.highspy.HighsModelStatus.kTimeLimit
            return actual_status(solver)

        with self.patch.object(self.native, "price_vrpddp", restricted), self.patch.object(
            self.highspy.Highs, "getSolution", no_lp_values
        ), self.patch.object(self.highspy.Highs, "getModelStatus", interrupted):
            result, cost = self.run_worker()
        self.assertEqual((result["status"], cost, result["stats"]["lower_bound"]), ("optimal", 110, 110))
        self.assertGreater(result["stats"]["master_active_columns"], 0)

    def test_invalid_rounded_lp_cover_requires_integer_master(self):
        actual_solution = self.highspy.Highs.getSolution
        for corrupt in ("duplicate", "outside_tolerance"):
            def corrupted(solver):
                solution = actual_solution(solver)
                if not solver.getLp().integrality_:
                    solution.col_value = (
                        [1.0] * len(solution.col_value) if corrupt == "duplicate"
                        else [x + 5e-7 for x in solution.col_value]
                    )
                return solution

            with self.patch.object(self.highspy.Highs, "getSolution", corrupted):
                result, cost = self.run_worker()
            self.assertEqual((result["status"], cost, result["stats"]["lower_bound"]), ("optimal", 110, 110))
            self.assertGreater(result["stats"]["master_active_columns"], 0)

    def test_missing_or_inconsistent_mip_vector_cannot_certify_old_cover(self):
        actual_solution = self.highspy.Highs.getSolution
        for missing in (True, False):
            def corrupt(solver):
                solution = actual_solution(solver)
                if solver.getLp().integrality_:
                    if missing:
                        solution.value_valid = False
                    else:
                        solution.col_value = [1.0] * len(solution.col_value)
                return solution

            with self.patch.object(self.highspy.Highs, "getSolution", corrupt):
                result, cost = self.run_worker(n=3)
            self.assertEqual((result["status"], cost), ("feasible", 300))

    def test_checked_improvement_below_inconsistent_certificate_clears_bound(self):
        # Simulate a corrupted final dual/objective pair with a valid primal.
        actual_solution = self.highspy.Highs.getSolution
        actual_info = self.highspy.Highs.getInfo
        def inflated_dual(solver):
            solution = actual_solution(solver)
            if not solver.getLp().integrality_:
                solution.row_dual = [40.0] * 6
            return solution

        def inflated_objective(solver):
            info = actual_info(solver)
            if not solver.getLp().integrality_:
                info.objective_function_value = 240.0
            return info

        actual_price = self.native.price_vrpddp
        def inconsistent_pricing(*args, **kwargs):
            if kwargs["threshold"] < 0:
                return ([], [], [], 0.0, False, True)
            return actual_price(*args, **kwargs)

        with self.patch.object(self.highspy.Highs, "getSolution", inflated_dual), self.patch.object(
            self.highspy.Highs, "getInfo", inflated_objective
        ), self.patch.object(self.native, "price_vrpddp", inconsistent_pricing):
            result, cost = self.run_worker(n=3)
        self.assertEqual((result["status"], cost), ("feasible", 201))
        self.assertIsNone(result["stats"]["lower_bound"])

    def test_timeout_recovers_only_complete_checked_improvements(self):
        import subprocess

        d = vrpddp._Instance(2, 2, [1, 1], [1, 1], [[0, 50, 50], [50, 0, 10], [50, 10, 0]])
        incumbent = vrpddp._encode_solution(d, [[1, 3], [2, 4]])
        valid = b'{"checkpoint":[[1,3,2,4]]}\n'
        bad = b'{"checkpoint":[[1,3],[1,3]]}\n'
        for output, expected in [
            (valid + bad + b'{"check', 110), (bad, None), (None, None),
            (valid[:-1], None), (valid.decode(), 110),
        ]:
            stats = {}
            exc = subprocess.TimeoutExpired("worker", 1, output=output)
            with self.patch.object(subprocess, "run", side_effect=exc):
                result, status = vrpddp._generate(d, incumbent, [], time.monotonic() + 30, 1, stats)
            self.assertEqual(status, "time_limit")
            self.assertEqual(result and result["objective_value"], expected)
            self.assertNotIn("lower_bound", stats)

    def test_stale_integer_objective_keeps_the_valid_improvement(self):
        actual = self.highspy.Highs.getInfo

        def stale(solver):
            info = actual(solver)
            if solver.getLp().integrality_:
                info.objective_function_value = 202
            return info

        with self.patch.object(self.highspy.Highs, "getInfo", stale):
            result, cost = self.run_worker(n=3)
        self.assertEqual((result["status"], cost), ("feasible", 201))

    def test_reused_stats_do_not_retain_an_old_proof_or_checkpoint(self):
        data = {
            "num_customers": 1, "vehicle_capacity": 2,
            "customers": [{"id": 1, "delivery_demand": 1, "pickup_demand": 1}],
            "distance_matrix": [[0, 50], [50, 0]],
        }
        stats = dict(pricing_checkpoint=True, lower_bound=999, lp_value=998.5, caller=1)
        vrpddp.solve(data, stats=stats, iterations=0, time_limit=None)
        self.assertEqual(stats["caller"], 1)
        for key in ("pricing_checkpoint", "lower_bound", "lp_value"):
            self.assertNotIn(key, stats)
