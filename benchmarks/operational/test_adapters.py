"""Tiny exact CVRP checks for the optional operational comparators."""

from itertools import combinations, permutations
from pathlib import Path
import random
from tempfile import TemporaryDirectory
from time import perf_counter_ns
import unittest

from adapters import CONFIGS, solve
from problem import Problem


def small_problem(matrix, demands, capacity, vehicles, exact):
    return Problem(tuple(range(len(demands))), matrix, demands, capacity, vehicles, exact)


def exhaustive(problem):
    """Enumerate all customer permutations and choices of route breakpoints."""
    customers = range(1, len(problem.ids))
    minimum = problem.vehicles if problem.exact else 1
    best = None
    for ordering in permutations(customers):
        for count in range(minimum, min(len(customers), problem.vehicles) + 1):
            for middle in combinations(range(1, len(customers)), count - 1):
                breaks = (0, *middle, len(customers))
                routes = [ordering[lo:hi] for lo, hi in zip(breaks, breaks[1:])]
                if any(sum(problem.demands[i] for i in route) > problem.capacity for route in routes):
                    continue
                cost = sum(problem.matrix[i][j] for route in routes for i, j in zip((0, *route), (*route, 0)))
                if best is None or cost < best:
                    best = cost
    return best


# A disconnected zero-demand two-cycle costs zero. Any depot-connected plan costs more.
ZERO_CYCLE = ((0, 9, 10, 2), (9, 0, 0, 9), (10, 0, 0, 9), (3, 9, 9, 0))
DIRECTED = ((0, 4, 10, 3), (2, 0, 1, 7), (6, 2, 0, 1), (9, 4, 1, 0))


class Comparators(unittest.TestCase):
    def run_solver(self, arm, problem, previous=None, config=None, archive=None, budget_ms=300):
        routes = []
        costs = []
        metadata = []

        def emitted(plan, *, bound=None, gap=None):
            cost = problem.check(plan)
            if costs:
                self.assertLess(cost, costs[-1])
            if bound is not None:
                self.assertLessEqual(bound, cost)
                self.assertGreaterEqual(gap, 0)
            routes.append(plan)
            costs.append(cost)
            return cost

        result = solve(arm, matrix=problem.matrix, demands=problem.demands,
                       capacity=problem.capacity, vehicles=problem.vehicles, exact=problem.exact,
                       previous=previous, seed=10001, deadline_ns=perf_counter_ns() + budget_ms * 1_000_000,
                       config=config, archive=archive, emit=emitted, observe=metadata.append)
        if result["status"] == "unavailable" and result["reason"] != "gurobi_license_size_limit":
            self.skipTest(f"{arm} unavailable ({result['reason']})")
        if result["status"] != "unavailable":
            self.assertEqual(result["objective"], costs[-1] if costs else None)
        return result, routes, metadata

    def test_gurobi_matches_exhaustive_oracle(self):
        randomizer = random.Random(37)
        cases = [
            small_problem(ZERO_CYCLE, (0, 0, 0, 4), 4, 2, False),
            small_problem(ZERO_CYCLE, (0, 0, 0, 4), 4, 2, True),
            small_problem(DIRECTED, (0, 4, 4, 4), 7, 2, False),
            small_problem(DIRECTED, (0, 4, 4, 4), 7, 2, True),
            small_problem(((0, 0), (0, 0)), (0, 0), 1, 1, True),
        ]
        for n in (4, 5, 6):
            for exact in (False, True):
                for fleet in (2, 3):
                    matrix = tuple(tuple(randomizer.randint(0, 24) if i != j else 0 for j in range(n))
                                   for i in range(n))
                    demands = (0, *(randomizer.randint(0, 5) for _ in range(n - 1)))
                    cases.append(small_problem(matrix, demands, 6, fleet, exact))
        for index, problem in enumerate(cases):
            with self.subTest(case=index):
                expected = exhaustive(problem)
                result, _, metadata = self.run_solver("gurobi", problem, budget_ms=2000)
                self.assertIn("model_vars", result)
                self.assertTrue(metadata)
                if expected is None:
                    self.assertEqual((result["status"], result["reason"]), ("infeasible", "infeasible"))
                else:
                    self.assertEqual((result["status"], result["reason"]), ("solved", "optimal"))
                    self.assertEqual((result["objective"], result["bound"], result["gap"]), (expected, expected, 0))

    def test_ortools_cold_and_warm_fleet_rules(self):
        for config in CONFIGS["ortools"]:
            for exact in (False, True):
                problem = small_problem(DIRECTED, (0, 0, 2, 0), 3, 2, exact)
                for previous in (None, [[1], [2, 3]]):
                    with self.subTest(config=config, exact=exact, previous=previous):
                        result, routes, _ = self.run_solver("ortools", problem, previous=previous, config=config)
                        self.assertEqual(result["status"], "solved")
                        self.assertEqual(result["objective"], exhaustive(problem))
                        self.assertEqual(len(routes[-1]), 2 if exact else 1)
                        if previous is not None:
                            self.assertEqual(routes[0], previous)
                            self.assertEqual(result["warm_start"], "loaded")

    def test_reject_incomplete_warm_start(self):
        problem = small_problem(DIRECTED, (0, 2, 0, 0), 3, 2, True)
        for arm in CONFIGS:
            with self.subTest(arm=arm):
                result, routes, _ = self.run_solver(arm, problem, previous=[[1]], budget_ms=1000)
                self.assertEqual(result["warm_start"], "rejected")
                self.assertEqual(result["status"], "solved")
                self.assertTrue(routes)

    def test_gurobi_warm_start_and_model_archive(self):
        problem = small_problem(DIRECTED, (0, 0, 2, 0), 3, 2, True)
        previous = [[1], [2, 3]]
        with TemporaryDirectory() as directory:
            path = Path(directory) / "example.lp"
            result, routes, _ = self.run_solver("gurobi", problem, previous, "feasibility", path,
                                                budget_ms=2000)
            self.assertEqual(result["warm_start"], "submitted")
            self.assertEqual(routes[0], previous)
            self.assertEqual(result["objective"], exhaustive(problem))
            self.assertIn("zero_order_transition", path.read_text())
            self.assertIn("MIPFocus", path.with_suffix(".prm").read_text())

    def test_restricted_gurobi_license_classification(self):
        n = 48
        matrix = tuple(tuple(int(i != j) for j in range(n)) for i in range(n))
        problem = small_problem(matrix, (0, *(1 for _ in range(n - 1))), n, 2, True)
        result, _, metadata = self.run_solver("gurobi", problem, budget_ms=1000)
        if result["reason"] != "gurobi_license_size_limit":
            self.skipTest("model did not hit a Gurobi size-limited license")
        self.assertEqual(result["status"], "unavailable")
        self.assertGreater(max(row.get("model_vars", 0) for row in metadata), 2000)
        self.assertGreater(max(row.get("model_constraints", 0) for row in metadata), 2000)

    def test_expired_clock_never_emits_incumbent(self):
        problem = small_problem(DIRECTED, (0, 0, 2, 0), 3, 2, True)
        for arm in CONFIGS:
            with self.subTest(arm=arm):
                result, routes, _ = self.run_solver(arm, problem, previous=[[1], [2, 3]], budget_ms=0)
                self.assertEqual(result["reason"], "deadline_before_model")
                self.assertFalse(routes)


if __name__ == "__main__":
    unittest.main()
