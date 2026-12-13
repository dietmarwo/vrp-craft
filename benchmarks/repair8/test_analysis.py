"""Exercise the paired repair report and offline archive audit without running a solver."""

import hashlib
import json
import math
from pathlib import Path
import random
import tempfile
from types import SimpleNamespace
import unittest

from audit import ARMS, FIXED_WORK_FIELDS, I8_CONFIG, audit_fixed, ordered_blocks, read_fixed, work_sha
from report import deadline_statistics, fixed_statistics, interval, qualification, report


MODEL = b"""NAME : sample
TYPE : CVRP
DIMENSION : 3
CAPACITY : 4
EDGE_WEIGHT_TYPE : EUC_2D
NODE_COORD_SECTION
3 0 0
2 0 3
9 4 0
DEMAND_SECTION
3 0
2 2
9 2
DEPOT_SECTION
3
-1
EOF
"""
ROUTE = b"AILS-ROUTES 1 external-ids\nroute 1 2 9\ncost 12\n"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def seeds(master):
    # No low-48 reservation collision for the small seeds used here.
    mask = (1 << 64) - 1
    output = [master]
    for i in range(1, 8):
        value = (master + i * 0x9E3779B97F4A7C15) & mask
        value = ((value ^ (value >> 30)) * 0xBF58476D1CE4E5B9) & mask
        value = ((value ^ (value >> 27)) * 0x94D049BB133111EB) & mask
        output.append(value ^ (value >> 31))
    return output


class Fixture:
    def __init__(self, directory):
        self.root = directory
        for folder in ("bin", "pairs", "routes", "instances"):
            (directory / folder).mkdir()
        self.name = "X-n3-k1"
        self.seed = 17
        self.binaries = {}
        for role in (*ARMS, "checker"):
            data = role.encode()
            (directory / "bin" / role).write_bytes(data)
            self.binaries[role] = sha(data)
        (directory / "instances" / (self.name + ".vrp")).write_bytes(MODEL)
        self.settings = dict(cpus=list(range(8)), binaries=self.binaries,
                             cases={self.name: dict(instance_sha256=sha(MODEL), iterations=2)},
                             seeds=[self.seed], reps=3)
        self.put("settings.json", self.settings)
        self.schedule = [[self.name, self.seed, number, list(ARMS if number % 2 == 0 else ARMS[::-1])]
                         for number in range(4)]
        random.Random(53016).shuffle(self.schedule)
        self.put("schedule.json", self.schedule)
        self.pairs = {}
        for name, seed, rep, arm_order in self.schedule:
            self.pairs[rep] = [self.row(arm, rep) for arm in arm_order]
        self.write_pairs()

    def put(self, name, value):
        (self.root / name).write_text(json.dumps(value) + "\n")

    def row(self, arm, rep):
        elapsed = 100 if arm == "baseline" else [50, 80, 160, 100][rep]
        repair = 5 if arm == "baseline" else 3
        workers = []
        for index, seed in enumerate(seeds(self.seed)):
            workers.append(dict.fromkeys(FIXED_WORK_FIELDS, 1) | dict(
                worker_id=index, seed=seed, selector="en", initial_repair_ms=0, search_repair_ms=repair,
                repair_ms=repair, completed_iterations=1, first_checked_ms=2))
        stats = dict(workers=workers, schema=1, error=None, status="feasible", winner={"cost": 12},
                     configuration=dict(I8_CONFIG, profile=rep == 3, master_seed=self.seed, routes=1, rounded=True,
                                        fleet="at_most", previous_provided=False, budget={"iterations_per_worker": 2}))
        route_file = f"routes/{arm}-{rep}.sol"
        (self.root / route_file).write_bytes(ROUTE)
        return dict(instance=self.name, seed=self.seed, iterations=2, rep=rep, profile=rep == 3, arm=arm,
                    status=0, elapsed_ms=elapsed, route_sha256=sha(ROUTE), work_sha256=work_sha(stats), stats=stats,
                    route_file=route_file, binary_sha256=self.binaries[arm], instance_sha256=sha(MODEL))

    def write_pairs(self):
        rows = []
        for _, _, rep, _ in self.schedule:
            pair = self.pairs.get(rep)
            if pair:
                self.put(f"pairs/{rep}.json", pair)
                rows.extend(pair)
        (self.root / "rows.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows))


class FixedTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.fixture = Fixture(Path(tmp.name))

    def test_report_uses_median_repeat_and_attribution_with_zero_buckets(self):
        fixture = self.fixture
        run = read_fixed(fixture.root)
        self.assertEqual(audit_fixed(run)["routes"], 8)
        comparison, cases, seed_rows, _, attribution = fixed_statistics(run)
        self.assertAlmostEqual(comparison["all_case_elapsed"]["ratio"], .8)
        self.assertEqual(comparison["supported_search_cases"], 0)
        self.assertEqual(seed_rows[0]["repeats_slower_5pct"], 1)
        self.assertEqual(cases[0]["repair_ms_seeds"], 1)
        self.assertEqual(attribution[0]["initial_repair_ms_zero"], "both")
        filename = report(fixture.root / "report", fixed=run)
        self.assertIn("4 of 4 fixed-work pairs", filename.read_text())

    def test_flags_mismatched_work_and_keeps_raw_pair(self):
        fixture = self.fixture
        candidate = next(row for row in fixture.pairs[0] if row["arm"] == "candidate")
        candidate["stats"]["workers"][0]["repairs"] += 1
        candidate["work_sha256"] = work_sha(candidate["stats"])
        fixture.write_pairs()
        run = read_fixed(fixture.root)
        self.assertTrue(audit_fixed(run)["mismatches"])
        comparison, _, _, raw, _ = fixed_statistics(run)
        self.assertIsNone(comparison["all_case_elapsed"]["ratio"])
        self.assertEqual(len(raw), 4)
        self.assertFalse(raw[0]["matched"])

    def test_lost_pair_is_incomplete_and_omitted_only_from_timing(self):
        fixture = self.fixture
        (fixture.root / "pairs/0.json").unlink()
        with self.assertRaisesRegex(ValueError, "incomplete fixed-work"):
            read_fixed(fixture.root)
        run = read_fixed(fixture.root, allow_incomplete=True)
        comparison, _, seed_rows, _, _ = fixed_statistics(run)
        self.assertEqual(comparison["completed_pairs"], 3)
        self.assertEqual(seed_rows[0]["repeats"], 2)
        self.assertIsNone(seed_rows[0]["elapsed_ratio"])

    def test_rejects_corrupt_route_even_with_forged_digest(self):
        fixture = self.fixture
        invalid = ROUTE.replace(b"2 9", b"2 2")
        fixture.pairs[0][0]["route_sha256"] = sha(invalid)
        (fixture.root / fixture.pairs[0][0]["route_file"]).write_bytes(invalid)
        fixture.write_pairs()
        with self.assertRaisesRegex(ValueError, "customer served more than once"):
            audit_fixed(read_fixed(fixture.root))


class DeadlineTests(unittest.TestCase):
    def test_deadline_order_balanced_with_reproducible_seed(self):
        manifest = {"seeds": [1, 2, 3, 4, 5], "cases": [
            dict(id=f"case{i}", group="public-x", fleet="at-most", k=4, start="cold", previous=None,
                 rounding=True, deadlines_ms=[1000, 5000]) for i in range(2)]}
        blocks = ordered_blocks(manifest, {}, 73011)
        self.assertEqual(blocks, ordered_blocks(manifest, {}, 73011))
        self.assertEqual(sum(block["arms"][0] == "baseline" for block in blocks.values()), 10)
        for ms in (1000, 5000):
            count = sum(block["arms"][0] == "baseline" for block in blocks.values()
                        if block["case_id"] == "case0" and block["deadline_ms"] == ms)
            self.assertIn(count, (2, 3))

    def test_cost_failure_capped_latency_and_memory_denominators(self):
        cases = [dict(id=day, group="synthetic", stratum="recurring", fleet="at-most", k=4,
                      series="series", start="warm") for day in ("a", "b")]
        trials = []
        for case in cases:
            for arm in ARMS:
                lost = case["id"] == "b" and arm == "candidate"
                trials.append(dict(case=case, arm=arm, block_id=case["id"], seed=41, deadline_ms=250,
                                   status="no_plan" if lost else "feasible", cutoff_reached=lost, parent_killed=lost,
                                   reason="parent_timeout" if lost else None,
                                   first_verified_ms=None if lost else 10, best_verified_ms=None if lost else 20,
                                   elapsed_ms=251, shutdown_overrun_ms=1, best_cost=None if lost else 100,
                                   resource={"peak_pss_kb": None if lost else 100}))
        data = SimpleNamespace(complete_trials=trials)
        summary, paired, _, series, losses, memory = deadline_statistics(data)
        row = next(row for row in paired if row["stratum"] == "all")
        self.assertEqual((row["joint"], row["baseline_only"], row["complete_case_losses"]), (1, 1, 1))
        self.assertEqual((row["percent_mean"], row["paired_deltas_mean"], row["percent_lo"]), (0, -50, None))
        row = next(row for row in summary if row["stratum"] == "all" and row["arm"] == "candidate")
        self.assertEqual((row["interrupted"], row["parent_kill_trials"], row["capped_first_ms_p95"]), (1, 1, 238))
        self.assertEqual(len(losses), 1)
        self.assertEqual(series[0]["days"], 2)
        self.assertEqual(memory[0]["missing_pairs"], 1)
        gates = qualification(None, None, summary, paired, memory, {}, False)
        self.assertEqual(gates["decision"], "inconclusive")
        self.assertEqual(gates["responsiveness"][0]["limit_ms"], 12)

    def test_clustered_interval(self):
        pair = interval({"a": [math.log(.8)], "b": [math.log(.9)]}, math.exp)
        self.assertAlmostEqual(pair[0], .8)
        self.assertAlmostEqual(pair[1], .9)


if __name__ == "__main__":
    unittest.main()
