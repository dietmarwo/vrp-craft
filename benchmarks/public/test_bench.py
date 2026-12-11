import csv
import tempfile
import unittest
from pathlib import Path

from bench import HERE, hgs_result, java_result, read_instance, rust_result, verify_routes
from report import bootstrap


class BenchmarkAdapters(unittest.TestCase):
    def setUp(self):
        self.coords = {1: (0, 0), 2: (1, 1), 3: (3, 0)}
        self.demand = {1: 0, 2: 2, 3: 1}

    def test_three_adapters_agree_on_ids_and_rounded_cost(self):
        native = rust_result("AILS-ROUTES 1 external-ids\nroute 1 2 3\ncost 6\n",
                             "iterations=15 setup_ms=1.500 end_to_end_ms=25.500")
        java = java_result("result\t15\t6\t0,1,2,0\n"
                           "metrics\t1500000\t2000000\t24000000\t2000\t4\t2\t0\n", "")
        with tempfile.TemporaryDirectory() as work:
            solution = Path(work) / "best.sol"
            solution.write_text("Route #1: 1 2\nCost 6\n")
            hgs = hgs_result("benchmark\t15\t1500\t24000\t2000\t2\n", solution)
        for routes, claim, metrics in (native, java, hgs):
            self.assertEqual(routes, [[2, 3]])
            self.assertEqual(verify_routes(self.coords, self.demand, 3, routes, claim), 6)
            self.assertEqual(metrics["iterations"], 15)

    def test_validator_rejects_missing_or_infeasible_customer_routes(self):
        for capacity, routes, claim in [(2, [[2, 3]], 6), (3, [[2]], 2),
                                        (3, [[2, 2, 3]], 6), (3, [[1, 2, 3]], 6),
                                        (3, [[2, 3]], 7)]:
            with self.subTest(capacity=capacity, routes=routes, claim=claim):
                with self.assertRaises(ValueError):
                    verify_routes(self.coords, self.demand, capacity, routes, claim)

    def test_manifest_has_pinned_paper_tiers_and_inputs(self):
        with (HERE / "manifest.csv").open() as stream:
            rows = list(csv.DictReader(stream))
        self.assertEqual(len([r for r in rows if r["set"] == "X"]), 100)
        self.assertEqual(len([r for r in rows if r["set"] == "AGS"]), 10)
        self.assertEqual(len([r for r in rows if r["split"] == "paper_design"]), 10)
        self.assertEqual(len([r for r in rows if r["routine"] == "1"]), 8)
        for row in rows:
            with self.subTest(instance=row["instance"]):
                read_instance(row)

    def test_bootstrap_handles_single_instance_and_constant_deltas(self):
        self.assertEqual(bootstrap([-5], 100), (-5, None, None))
        self.assertEqual(bootstrap([-2, -2, -2], 100), (-2, -2, -2))


if __name__ == "__main__":
    unittest.main()
