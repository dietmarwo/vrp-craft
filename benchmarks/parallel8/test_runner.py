"""Regression checks for the paired campaign and deadline observer."""

import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import resources
import run


MODEL = """NAME : tiny
TYPE : CVRP
DIMENSION : 3
EDGE_WEIGHT_TYPE : EUC_2D
CAPACITY : 10
NODE_COORD_SECTION
1 0 0
2 3 0
3 0 4
DEMAND_SECTION
1 0
2 3
3 4
DEPOT_SECTION
1
-1
EOF
"""
ROUTE = b"AILS-ROUTES 1 external-ids\nroute 1 2 3\ncost 12\n"
HEADER = b"incumbent iteration=0 elapsed_ms=1.0 worker_id=0\n"


class PureRunnerTests(unittest.TestCase):
    def test_seed_schedule_preserves_wrapped_offsets(self):
        expected = [41001, 14442068244567943507, 291956166734405148, 13488105497930485592,
                    17772824804943364204, 5917981794384407991, 15297152198906309321, 8096291372772089818]
        self.assertEqual(run.worker_seeds(41001), expected)
        for master in (0, 41, 41 + (1 << 48), run.UINT64):
            seeds = run.worker_seeds(master)
            self.assertEqual(seeds[0], master)
            self.assertEqual(len({(seed + n) & run.LOW48 for seed in seeds for n in range(5)}), 40)
        self.assertNotEqual(run.worker_seeds(41)[1:], run.worker_seeds(41 + (1 << 48))[1:])

    def test_affinity_requires_eight_and_prefers_physical_cores(self):
        rows = [{"cpu": cpu, "package": "0", "core": str(cpu // 2)} for cpu in range(16)]
        self.assertEqual(resources.choose_cpus(rows), list(range(0, 16, 2)))
        with self.assertRaisesRegex(ValueError, "exactly eight"):
            resources.choose_cpus(rows, {0})
        with self.assertRaisesRegex(ValueError, "at least eight"):
            resources.choose_cpus(rows[:1])
        with patch.object(resources, "cpu_control", return_value=({"effective_quota_cpus": 7.5}, [])), \
                patch.object(resources, "topology", return_value=rows):
            with self.assertRaisesRegex(ValueError, "below the required eight"):
                resources.hardware()

    def test_partial_record_requires_terminal_newline(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "stream"
            reader = run.IncumbentReader(path)
            try:
                self.assertEqual(list(reader.read()), [])
                path.write_bytes(HEADER + ROUTE[:-1])
                self.assertEqual(list(reader.read()), [])
                self.assertTrue(reader.partial)
                with path.open("ab") as handle:
                    handle.write(b"\n")
                [(payload, cost, event)] = reader.read()
                self.assertEqual((payload, cost, event["worker_id"]), (ROUTE, 12, "0"))
                self.assertFalse(reader.partial)
            finally:
                reader.close()

    def test_journal_preserves_partial_tail(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "trials.jsonl"
            path.write_bytes(b'{"id":1}\n{"id":')
            self.assertEqual(run.journal(path, recover=True), [{"id": 1}])
            self.assertEqual(path.read_bytes(), b'{"id":1}\n')
            self.assertEqual([saved.read_bytes() for saved in path.parent.glob("*.partial")], [b'{"id":'])


class ProcessRunnerTests(unittest.TestCase):
    def setUp(self):
        allowed = os.sched_getaffinity(0)
        if len(allowed) < 8:
            self.skipTest("process integration tests require eight allowed CPUs")
        self.allowed = allowed
        self.mask = sorted(allowed)[:8]
        self.addCleanup(os.sched_setaffinity, 0, allowed)
        self.workspace = tempfile.TemporaryDirectory()
        self.addCleanup(self.workspace.cleanup)
        self.root = Path(self.workspace.name)
        self.output = self.root / "evidence"
        self.model = self.root / "tiny.vrp"
        self.model.write_text(MODEL)
        self.case = {"id": "tiny", "group": "test", "stratum": "tiny", "series": None, "start": "cold",
                     "instance": self.model.name, "instance_sha256": run.digest(self.model),
                     "previous": None, "previous_sha256": None, "fleet": "exact", "k": 1,
                     "rounding": True, "deadlines_ms": [300]}
        self.manifest = self.root / "manifest.json"
        self.manifest.write_text(json.dumps({"schema": 1, "phase": "test", "seeds": [41], "cases": [self.case]}))
        self.checker = self.make_checker()
        self.candidate = self.root / "solver"

    def executable(self, path, code):
        path.write_text(f"#!{sys.executable}\n{code}")
        path.chmod(0o755)
        return path

    def make_checker(self, delay=0):
        real_checker = os.environ.get("PARALLEL8_TEST_CHECKER")
        if real_checker and not delay:
            return Path(real_checker).resolve(strict=True)
        return self.executable(self.root / "checker", f"""
import pathlib, sys, time
time.sleep({delay})
raw = pathlib.Path(sys.argv[3]).read_bytes()
expected = {ROUTE!r}
if raw == expected:
    print('verified cost=12 vehicles=1')
else:
    print('rejected test route', file=sys.stderr)
    sys.exit(2)
""")

    def solve_with(self, record, delay=0.0, exit_code=0, checker=None, deadline=300):
        self.executable(self.candidate, f"""
import pathlib, sys, time
pathlib.Path(sys.argv[sys.argv.index('--incumbents') + 1]).write_bytes({record!r})
time.sleep({delay})
sys.exit({exit_code})
""")
        (self.output / "workload").mkdir(parents=True)
        (self.output / "workload" / self.model.name).write_text(MODEL)
        selected_checker = checker or self.checker
        frozen = {"phase": "test", "restarts": 8, "profile": False,
                  "cooperation_base": "independent", "candidate_path": str(self.candidate),
                  "checker_path": str(selected_checker), "checker_sha256": run.digest(selected_checker),
                  "cpu_mask": self.mask}
        block, = run.schedule({"cases": [self.case], "seeds": [41]}, ["I8"], None, None, None, [deadline], 0, False)
        os.sched_setaffinity(0, self.mask)
        return run.run_trial(self.output, frozen, block, 1, "I8", self.case, [])

    def test_external_check_deadline(self):
        row = self.solve_with(HEADER + ROUTE, checker=self.make_checker(delay=2), deadline=200)
        self.assertEqual((row["status"], row["reason"], row["verified"]), ("no_plan", "parent_timeout", []))
        checks = run.journal(self.output / row["check_log_path"])
        self.assertEqual(checks[0]["status"], "late")
        self.assertTrue(checks[0]["checker_parent_killed"])
        self.assertFalse(row["parent_killed"])

    def test_truncated_stream(self):
        row = self.solve_with(HEADER + ROUTE[:-1])
        self.assertEqual((row["status"], row["checker"]["incomplete_streams"]), ("no_plan", 1))
        self.assertEqual(row["checker"]["checks"], 0)

    def test_stale_route_is_fatal(self):
        row = self.solve_with(HEADER + ROUTE.replace(b"2 3", b"2 4"))
        self.assertEqual((row["status"], row["reason"]), ("fatal", "checker_rejected_candidate"))

    def test_bad_cost_is_fatal(self):
        row = self.solve_with(HEADER + ROUTE.replace(b"cost 12", b"cost 10"))
        self.assertEqual((row["status"], row["reason"]), ("fatal", "checker_rejected_candidate"))
        self.assertIsNone(row["best_cost"])

    def test_exit_five_invalidates_earlier_verified_route(self):
        row = self.solve_with(HEADER + ROUTE, delay=0.15, exit_code=5)
        self.assertEqual((row["status"], row["reason"], row["verified"]), ("fatal", "worker_0_exit_5", []))
        checks = run.journal(self.output / row["check_log_path"])
        self.assertEqual(checks[0]["status"], "verified")
        self.assertTrue((self.output / checks[0]["route_path"]).exists())

    def test_parent_timeout_keeps_earlier_verified_route(self):
        row = self.solve_with(HEADER + ROUTE, delay=2)
        self.assertEqual((row["status"], row["reason"], row["best_cost"]), ("feasible", "parent_timeout", 12))
        self.assertTrue(row["parent_killed"])
        self.assertEqual(row["workers"][0]["exit_code"], -9)
        self.assertLess(row["first_verified_ms"], row["deadline_ms"])

    def test_incomplete_block_is_repeated(self):
        args = run.options(["--manifest", str(self.manifest), "--output", str(self.output),
                            "--reference", sys.executable, "--candidate", sys.executable])
        calls = []

        def record(output, frozen, block, attempt, arm, case, stat_paths):
            calls.append((attempt, arm))
            if len(calls) == 1:
                run.INTERRUPTED = True
            return {"trial_id": run.trial_id(block, attempt, arm), "status": "no_plan"}

        with patch.object(run, "run_trial", side_effect=record), patch.object(run, "compiler", return_value=None):
            try:
                with self.assertRaises(KeyboardInterrupt):
                    run.run_campaign(args)
            finally:
                run.INTERRUPTED = False
                os.sched_setaffinity(0, self.allowed)
            args.resume = True
            run.run_campaign(args)
        self.assertEqual([attempt for attempt, arm in calls], [1, 2, 2])
        self.assertEqual(calls[0][1], calls[1][1])
        self.assertEqual(len(run.journal(self.output / "trials.jsonl")), 3)
        ledger = run.journal(self.output / "ledger.jsonl")
        events = [(row["event"], row.get("block_attempt")) for row in ledger]
        self.assertEqual(events, [("block_begin", 1), ("resume", None), ("block_begin", 2), ("block_end", 2)])


if __name__ == "__main__":
    unittest.main()
