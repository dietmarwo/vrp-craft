"""Regression checks for the frozen eight-thread workload."""

from collections import Counter
import json
from pathlib import Path
import tempfile
import unittest

from benchmarks.parallel8 import workload


CONFIRMATION = {
    "X-n120-k6", "X-n153-k22", "X-n214-k11", "X-n167-k10", "X-n139-k10", "X-n110-k13",
    "X-n322-k28", "X-n351-k40", "X-n344-k43", "X-n303-k21", "X-n367-k17", "X-n313-k71",
    "X-n641-k35", "X-n733-k159", "X-n599-k92", "X-n513-k21", "X-n502-k39", "X-n670-k130",
    "X-n766-k71", "X-n957-k87", "X-n856-k95", "X-n876-k59", "X-n895-k37", "X-n979-k58",
}


class WorkloadTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        scratch = tempfile.TemporaryDirectory()
        cls.addClassCleanup(scratch.cleanup)
        cls.output = Path(scratch.name) / "workloads"
        cls.index = workload.build(cls.output)

    def manifest(self, phase):
        path = self.output / phase / "manifest.json"
        return path, json.loads(path.read_text())

    def test_frozen_splits_and_schedule(self):
        _, development = self.manifest("development")
        _, profile = self.manifest("profile")
        _, selection = self.manifest("selection")
        _, qualification = self.manifest("qualification")
        public_splits = [
            {row["id"] for row in data["cases"] if row["group"] == "public-x"}
            for data in (development, selection, qualification)
        ]
        self.assertEqual([len(split) for split in public_splits], [8, 8, 24])
        self.assertEqual(len(set.union(*public_splits)), 40)
        self.assertEqual(public_splits[2], CONFIRMATION)
        self.assertEqual({row["id"] for row in profile["cases"]}, {"X-n916-k207", "X-n1001-k43"})
        self.assertEqual(Counter(row["public_hash_rank"] for row in selection["cases"] if row["group"] == "public-x"),
                         {7: 4, 8: 4})
        self.assertEqual(
            {phase: (self.index[phase]["trials_per_arm"], self.index[phase]["scheduled_ms_per_arm"])
             for phase in ("development", "selection", "qualification")},
            {"development": (168, 60_000), "selection": (320, 300_000), "qualification": (1080, 1_380_000)},
        )
        cases = {row["id"]: row for row in qualification["cases"]}
        for case in CONFIRMATION:
            primary, sensitivity = cases[case], cases[f"{case}-k-plus-one"]
            self.assertEqual(primary["k"] + 1, sensitivity["k"])
            self.assertEqual(primary["instance_sha256"], sensitivity["instance_sha256"])
            self.assertEqual(primary["deadlines_ms"], [1000, 5000])
            self.assertEqual(sensitivity["deadlines_ms"], [1000])
        stress = [row for row in qualification["cases"] if row["proof"]]
        self.assertEqual(len(stress), 8)
        self.assertTrue(all(row["proof"]["kind"] == "more_than_half_capacity" for row in stress))

    def test_series_counts_and_odd_fleet(self):
        path, qualification = self.manifest("qualification")
        rows = [row for row in qualification["cases"] if row["group"] == "larger-recurring"]
        self.assertEqual(Counter(row["customers"] for row in rows), {100: 12, 250: 12, 500: 12, 1000: 12})
        self.assertEqual(Counter(row["start"] for row in rows), {"cold": 24, "warm": 24})
        self.assertEqual({row["series_seed"] for row in rows}, set(range(53001, 53009)))
        _, generator = self.manifest("generator-check")
        self.assertEqual({row["series_seed"] for row in generator["cases"]}, set(range(51001, 51005)))
        warm = next(row for row in rows if row["customers"] == 250 and row["start"] == "warm"
                    and row["day_offset"] == 3)
        current = workload.load(path.parent / warm["instance"], 25, True)
        prior, _ = workload.route_file(path.parent / warm["previous"])
        witness, _ = workload.route_file(path.parent / warm["witness"])
        self.assertEqual(workload.route_loads(current, prior), [108, 74] * 12 + [90])
        self.assertEqual(workload.route_loads(current, witness), [91] * 24 + [90])
        with self.assertRaisesRegex(ValueError, "vehicle capacity exceeded"):
            current.check(current.internal(prior))

    def test_audit_rejects_future_and_stale_sources(self):
        path, development = self.manifest("development")
        case = next(row for row in development["cases"] if row["start"] == "warm" and row["witness"])
        current = next(row for row in development["history"] if row["case_id"] == case["day_id"])
        case.update(previous=current["routes"], previous_sha256=current["sha256"],
                    previous_case_id=current["case_id"], previous_available_at=current["available_at"])
        modified = path.with_name("bad-future.json")
        workload.write_json(modified, development)
        with self.assertRaisesRegex(ValueError, "previous-day leakage"):
            workload.audit(modified)

        _, development = self.manifest("development")
        entry = next(row for row in development["cases"] if row["group"] == "public-x")
        entry["instance_sha256"] = "0" * 64
        modified = path.with_name("bad-hash.json")
        workload.write_json(modified, development)
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            workload.audit(modified)

    def test_series_bytes_do_not_depend_on_output_path(self):
        with tempfile.TemporaryDirectory() as directory:
            a, b = (Path(directory) / name for name in ("a", "b"))
            for root in (a, b):
                (root / "instances").mkdir(parents=True)
                (root / "history").mkdir()
            a_rows = workload.make_series(a, 100, 51001, "generator-check")
            b_rows = workload.make_series(b, 100, 51001, "generator-check")
            self.assertEqual(a_rows, b_rows)
            files = [path.relative_to(a) for path in a.rglob("*") if path.is_file()]
            self.assertEqual(len(files), 8)
            for file in files:
                self.assertEqual((a / file).read_bytes(), (b / file).read_bytes())


if __name__ == "__main__":
    unittest.main()
