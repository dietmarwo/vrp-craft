"""Exercise the rich routing API through the installed Python package."""

import unittest
from dataclasses import replace

from vrp_craft import rich


class RichRouting(unittest.TestCase):
    def setUp(self):
        self.network = rich.Network(
            3,
            [
                rich.Edge(0, 1, 4, True),
                rich.Edge(1, 2, 4, True),
                rich.Edge(0, 1, 2, True),
                rich.Edge(0, 2, 1),
            ],
        )
        matrix = self.network.matrix
        self.problem = rich.Problem(
            matrix,
            matrix,
            [
                rich.Task(self.network.modes(1, 3, 2), 3, 3, 3, (0,)),
                rich.Task([rich.Mode(1, 1, 2, 1)], 2, 7, 7),
            ],
            [
                rich.Vehicle(0, 6, 5, 2, 0, 10),
                rich.Vehicle(0, 10, 20, 1, 0, 10),
            ],
            rich.Budgeted(1, [1, 1]),
        )
        self.plan = [[rich.Visit(0, 1), rich.Visit(1)], []]

    def test_combined_exact_solution_and_audit(self):
        outcome = rich.solve(self.problem, exact=True)
        self.assertIsInstance(outcome, rich.Outcome)
        self.assertEqual((outcome.status, outcome.stop), ("optimal", "complete"))
        self.assertEqual(outcome.plan, self.plan)
        self.assertEqual(outcome.cost, 21)
        self.assertEqual(
            rich.check(self.problem, self.plan),
            rich.Audit(
                21,
                [
                    rich.RouteInfo(21, 5, 6, 10, [rich.Stop(1, 3, 5), rich.Stop(5, 7, 8)]),
                    rich.RouteInfo(0, 0, 0, 0, []),
                ],
            ),
        )

    def test_graph_path_preserves_parallel_edge_identity(self):
        self.assertEqual(self.network.matrix, [[0, 2, 1], [2, 0, 3], [6, 4, 0]])
        self.assertEqual(
            self.network.modes(1, 3, 2), [rich.Mode(1, 2, 3, 2), rich.Mode(2, 1, 3, 2)]
        )
        self.assertEqual(self.network.modes(3, 3, 2), [rich.Mode(0, 2, 3, 2)])
        self.assertEqual(self.network.path(2, 0), [(1, 2, 1), (2, 1, 0)])
        self.assertEqual(self.network.path(0, 0), [])

        directed = rich.Network(2, [rich.Edge(0, 1, 0)])
        self.assertEqual(directed.matrix, [[0, 0], [-1, 0]])
        self.assertEqual(directed.path(0, 1), [(0, 0, 1)])
        with self.assertRaises(ValueError):
            directed.path(1, 0)

    def test_expand_combined_plan(self):
        self.assertEqual(
            self.network.expand(self.problem, self.plan, [1, None]),
            [[(3, 0, 2, None), (1, 2, 1, 0), (None, 1, 1, 1), (2, 1, 0, None)], []],
        )
        for required in ([None, None], [2, None], [True, None], [1]):
            with self.subTest(required=required), self.assertRaises(ValueError):
                self.network.expand(self.problem, self.plan, required)

    def test_separate_cost_and_time_matrices(self):
        problem = rich.Problem(
            [[0, 20], [5, 0]],
            [[0, 2], [3, 0]],
            [rich.Task([rich.Mode(1, 1, 3, 2)], 1, 4, 4)],
            [rich.Vehicle(0, 1, 4, 3, 0, 9)],
        )
        outcome = rich.solve(problem, exact=True)
        self.assertEqual((outcome.status, outcome.cost), ("optimal", 88))
        audit = rich.check(problem, outcome.plan)
        self.assertEqual(audit.routes, [rich.RouteInfo(88, 1, 1, 9, [rich.Stop(2, 4, 6)])])

    def test_scenarios_preserve_correlations_and_enforce_nominal(self):
        zero = [[0]]
        problem = rich.Problem(
            zero,
            zero,
            [rich.Task([rich.Mode(0, 0, 0, 0)], 1, 0, 0) for _ in range(2)],
            [rich.Vehicle(0, 4, 1, 1, 0, 0) for _ in range(2)],
            rich.Scenarios([[3, 1], [1, 3]]),
        )
        outcome = rich.solve(problem, exact=True)
        self.assertEqual((outcome.status, outcome.cost), ("optimal", 1))
        audit = rich.check(problem, outcome.plan)
        used = [route for route in audit.routes if route.stops]
        self.assertEqual([(route.nominal, route.load) for route in used], [(2, 4)])

        split = replace(problem, uncertainty=rich.Scenarios([[4, 1], [1, 4]]))
        outcome = rich.solve(split, exact=True)
        self.assertEqual((outcome.status, outcome.cost), ("optimal", 2))

        tasks = [replace(problem.tasks[0], demand=5), problem.tasks[1]]
        impossible = replace(problem, tasks=tasks)
        outcome = rich.solve(impossible, exact=True)
        self.assertEqual((outcome.status, outcome.stop), ("infeasible", "complete"))
        self.assertIsNone(outcome.plan)
        self.assertIsNone(outcome.cost)

    def test_fixed_work_and_zero_budget_warm_start(self):
        first = rich.solve(self.problem, seed=59, max_work=600)
        second = rich.solve(self.problem, seed=59, max_work=600)
        self.assertEqual(first, second)
        self.assertLessEqual(first.work, 600)
        self.assertEqual(first.status, "feasible")
        self.assertEqual(rich.check(self.problem, first.plan).cost, first.cost)

        warm = rich.solve(self.problem, max_work=0, warm=self.plan)
        self.assertEqual((warm.plan, warm.cost, warm.work), (self.plan, 21, 0))
        self.assertEqual((warm.status, warm.stop), ("feasible", "work_limit"))
        cold = rich.solve(self.problem, max_work=0)
        self.assertEqual((cold.status, cold.stop, cold.work), ("no_incumbent", "work_limit", 0))
        self.assertIsNone(cold.plan)
        elapsed = rich.solve(self.problem, time_limit=0.0, warm=self.plan)
        self.assertEqual((elapsed.plan, elapsed.stop, elapsed.work), (self.plan, "time_limit", 0))

    def test_until_limit_spends_the_work_budget(self):
        size = 16
        matrix = [
            [0 if a == b else 1 + (7 * a + 11 * b) % 23 for b in range(size)] for a in range(size)
        ]
        tasks = [rich.Task([rich.Mode(v, v, 0, 1)], 1 + v % 3, 0, 500) for v in range(1, size)]
        vehicles = [rich.Vehicle(0, 9, 5, 1, 0, 600) for _ in range(4)]
        problem = rich.Problem(matrix, matrix, tasks, vehicles)
        scheduled = rich.solve(problem, seed=59, max_work=300_000)
        full = rich.solve(problem, seed=59, max_work=300_000, until_limit=True)
        self.assertEqual(scheduled.stop, "search_exhausted")
        self.assertLess(scheduled.work, 300_000)
        self.assertEqual((full.status, full.stop, full.work), ("feasible", "work_limit", 300_000))
        self.assertLessEqual(full.cost, scheduled.cost)
        self.assertEqual(rich.check(problem, full.plan).cost, full.cost)
        self.assertEqual(full, rich.solve(problem, seed=59, max_work=300_000, until_limit=True))
        timed = rich.solve(problem, max_work=1 << 63, time_limit=0.02, until_limit=True)
        self.assertEqual((timed.status, timed.stop), ("feasible", "time_limit"))

        # Within the exact size guard, leftover work goes to route enumeration.
        small = rich.solve(self.problem, seed=59, max_work=5_000, until_limit=True)
        self.assertEqual((small.status, small.cost), ("feasible", 21))

    def test_rejects_invalid_plans_and_warm_starts(self):
        for plan in (
            [],
            [self.plan[0]],
            [[rich.Visit(0), rich.Visit(1)], []],
            [[rich.Visit(0, 2), rich.Visit(1)], []],
            [[rich.Visit(0, 1)], [rich.Visit(0, 1), rich.Visit(1)]],
            [[], [rich.Visit(0, 1), rich.Visit(1)]],
            [[rich.Visit(0, 1), rich.Visit(True)], []],
            [[rich.Visit(0, True), rich.Visit(1)], []],
        ):
            with self.subTest(plan=plan):
                with self.assertRaises(ValueError):
                    rich.check(self.problem, plan)
                with self.assertRaises(ValueError):
                    rich.solve(self.problem, max_work=0, warm=plan)

    def test_rejects_invalid_models(self):
        for problem in (
            replace(self.problem, time=[[0]]),
            replace(self.problem, cost=[[0, True, 1], [2, 0, 3], [6, 4, 0]]),
            replace(self.problem, cost=[[0, 2.0, 1], [2, 0, 3], [6, 4, 0]]),
            replace(self.problem, cost=[[0, 1 << 63, 1], [2, 0, 3], [6, 4, 0]]),
            replace(self.problem, tasks=[replace(self.problem.tasks[0], eligible=(0, 0))]),
            replace(self.problem, uncertainty=rich.Budgeted(True, [1, 1])),
            replace(self.problem, uncertainty=rich.Budgeted(1, [1])),
            replace(self.problem, uncertainty=rich.Scenarios([[True, 2]])),
            replace(self.problem, uncertainty=rich.Scenarios([[1]])),
        ):
            with self.subTest(problem=problem):
                with self.assertRaises(ValueError):
                    rich.solve(problem)

    def test_rejects_invalid_options_and_graph_values(self):
        for options in (
            {"seed": True},
            {"max_work": True},
            {"max_work": -1},
            {"max_work": 1 << 64},
            {"exact": 1},
            {"until_limit": 1},
            {"until_limit": None},
            {"time_limit": True},
            {"time_limit": -1},
            {"time_limit": float("nan")},
            {"time_limit": float("inf")},
        ):
            with self.subTest(options=options), self.assertRaises(ValueError):
                rich.solve(self.problem, **options)

        with self.assertRaises(ValueError):
            rich.Network(True, [])
        with self.assertRaises(ValueError):
            rich.Network(3, [rich.Edge(0, 2, True)])
        with self.assertRaises(ValueError):
            self.network.path(True, 0)
        with self.assertRaises(ValueError):
            self.network.modes(0, 1, True)


if __name__ == "__main__":
    unittest.main()
