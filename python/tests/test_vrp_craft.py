"""Tests of the vrp_craft Python package.

Run from the repository root after installing the package:

    python -m unittest discover -s python/tests -p 'test_*.py'

The parity tests compare the package with the `ails-rust` command-line tool. They look
for it in `$VRP_CRAFT_CLI` and then in `target/release/ails-rust`, and are skipped if
neither exists.
"""

import array
import ast
import inspect
import os
import re
import subprocess
import tempfile
import threading
import time
import unittest
from pathlib import Path

import vrp_craft

ROOT = Path(__file__).resolve().parents[2]
E22 = ROOT / "vendor" / "ails-java" / "data" / "E-n22-k4.vrp"
X101 = ROOT / "benchmarks" / "public" / "data" / "X-n101-k25.vrp"
CLI = Path(os.environ.get("VRP_CRAFT_CLI", ROOT / "target" / "release" / "ails-rust"))
HAVE_DATA = E22.is_file() and X101.is_file()
HAVE_CLI = HAVE_DATA and CLI.is_file()

MATRIX = [[0, 3, 4], [3, 0, 5], [4, 5, 0]]
POINTS = [(50, 50), (17, 72), (97, 8), (32, 15), (63, 97), (57, 60), (83, 48), (26, 12), (62, 3)]
DEMANDS = [0, 5, 4, 8, 3, 1, 9, 7, 2]


def small(**options):
    return vrp_craft.Instance.from_coordinates(POINTS, DEMANDS, 20, **options)


def cli(*arguments):
    """Run the command-line tool and return (exit code, stdout, stderr)."""
    done = subprocess.run(
        [str(CLI), *map(str, arguments)], capture_output=True, text=True, check=False
    )
    return done.returncode, done.stdout, done.stderr


@unittest.skipUnless(HAVE_DATA, "repository data files are not available")
class QuickStart(unittest.TestCase):
    def test_readme_example(self):
        instance = vrp_craft.Instance.from_file(E22)
        result = vrp_craft.solve(instance, exact_routes=4, selector="en", seed=41, iterations=30)
        self.assertEqual(result.status, "feasible")
        self.assertTrue(result.feasible)
        self.assertEqual(result.cost, 375)
        self.assertEqual(result.vehicles, 4)
        report = vrp_craft.check(instance, result.routes, exact_routes=4, cost=result.cost)
        self.assertEqual((report.cost, report.vehicles), (375, 4))
        self.assertEqual(report.loads, result.loads)

    def test_instance_properties(self):
        instance = vrp_craft.Instance.from_file(E22)
        self.assertEqual(instance.name, "E-n22-k4")
        self.assertEqual((instance.size, instance.customers), (22, 21))
        self.assertEqual(instance.capacity, 6000)
        self.assertEqual(instance.ids, list(range(1, 23)))
        self.assertEqual(instance.depot, 1)
        self.assertEqual(instance.demands[0], 0)
        self.assertEqual(instance.demand(2), instance.demands[1])
        self.assertEqual(instance.min_routes, 4)
        self.assertTrue(instance.integer_costs)
        self.assertTrue(instance.symmetric)
        self.assertIsInstance(instance.distance(1, 2), int)
        self.assertEqual(instance.distance(1, 2), instance.distance(2, 1))
        self.assertIn("E-n22-k4", repr(instance))
        with self.assertRaises(ValueError):
            instance.distance(1, 99)
        same = vrp_craft.Instance.from_text(E22.read_text())
        self.assertEqual(same.demands, instance.demands)

    def test_unrounded_costs_are_floats(self):
        instance = vrp_craft.Instance.from_file(E22, rounded=False)
        self.assertFalse(instance.integer_costs)
        result = vrp_craft.solve(instance, max_routes=4, seed=2, iterations=40)
        self.assertIsInstance(result.cost, float)
        self.assertIsInstance(instance.distance(1, 2), float)
        vrp_craft.check(instance, result.routes, max_routes=4, cost=result.cost)


@unittest.skipUnless(HAVE_CLI, "the ails-rust command-line tool is not available")
class CommandLineParity(unittest.TestCase):
    """At equal seeds and iteration budgets, the package returns the tool's exact plan."""

    def same_plan(self, path, python_options, cli_options, rounded=True):
        instance = vrp_craft.Instance.from_file(path, rounded=rounded)
        result = vrp_craft.solve(instance, **python_options)
        code, stdout, _ = cli("solve", path, *cli_options, *([] if rounded else ["--unrounded"]))
        self.assertEqual(code, 0)
        self.assertEqual(result.to_text(), stdout)
        return result

    def test_flexible_fleet(self):
        self.same_plan(E22, {"seed": 3, "iterations": 200}, ["--seed", 3, "--iterations", 200])

    def test_default_budget(self):
        self.same_plan(E22, {"max_routes": 4}, ["--max-routes", 4])

    def test_fixed_fleets_and_selectors(self):
        for selector in vrp_craft.selectors():
            for fleet, flag in (("max_routes", "--max-routes"), ("exact_routes", "--exact-routes")):
                with self.subTest(selector=selector, fleet=fleet):
                    self.same_plan(
                        E22,
                        {fleet: 4, "selector": selector, "seed": 41, "iterations": 60},
                        [flag, 4, "--selector", selector, "--seed", 41, "--iterations", 60],
                    )

    def test_unrounded(self):
        self.same_plan(
            E22,
            {"exact_routes": 5, "selector": "pfd", "seed": 7, "iterations": 80},
            ["--exact-routes", 5, "--selector", "pfd", "--seed", 7, "--iterations", 80],
            rounded=False,
        )

    def test_selector_parameters(self):
        self.same_plan(
            E22,
            {
                "max_routes": 4,
                "selector": "ddd",
                "selector_params": {"shell_step": 4, "noise_weight": 0.25},
                "seed": 5,
                "iterations": 60,
            },
            ["--max-routes", 4, "--selector", "ddd", "--seed", 5, "--iterations", 60]
            + ["--selector-params", "shell_step=4,noise_weight=0.25"],
        )

    def test_larger_instance_and_restarts(self):
        self.same_plan(
            X101,
            {"max_routes": 26, "selector": "en", "seed": 5, "iterations": 20, "restarts": 3},
            ["--max-routes", 26, "--selector", "en", "--seed", 5, "--iterations", 20]
            + ["--restarts", 3],
        )

    def test_packing_fallback(self):
        instance = vrp_craft.Instance.from_file(X101)
        options = {"max_routes": 25, "selector": "en", "seed": 31001, "iterations": 0}
        flags = ["--max-routes", 25, "--selector", "en", "--seed", 31001, "--iterations", 0]
        default = vrp_craft.solve(instance, **options)
        disabled = vrp_craft.solve(instance, **options, packing_fallback=False)
        self.assertEqual((default.status, default.restarts), ("no_feasible_found", 8))
        self.assertEqual((disabled.status, disabled.restarts), (default.status, default.restarts))

        for threads in (1, 8):
            with self.subTest(threads=threads):
                events = []
                result = self.same_plan(
                    X101,
                    {
                        **options,
                        "packing_fallback": True,
                        "threads": threads,
                        "on_incumbent": events.append,
                    },
                    [*flags, "--packing-fallback", *(["--threads", 8] if threads == 8 else [])],
                )
                self.assertTrue(events)
                self.assertEqual(events[0].iteration, 0)
                vrp_craft.check(instance, result.routes, max_routes=25, cost=result.cost)
                if threads == 1:
                    self.assertEqual(result.restarts, 8)

    def test_warm_start(self):
        instance = vrp_craft.Instance.from_file(X101)
        first = vrp_craft.solve(instance, max_routes=26, selector="en", seed=5, iterations=20)
        with tempfile.TemporaryDirectory() as folder:
            previous = Path(folder) / "previous.routes"
            vrp_craft.write_routes(previous, first.routes, first.cost)
            for seed in (1, 2):
                result = self.same_plan(
                    X101,
                    {
                        "exact_routes": 26,
                        "selector": "ddd",
                        "seed": seed,
                        "iterations": 40,
                        "previous": first.routes,
                    },
                    ["--exact-routes", 26, "--selector", "ddd", "--seed", seed]
                    + ["--iterations", 40, "--previous", previous],
                )
                _, _, stderr = cli(
                    "solve", X101, "--exact-routes", 26, "--selector", "ddd", "--seed", seed,
                    "--iterations", 40, "--previous", previous,
                )  # fmt: skip
                self.assertIn(f"warm_start={result.warm_start}", stderr)
                self.assertIn(f"iterations={result.iterations} ", stderr)

    def test_eight_threads(self):
        cases = (
            (E22, {"max_routes": 4}, ["--max-routes", 4], 41, 30),
            (X101, {"exact_routes": 26}, ["--exact-routes", 26], 7, 10),
        )
        for path, fleet, flags, seed, iterations in cases:
            with self.subTest(path=path.name):
                result = self.same_plan(
                    path,
                    {**fleet, "threads": 8, "seed": seed, "iterations": iterations},
                    [*flags, "--threads", 8, "--seed", seed, "--iterations", iterations],
                )
                self.assertEqual((result.threads, result.selector), (8, "en"))

    def test_eight_thread_portfolio(self):
        self.same_plan(
            E22,
            {"max_routes": 4, "threads": 8, "strategy": "portfolio", "seed": 3, "iterations": 20},
            ["--max-routes", 4, "--threads", 8, "--strategy", "portfolio", "--seed", 3]
            + ["--iterations", 20],
        )

    def test_statuses_match_exit_codes(self):
        instance = vrp_craft.Instance.from_file(X101)
        tight = {"max_routes": 25, "selector": "en", "seed": 31001}
        result = vrp_craft.solve(instance, **tight, iterations=5)
        code, stdout, _ = cli(
            "solve", X101, "--max-routes", 25, "--selector", "en", "--seed", 31001,
            "--iterations", 5,
        )  # fmt: skip
        self.assertEqual((code, stdout), (3, ""))
        self.assertEqual(result.status, "no_feasible_found")
        self.assertEqual(result.restarts, 8)
        self.assertIsNone(result.routes)

        small_fleet = vrp_craft.solve(vrp_craft.Instance.from_file(E22), max_routes=3)
        code, _, stderr = cli("solve", E22, "--max-routes", 3)
        self.assertEqual(code, 4)
        self.assertEqual(small_fleet.status, "proven_infeasible")
        self.assertEqual(small_fleet.proof["kind"], "total_demand")
        self.assertIn(str(small_fleet.proof["fleet_capacity"]), stderr)

    def test_check_matches_the_tool(self):
        instance = vrp_craft.Instance.from_file(E22)
        result = vrp_craft.solve(instance, max_routes=4, seed=9, iterations=50)
        with tempfile.TemporaryDirectory() as folder:
            routes = Path(folder) / "plan.routes"
            vrp_craft.write_routes(routes, result.routes, result.cost)
            code, stdout, _ = cli("check", E22, routes, "--max-routes", 4)
            self.assertEqual(code, 0)
            self.assertEqual(
                stdout.strip(), f"verified cost={result.cost} vehicles={result.vehicles}"
            )
            self.assertEqual(vrp_craft.read_routes(routes), (result.routes, result.cost))


class Arrays(unittest.TestCase):
    def test_coordinates_and_matrix_agree(self):
        by_points = small()
        size = len(POINTS)
        matrix = [[by_points.distance(a, b) for b in range(size)] for a in range(size)]
        by_matrix = vrp_craft.Instance.from_matrix(matrix, DEMANDS, 20)
        options = {"max_routes": 3, "selector": "ddd", "seed": 4, "iterations": 300}
        left = vrp_craft.solve(by_points, **options)
        right = vrp_craft.solve(by_matrix, **options)
        self.assertEqual((left.cost, left.routes), (right.cost, right.routes))
        self.assertEqual(by_points.ids, list(range(size)))
        self.assertEqual(by_points.depot, 0)
        self.assertEqual(by_points.name, "")

    def test_solver_reaches_the_exact_optimum(self):
        instance = small()
        for fleet in ({"max_routes": 3}, {"exact_routes": 4}, {"max_routes": 8}):
            with self.subTest(fleet=fleet):
                cost, routes = vrp_craft.exact_optimum(instance, **fleet)
                self.assertEqual(vrp_craft.check(instance, routes, **fleet).cost, cost)
                result = vrp_craft.solve(instance, **fleet, seed=1, iterations=400)
                self.assertGreaterEqual(result.cost, cost)
                self.assertEqual(result.cost, cost)
        self.assertEqual(
            vrp_craft.exact_optimum(instance), vrp_craft.exact_optimum(instance, max_routes=8)
        )
        self.assertIsNone(vrp_craft.exact_optimum(instance, max_routes=1))

    def test_custom_ids(self):
        ids = [900 + 7 * node for node in range(len(POINTS))]
        plain, named = small(), small(ids=ids)
        options = {"max_routes": 3, "selector": "en", "seed": 2, "iterations": 100}
        left, right = vrp_craft.solve(plain, **options), vrp_craft.solve(named, **options)
        self.assertEqual(right.routes, [[ids[node] for node in route] for route in left.routes])
        self.assertEqual(right.cost, left.cost)
        self.assertEqual((named.ids, named.depot), (ids, 900))
        self.assertEqual(named.demand(ids[3]), DEMANDS[3])
        self.assertEqual(named.distance(ids[1], ids[2]), plain.distance(1, 2))
        vrp_craft.check(named, right.routes, max_routes=3, cost=right.cost)
        with self.assertRaises(vrp_craft.RouteError):
            vrp_craft.check(named, left.routes)

    def test_any_iterable_is_accepted(self):
        instance = vrp_craft.Instance.from_coordinates(
            (tuple(point) for point in POINTS), array.array("q", DEMANDS), 20, ids=range(10, 19)
        )
        self.assertEqual(instance.ids, list(range(10, 19)))
        matrix = tuple(tuple(row) for row in MATRIX)
        tiny = vrp_craft.Instance.from_matrix(matrix, (0, 4, 5), 10)
        report = vrp_craft.check(tiny, (route for route in [(1, 2)]))
        self.assertEqual(report.cost, 12)

    def test_degenerate_sizes(self):
        empty = vrp_craft.Instance.from_matrix([[0]], [0], 10)
        for options in ({"max_routes": 1}, {}, {"max_routes": 1, "threads": 8}):
            result = vrp_craft.solve(empty, **options, iterations=5)
            self.assertEqual((result.status, result.cost, result.vehicles), ("feasible", 0, 0))
        self.assertEqual(vrp_craft.exact_optimum(empty), (0, []))
        one = vrp_craft.Instance.from_matrix([[0, 7], [7, 0]], [0, 3], 10)
        for options in ({"max_routes": 1}, {}, {"exact_routes": 1, "threads": 8}):
            result = vrp_craft.solve(one, **options, iterations=5)
            self.assertEqual((result.cost, result.routes), (14, [[1]]))

    def test_invalid_instances(self):
        bad = (
            lambda: vrp_craft.Instance.from_matrix(MATRIX, [1, 4, 5], 10),
            lambda: vrp_craft.Instance.from_matrix(MATRIX, [0, -4, 5], 10),
            lambda: vrp_craft.Instance.from_matrix(MATRIX, [0, 4], 10),
            lambda: vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 5], 0),
            lambda: vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 5], 10, ids=[1, 1, 2]),
            lambda: vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 5], 10, ids=[1, 2]),
            lambda: vrp_craft.Instance.from_coordinates([(0, 0, 1), (1, 1, 1)], [0, 1], 10),
            lambda: vrp_craft.Instance.from_coordinates([(0, 0), (float("nan"), 1)], [0, 1], 10),
            lambda: vrp_craft.Instance.from_text("not an instance"),
        )
        for index, build in enumerate(bad):
            with self.subTest(case=index), self.assertRaises(vrp_craft.InstanceError):
                build()
        self.assertTrue(issubclass(vrp_craft.InstanceError, ValueError))
        with self.assertRaises(TypeError):
            vrp_craft.Instance.from_matrix(MATRIX, "045", 10)
        with self.assertRaises(TypeError):
            vrp_craft.Instance.from_matrix([[0, 3.5], [3, 0]], [0, 1], 10)
        with self.assertRaises(TypeError):
            vrp_craft.Instance.from_matrix(None, [0, 1], 10)
        with self.assertRaises(OverflowError):
            vrp_craft.Instance.from_matrix([[0, -3], [3, 0]], [0, 1], 10)
        with self.assertRaises(FileNotFoundError):
            vrp_craft.Instance.from_file("/nonexistent/instance.vrp")

    def test_directed_costs_can_be_checked_but_not_searched(self):
        directed = vrp_craft.Instance.from_matrix([[0, 3, 4], [9, 0, 5], [4, 5, 0]], [0, 4, 5], 10)
        self.assertFalse(directed.symmetric)
        self.assertEqual(vrp_craft.check(directed, [[1, 2]]).cost, 12)
        self.assertEqual(vrp_craft.check(directed, [[2, 1]]).cost, 18)
        with self.assertRaises(ValueError):
            vrp_craft.solve(directed, max_routes=2, iterations=5)


class Checking(unittest.TestCase):
    def setUp(self):
        self.instance = vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 5], 10, ids=[100, 11, 22])

    def test_valid_plans(self):
        report = vrp_craft.check(self.instance, [[11, 22], []], max_routes=2, cost=12)
        self.assertEqual((report.cost, report.loads, report.vehicles), (12, [9, 0], 1))
        self.assertEqual(vrp_craft.check(self.instance, [[11], [22]], exact_routes=2).cost, 14)
        self.assertIn("cost=12", repr(report))

    def test_violations_name_the_ids(self):
        cases = {
            "customer 22 is missing": ([[11]], {}),
            "customer 11 occurs more than once": ([[11, 11, 22]], {}),
            "node 100, which is the depot": ([[100, 11, 22]], {}),
            "unknown node ID 7": ([[11, 22, 7]], {}),
            "at most 1": ([[11], [22]], {"max_routes": 1}),
            "exactly 2": ([[11, 22]], {"exact_routes": 2}),
            "claimed cost 11 differs": ([[11, 22]], {"cost": 11}),
        }
        for message, (routes, options) in cases.items():
            with (
                self.subTest(message=message),
                self.assertRaisesRegex(vrp_craft.RouteError, message),
            ):
                vrp_craft.check(self.instance, routes, **options)
        heavy = vrp_craft.Instance.from_matrix(MATRIX, [0, 9, 9], 10)
        with self.assertRaisesRegex(vrp_craft.RouteError, "load 18 exceeds capacity 10"):
            vrp_craft.check(heavy, [[1, 2]])
        self.assertTrue(issubclass(vrp_craft.RouteError, ValueError))

    def test_argument_types(self):
        with self.assertRaises(TypeError):
            vrp_craft.check(self.instance, "11 22")
        with self.assertRaises(TypeError):
            vrp_craft.check(self.instance, [[11, 22]], cost=12.0)
        with self.assertRaises(TypeError):
            vrp_craft.check(self.instance, [[11, 22]], cost=True)
        with self.assertRaises(ValueError):
            vrp_craft.check(self.instance, [[11, 22]], max_routes=1, exact_routes=1)


class Statuses(unittest.TestCase):
    def proof(self, instance, **fleet):
        result = vrp_craft.solve(instance, **fleet)
        self.assertEqual(result.status, "proven_infeasible")
        self.assertFalse(result.feasible)
        self.assertEqual(
            (result.routes, result.cost, result.loads, result.vehicles), (None, None, None, 0)
        )
        with self.assertRaises(ValueError):
            result.to_text()
        parallel = vrp_craft.solve(instance, **fleet, threads=8)
        self.assertEqual((parallel.status, parallel.proof), (result.status, result.proof))
        self.assertEqual(parallel.termination, "proven_infeasible")
        return result.proof

    def test_infeasibility_proofs(self):
        instance = vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 5], 10)
        self.assertEqual(
            self.proof(instance, max_routes=0), {"kind": "no_vehicles", "customers": 2}
        )
        self.assertEqual(
            self.proof(instance, exact_routes=5),
            {"kind": "not_enough_customers", "customers": 2, "required_routes": 5},
        )
        heavy = vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 50], 10, ids=[9, 70, 80])
        self.assertEqual(
            self.proof(heavy, max_routes=3),
            {"kind": "customer_demand", "customer": 80, "demand": 50, "capacity": 10},
        )
        full = vrp_craft.Instance.from_matrix(MATRIX, [0, 9, 9], 10)
        self.assertEqual(
            self.proof(full, max_routes=1),
            {"kind": "total_demand", "demand": 18, "fleet_capacity": 10},
        )

    def test_flexible_fleet_without_a_start(self):
        heavy = vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 50], 10)
        result = vrp_craft.solve(heavy, iterations=5)
        self.assertEqual((result.status, result.routes), ("no_feasible_found", None))

    def test_result_fields(self):
        result = vrp_craft.solve(small(), max_routes=3, seed=6, iterations=50)
        self.assertEqual((result.seed, result.threads, result.selector), (6, 1, "baseline"))
        self.assertEqual((result.strategy, result.termination, result.winner), (None, None, None))
        self.assertIsNone(result.winning_start)
        self.assertIsNone(result.workers)
        self.assertEqual((result.warm_start, result.projection), ("none", None))
        self.assertEqual(result.iterations, 50)
        self.assertLessEqual(result.best_iteration, 50)
        self.assertEqual(sum(result.loads), sum(DEMANDS))
        self.assertEqual(result.vehicles, sum(1 for route in result.routes if route))
        self.assertEqual(
            set(result.stats),
            {
                "accepted_moves",
                "repairs",
                "failed_repairs",
                "selector_calls",
                "selector_fallbacks",
                "selector_seconds",
            },
        )
        self.assertEqual(set(result.timings), {"setup", "first_feasible", "search", "end_to_end"})
        self.assertGreaterEqual(result.timings["end_to_end"], result.timings["first_feasible"])
        self.assertIn("status='feasible'", repr(result))
        designed = vrp_craft.solve(small(), max_routes=3, selector="designed", iterations=5)
        self.assertEqual(
            designed.stats["candidate_sha256"], vrp_craft.candidate_info("designed")["sha256"]
        )


class Arguments(unittest.TestCase):
    def test_rejected_combinations(self):
        instance = small()
        cases = (
            {"max_routes": 3, "exact_routes": 3},
            {"max_routes": 3, "iterations": 5, "time_limit": 1.0},
            {"max_routes": 3, "threads": 4},
            {"threads": 8},
            {"max_routes": 3, "strategy": "diverse"},
            {"max_routes": 3, "profile": True},
            {"max_routes": 3, "threads": 8, "strategy": "tabu"},
            {"max_routes": 3, "threads": 8, "strategy": "portfolio", "selector": "en"},
            {"max_routes": 3, "threads": 8, "strategy": "cooperative"},
            {"max_routes": 3, "threads": 8, "cooperation_base": "diverse"},
            {
                "max_routes": 3,
                "threads": 8,
                "strategy": "cooperative",
                "cooperation_base": "cooperative",
                "time_limit": 0.1,
            },
            {"max_routes": 3, "threads": 8, "portfolio_rotation": 2},
            {"max_routes": 3, "threads": 8, "strategy": "portfolio", "portfolio_rotation": 7},
            {"max_routes": 3, "selector": "tabu"},
            {"max_routes": 3, "selector_params": {"shell_step": 2.0}},
            {"max_routes": 3, "selector": "en", "selector_params": {"walk_threshold": 0.5}},
            {"max_routes": 3, "selector": "en", "selector_params": {"shell_step": 3}},
            {"restarts": 2},
            {"packing_fallback": True},
            {"max_routes": 3, "threads": 8, "strategy": "diverse", "packing_fallback": True},
            {"previous": [[1, 2]]},
            {"on_incumbent": print},
            {"max_routes": 3, "time_limit": -1.0},
            {"max_routes": 3, "time_limit": float("nan")},
        )
        for options in cases:
            with self.subTest(options=options), self.assertRaises(ValueError):
                vrp_craft.solve(instance, **options)
        with self.assertRaises(TypeError):
            vrp_craft.solve(instance, max_routes=3, on_incumbent=3)
        with self.assertRaises(TypeError):
            vrp_craft.solve(instance, 3)
        with self.assertRaises(OverflowError):
            vrp_craft.solve(instance, max_routes=3, seed=-1)

    def test_build_and_candidates(self):
        info = vrp_craft.build_info()
        self.assertEqual(info["version"], vrp_craft.__version__)
        self.assertEqual(info["threads"], (1, vrp_craft.WORKER_COUNT))
        self.assertEqual(info["selectors"], vrp_craft.selectors())
        self.assertIsInstance(info["repair_candidate"], bool)
        self.assertEqual(vrp_craft.selectors()[0], "baseline")
        for name in ("designed", "tuned"):
            described = vrp_craft.candidate_info(name)
            self.assertEqual(described["kind"], name)
            self.assertEqual(len(described["sha256"]), 64)
            self.assertTrue(vrp_craft.candidate_source(name).strip())
            self.assertGreater(vrp_craft.candidate_check(name), 0)
        self.assertEqual(vrp_craft.candidate_info("tuned")["base"], "seed")
        self.assertIsNone(vrp_craft.candidate_info("designed")["base"])
        self.assertIn(vrp_craft.candidate_info()["kind"], ("designed", "tuned"))
        with self.assertRaises(ValueError):
            vrp_craft.candidate_info("en")
        seeds = vrp_craft.worker_seeds(41)
        self.assertEqual((len(seeds), seeds[0], len(set(seeds))), (8, 41, 8))


class WarmStarts(unittest.TestCase):
    def test_accepted_repaired_and_rejected(self):
        instance = small()
        first = vrp_craft.solve(instance, max_routes=3, seed=1, iterations=100)
        again = vrp_craft.solve(
            instance, max_routes=3, seed=2, iterations=20, previous=first.routes
        )
        self.assertEqual(again.warm_start, "accepted")
        self.assertLessEqual(again.cost, first.cost)
        self.assertEqual(again.projection.routes, first.routes)
        self.assertEqual(again.projection.unassigned, [])

        ids = list(range(len(POINTS)))
        ids[3], ids[5] = 33, 55  # two customers are replaced by new ones
        changed = small(ids=ids)
        repaired = vrp_craft.solve(changed, max_routes=3, iterations=20, previous=first.routes)
        self.assertEqual(repaired.warm_start, "repaired")
        self.assertEqual(sorted(repaired.projection.unassigned), [33, 55])
        kept = [node for route in repaired.projection.routes for node in route]
        self.assertEqual(sorted(kept), [1, 2, 4, 6, 7, 8])
        self.assertEqual(len(repaired.projection.routes), len(first.routes))
        vrp_craft.check(changed, repaired.routes, max_routes=3, cost=repaired.cost)

        for bad in ([[1, 1, 2]], [[0, 1, 2]]):
            rejected = vrp_craft.solve(instance, max_routes=3, iterations=20, previous=bad)
            self.assertEqual((rejected.warm_start, rejected.projection), ("rejected", None))
            self.assertTrue(rejected.feasible)

    def test_eight_threads_use_the_previous_plan(self):
        instance = small()
        first = vrp_craft.solve(instance, max_routes=3, seed=1, iterations=100)
        result = vrp_craft.solve(
            instance,
            max_routes=3,
            threads=8,
            strategy="diverse",
            iterations=10,
            previous=first.routes,
        )
        self.assertEqual(result.warm_start, "accepted")
        self.assertIn(result.winning_start, ("warm", "perturbed_warm", "cold"))
        self.assertLessEqual(result.cost, first.cost)

    def test_project_previous(self):
        instance = small()
        projected = vrp_craft.project_previous(instance, [[1, 99, 2], [], [3]])
        self.assertEqual(projected.routes, [[1, 2], [], [3]])
        self.assertEqual(projected.unassigned, [4, 5, 6, 7, 8])
        self.assertIn("unassigned=5", repr(projected))
        with self.assertRaisesRegex(vrp_craft.RouteError, "repeats customer 2"):
            vrp_craft.project_previous(instance, [[1, 2], [2]])
        with self.assertRaisesRegex(vrp_craft.RouteError, "repeats customer 99"):
            vrp_craft.project_previous(instance, [[99, 2], [99]])
        with self.assertRaisesRegex(vrp_craft.RouteError, "depot 0"):
            vrp_craft.project_previous(instance, [[0, 2]])


class Callbacks(unittest.TestCase):
    def test_incumbents_improve_and_end_at_the_result(self):
        instance = small()
        for options in ({}, {"threads": 8}):
            with self.subTest(options=options):
                events = []
                result = vrp_craft.solve(
                    instance,
                    max_routes=3,
                    seed=3,
                    iterations=200,
                    on_incumbent=events.append,
                    **options,
                )
                self.assertGreaterEqual(len(events), 1)
                costs = [event.cost for event in events]
                self.assertEqual(costs, sorted(costs, reverse=True))
                self.assertEqual(len(set(costs)), len(costs))
                self.assertEqual(costs[-1], result.cost)
                self.assertEqual(events[-1].routes, result.routes)
                self.assertEqual(events[0].iteration, 0)
                for event in events:
                    vrp_craft.check(instance, event.routes, max_routes=3, cost=event.cost)
                    self.assertGreaterEqual(event.elapsed, 0.0)
                    if options:
                        self.assertIn(event.worker_id, range(8))
                        self.assertIn(event.start, ("cold", "warm", "perturbed_warm"))
                        self.assertGreaterEqual(event.emission_index, 0)
                    else:
                        self.assertEqual(
                            (event.worker_id, event.emission_index, event.start), (None, None, None)
                        )
                self.assertIn("Incumbent(cost=", repr(events[0]))

    def test_callback_errors_propagate(self):
        instance = small()

        def fail(_event):
            raise KeyError("stop")

        for options in ({}, {"threads": 8}):
            with self.subTest(options=options), self.assertRaises(KeyError):
                vrp_craft.solve(instance, max_routes=3, iterations=50, on_incumbent=fail, **options)

    def test_eight_thread_callback_error_stops_a_timed_search(self):
        instance = small()

        def fail(_event):
            raise KeyError("stop")

        started = time.perf_counter()
        with self.assertRaises(KeyError):
            vrp_craft.solve(instance, max_routes=3, threads=8, time_limit=20.0, on_incumbent=fail)
        self.assertLess(time.perf_counter() - started, 10.0)


class Budgets(unittest.TestCase):
    def test_time_limit(self):
        instance = small()
        for options in ({}, {"threads": 8}, {"threads": 8, "strategy": "cooperative"}):
            with self.subTest(options=options):
                started = time.perf_counter()
                result = vrp_craft.solve(instance, max_routes=3, time_limit=0.2, **options)
                elapsed = time.perf_counter() - started
                self.assertTrue(result.feasible)
                self.assertGreaterEqual(elapsed, 0.15)
                self.assertLess(elapsed, 5.0)
                self.assertGreater(result.iterations, 0)
        self.assertTrue(vrp_craft.solve(instance, time_limit=0.05).feasible)

    def test_zero_time(self):
        instance = small()
        self.assertEqual(
            vrp_craft.solve(instance, max_routes=3, time_limit=0).status, "no_feasible_found"
        )
        self.assertEqual(vrp_craft.solve(instance, time_limit=0).status, "feasible")

    def test_zero_iterations_return_the_checked_start(self):
        result = vrp_craft.solve(small(), max_routes=3, iterations=0)
        self.assertEqual((result.status, result.iterations), ("feasible", 0))

    def test_the_interpreter_stays_responsive(self):
        instance = small()
        done = threading.Event()
        results = []

        def work():
            results.append(vrp_craft.solve(instance, max_routes=3, time_limit=0.4))
            done.set()

        worker = threading.Thread(target=work)
        worker.start()
        ticks = 0
        while not done.wait(0.005):
            ticks += 1
        worker.join()
        self.assertTrue(results[0].feasible)
        self.assertGreater(ticks, 10)


class EightThreads(unittest.TestCase):
    def test_fixed_work_is_reproducible_and_replays_serially(self):
        instance = small()
        options = {"max_routes": 3, "seed": 41, "iterations": 40}
        first = vrp_craft.solve(instance, threads=8, **options)
        for _ in range(3):
            again = vrp_craft.solve(instance, threads=8, **options)
            self.assertEqual(
                (again.routes, again.cost, again.winner), (first.routes, first.cost, first.winner)
            )
        self.assertEqual((first.threads, first.strategy, first.selector), (8, "independent", "en"))
        self.assertEqual(first.termination, "completed")
        self.assertEqual(first.iterations, 8 * 40)
        self.assertEqual(len(first.workers), 8)
        seeds = vrp_craft.worker_seeds(41)
        for worker in first.workers:
            serial = vrp_craft.solve(
                instance,
                max_routes=3,
                selector="en",
                seed=seeds[worker["worker_id"]],
                iterations=40,
            )
            self.assertEqual(worker["seed"], seeds[worker["worker_id"]])
            self.assertEqual(worker["best_cost"], serial.cost)
            self.assertEqual(worker["iterations"], 40)
        best = min(worker["best_cost"] for worker in first.workers)
        self.assertEqual(first.cost, best)
        self.assertEqual(
            first.winner, min(w["worker_id"] for w in first.workers if w["best_cost"] == best)
        )
        self.assertEqual(first.winning_start, "cold")
        self.assertEqual(
            set(first.timings),
            {
                "setup", "first_feasible", "search", "end_to_end", "shutdown_overrun", "publication",
                "waiting", "first_dispatched", "last_dispatched", "max_notification_delay",
            },
        )  # fmt: skip
        self.assertNotIn("profile", first.workers[0])

    def test_strategies_return_checked_plans(self):
        instance = small()
        optimum, _ = vrp_craft.exact_optimum(instance, max_routes=3)
        for strategy in ("independent", "diverse", "portfolio", "portfolio-alternate"):
            with self.subTest(strategy=strategy):
                result = vrp_craft.solve(
                    instance, max_routes=3, threads=8, strategy=strategy, iterations=100
                )
                self.assertEqual(result.strategy, strategy)
                self.assertGreaterEqual(result.cost, optimum)
                vrp_craft.check(instance, result.routes, max_routes=3, cost=result.cost)
                if strategy.startswith("portfolio"):
                    self.assertIsNone(result.selector)
                    self.assertGreater(len({worker["selector"] for worker in result.workers}), 1)
        rotated = vrp_craft.solve(
            instance,
            max_routes=3,
            threads=8,
            strategy="portfolio",
            portfolio_rotation=2,
            iterations=10,
        )
        plain = vrp_craft.solve(
            instance, max_routes=3, threads=8, strategy="portfolio", iterations=10
        )
        self.assertNotEqual(
            [worker["selector"] for worker in rotated.workers],
            [worker["selector"] for worker in plain.workers],
        )
        cooperative = vrp_craft.solve(
            instance,
            max_routes=3,
            threads=8,
            strategy="cooperative",
            cooperation_base="diverse",
            time_limit=0.2,
        )
        self.assertEqual(
            (cooperative.strategy, cooperative.termination), ("cooperative", "deadline")
        )

    def test_profile(self):
        result = vrp_craft.solve(small(), max_routes=3, threads=8, iterations=30, profile=True)
        phases = result.workers[0]["profile"]
        self.assertEqual(
            set(phases),
            {
                "construction", "initial_repair", "check", "initial_local_search", "local_search", "repair",
                "selector", "completed_iterations", "max_stagnant_iterations", "imports", "improving_imports",
            },
        )  # fmt: skip
        self.assertEqual(phases["completed_iterations"], 30)


class RouteText(unittest.TestCase):
    def test_round_trip(self):
        text = vrp_craft.format_routes([[3, 4], [], [7]], 12)
        self.assertEqual(
            text, "AILS-ROUTES 1 external-ids\nroute 1 3 4\nroute 2\nroute 3 7\ncost 12\n"
        )
        self.assertEqual(vrp_craft.parse_routes(text), ([[3, 4], [], [7]], 12))
        self.assertIsInstance(vrp_craft.parse_routes(text)[1], int)
        self.assertEqual(vrp_craft.format_routes([[1]], 12.5).splitlines()[-1], "cost 12.5")
        self.assertEqual(
            vrp_craft.format_routes([[1]], 0.1 + 0.2).splitlines()[-1], "cost 0.30000000000000004"
        )
        routes, cost = vrp_craft.parse_routes(
            "AILS-ROUTES 1 external-ids\n\n route 9 5 6 \ncost 12.50\n"
        )
        self.assertEqual((routes, cost), ([[5, 6]], 12.5))
        self.assertIsInstance(cost, float)

    def test_malformed_text(self):
        bad = (
            "route 1 3 4\ncost 12\n",
            "AILS-ROUTES 1 external-ids\nroute 1 3\nroute 1 4\ncost 1\n",
            "AILS-ROUTES 1 external-ids\nroute 1 3\n",
            "AILS-ROUTES 1 external-ids\nroute 1 x\ncost 1\n",
            "AILS-ROUTES 1 external-ids\nroute 1 3\ncost 1 2\n",
            "AILS-ROUTES 1 external-ids\nroute 1 3\ncost one\n",
            "AILS-ROUTES 1 external-ids\ntrip 1 3\ncost 1\n",
        )
        for text in bad:
            with self.subTest(text=text), self.assertRaises(vrp_craft.RouteError):
                vrp_craft.parse_routes(text)
        for cost in (True, "12", None):
            with self.subTest(cost=cost), self.assertRaises(TypeError):
                vrp_craft.format_routes([[1]], cost)
        for cost in (float("inf"), -1.0):
            with self.subTest(cost=cost), self.assertRaises(ValueError):
                vrp_craft.format_routes([[1]], cost)

    def test_files_are_never_overwritten(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "plan.routes"
            vrp_craft.write_routes(path, [[1, 2]], 12)
            self.assertEqual(vrp_craft.read_routes(path), ([[1, 2]], 12))
            self.assertEqual(vrp_craft.read_routes(str(path)), ([[1, 2]], 12))
            with self.assertRaises(FileExistsError):
                vrp_craft.write_routes(path, [[2, 1]], 12)
            self.assertEqual(path.read_text(), vrp_craft.format_routes([[1, 2]], 12))
            with self.assertRaises(FileNotFoundError):
                vrp_craft.read_routes(Path(folder) / "missing.routes")


class Documentation(unittest.TestCase):
    """The type stubs and the reference page describe exactly the installed package."""

    @staticmethod
    def parameters(function):
        arguments = function.args
        positional = arguments.posonlyargs + arguments.args
        required = len(positional) - len(arguments.defaults)
        described = [(a.arg, "positional", index >= required) for index, a in enumerate(positional)]
        described += [
            (a.arg, "keyword", default is not None)
            for a, default in zip(arguments.kwonlyargs, arguments.kw_defaults, strict=True)
        ]
        return [entry for entry in described if entry[0] != "self"]

    @staticmethod
    def runtime_parameters(function):
        kinds = {
            inspect.Parameter.POSITIONAL_ONLY: "positional",
            inspect.Parameter.POSITIONAL_OR_KEYWORD: "positional",
            inspect.Parameter.KEYWORD_ONLY: "keyword",
        }
        return [
            (name, kinds[parameter.kind], parameter.default is not inspect.Parameter.empty)
            for name, parameter in inspect.signature(function).parameters.items()
            if name != "self"
        ]

    def test_stubs_match_the_package(self):
        stub = Path(vrp_craft.__file__).with_suffix(".pyi")
        self.assertTrue(stub.is_file())
        self.assertTrue(stub.with_name("py.typed").is_file())
        functions, classes, constants = {}, {}, set()
        for node in ast.parse(stub.read_text()).body:
            if isinstance(node, ast.FunctionDef):
                functions[node.name] = self.parameters(node)
            elif isinstance(node, ast.ClassDef):
                classes[node.name] = {
                    m.name: m for m in node.body if isinstance(m, ast.FunctionDef)
                }
            elif isinstance(node, ast.AnnAssign) and not ast.unparse(node.annotation).startswith(
                "TypeAlias"
            ):
                constants.add(node.target.id)
        self.assertEqual(set(vrp_craft.__all__), set(functions) | set(classes) | constants)
        for name in vrp_craft.__all__:
            value = getattr(vrp_craft, name)
            if inspect.isclass(value) and issubclass(value, BaseException):
                self.assertEqual(classes[name], {})
            elif inspect.isclass(value):
                members = {member for member in dir(value) if not member.startswith("_")}
                self.assertEqual(members, set(classes[name]), name)
                for member, node in classes[name].items():
                    decorators = {ast.unparse(decorator) for decorator in node.decorator_list}
                    attribute = getattr(value, member)
                    self.assertEqual(
                        "property" in decorators, not callable(attribute), f"{name}.{member}"
                    )
                    if callable(attribute):
                        self.assertEqual(
                            self.runtime_parameters(attribute),
                            self.parameters(node),
                            f"{name}.{member}",
                        )
            elif callable(value):
                self.assertEqual(self.runtime_parameters(value), functions[name], name)
            else:
                self.assertIn(name, constants)

    def test_docstrings(self):
        self.assertIn("docs/python-api.md", vrp_craft.__doc__)
        for name in vrp_craft.__all__:
            value = getattr(vrp_craft, name)
            if inspect.isclass(value) or callable(value):
                self.assertTrue((value.__doc__ or "").strip(), name)
        for member in (
            "from_file",
            "from_text",
            "from_matrix",
            "from_coordinates",
            "demand",
            "distance",
        ):
            self.assertTrue(getattr(vrp_craft.Instance, member).__doc__.strip(), member)

    def test_reference_covers_the_package(self):
        page = ROOT / "docs" / "python-api.md"
        if not page.is_file():
            self.skipTest("the repository documentation is not available")
        text = page.read_text(encoding="utf-8")

        def mentioned(word):
            self.assertRegex(text, rf"(?<![A-Za-z_]){re.escape(word)}(?![A-Za-z_])", word)

        for name in vrp_craft.__all__:
            mentioned(name)
            value = getattr(vrp_craft, name)
            if inspect.isclass(value) and not issubclass(value, BaseException):
                for member in dir(value):
                    if not member.startswith("_"):
                        mentioned(member)
            elif callable(value) and not inspect.isclass(value):
                for parameter in inspect.signature(value).parameters:
                    mentioned(parameter)

        instance = small()
        serial = vrp_craft.solve(instance, max_routes=3, selector="designed", iterations=5)
        eight = vrp_craft.solve(instance, max_routes=3, threads=8, iterations=5, profile=True)
        keys = set(serial.stats) | set(serial.timings) | set(eight.stats) | set(eight.timings)
        keys |= set(eight.workers[0]) | set(eight.workers[0]["profile"])
        keys |= set(vrp_craft.build_info()) | set(vrp_craft.candidate_info())
        proofs = (
            vrp_craft.solve(vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 5], 10), max_routes=0),
            vrp_craft.solve(vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 5], 10), exact_routes=5),
            vrp_craft.solve(vrp_craft.Instance.from_matrix(MATRIX, [0, 4, 50], 10), max_routes=3),
            vrp_craft.solve(vrp_craft.Instance.from_matrix(MATRIX, [0, 9, 9], 10), max_routes=1),
        )
        for result in proofs:
            keys |= set(result.proof)
            self.assertIn(f'"{result.proof["kind"]}"', text)
        for key in sorted(keys):
            self.assertIn(f"`{key}`", text, key)
        for word in (
            "feasible", "no_feasible_found", "proven_infeasible", "none", "accepted", "repaired", "rejected",
            "cold", "warm", "perturbed_warm", "completed", "deadline", "independent", "diverse", "portfolio",
            "portfolio-alternate", "cooperative", *vrp_craft.selectors(),
        ):  # fmt: skip
            self.assertRegex(text, rf'["`]{re.escape(word)}["`]', word)
        self.assertIn(f"@v{vrp_craft.__version__}", text)


if __name__ == "__main__":
    unittest.main()
