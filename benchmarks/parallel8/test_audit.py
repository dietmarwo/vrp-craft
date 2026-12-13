import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from audit import audit, digest, read_run
from run import worker_seeds


MODEL = b"""NAME : audit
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


class Evidence:
    def __init__(self, directory):
        self.root = directory
        directory.joinpath("workload").mkdir()
        directory.joinpath("workload/tiny.vrp").write_bytes(MODEL)
        directory.joinpath("binary").write_bytes(b"pinned binary")
        model_hash = digest(directory / "workload/tiny.vrp")
        self.binary_hash = digest(directory / "binary")
        self.case = dict(id="tiny", group="synthetic", stratum="recurring", start="cold", series="test-series",
                         k=1, fleet="exact", rounding=True, deadlines_ms=[250], instance="tiny.vrp",
                         previous=None, instance_sha256=model_hash, previous_sha256=None)
        self.manifest = dict(schema=1, phase="development", seeds=[17], cases=[self.case])
        self.write("workload/manifest.json", self.manifest)
        self.block = dict(block_id="tiny-250-17", case_id="tiny", deadline_ms=250, seed=17, arms=["P8"],
                          launch_rotation=0, portfolio_rotation=0)
        sources = {"src/main.rs": "c" * 64}
        self.settings = dict(schema=1, manifest_path="workload/manifest.json",
                             manifest_sha256=digest(directory / "workload/manifest.json"), phase="development",
                             arms=["P8"], blocks=[self.block], order_seed=3, rotate_portfolio=False,
                             cpu_mask=list(range(8)), hardware={"cpu_mask": list(range(8))},
                             reference_path="binary", reference_sha256=self.binary_hash,
                             checker_path="binary", checker_sha256=self.binary_hash,
                             candidate_path=None, candidate_sha256=None, source_files=sources,
                             source_sha256=hashlib.sha256(json.dumps(sources, sort_keys=True).encode()).hexdigest())
        self.write("settings.json", self.settings)
        self.trial, self.event, self.entry = self.attempt(1)
        self.journal([self.trial], [self.entry, dict(self.entry, event="block_end")])

    def write(self, name, record):
        self.root.joinpath(name).write_text(json.dumps(record) + "\n")

    def journal(self, trials, ledger):
        for name, rows in (("trials", trials), ("ledger", ledger)):
            (self.root / f"{name}.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows))

    def attempt(self, number):
        trial_id = f"tiny-250-17-a{number:03d}-P8"
        relative = Path("trials") / trial_id
        path = self.root / relative
        (path / "verified").mkdir(parents=True)
        route_name = relative / "verified/000.routes"
        self.root.joinpath(route_name).write_bytes(ROUTE)
        stream_name = relative / "worker-0.events"
        self.root.joinpath(stream_name).write_bytes(b"incumbent iteration=0 elapsed_ms=20.000\n" + ROUTE)
        event = dict(route_path=str(route_name), route_sha256=hashlib.sha256(ROUTE).hexdigest(),
                     claimed_cost=12, cost=12, vehicles=1, stream_worker=0, source_worker=0,
                     visible_ms=25, solver_event={"iteration": "0", "elapsed_ms": "20.000"},
                     check_started_ms=26, verified_ms=28, check_finished_ms=27, check_decided_ms=28,
                     checker_parent_killed=False, stdout="verified cost=12 vehicles=1", stderr="", returncode=0,
                     status="verified", checker_sha256=self.binary_hash)
        log_name = relative / "checks.jsonl"
        self.write(log_name, event)
        workers = []
        for worker, seed in enumerate(worker_seeds(17)):
            stdout, stderr = relative / f"worker-{worker}.stdout", relative / f"worker-{worker}.stderr"
            self.root.joinpath(stdout).write_bytes(ROUTE if worker == 0 else b"")
            self.root.joinpath(stderr).touch()
            workers.append(dict(stream_worker=worker, seed=seed, budget_ms=240, log_fields={}, cpu_seconds=.002,
                                launch_ms=1, observed_exit_ms=35, parent_killed=False, exit_code=0 if worker == 0 else 3,
                                stdout_path=str(stdout), stderr_path=str(stderr), stats_path=None, proof=None,
                                stream_path=str(stream_name) if worker == 0 else None))
        resource = dict(max_solver_threads=8, threads_with_cpu_ticks=8, affinity_verified_threads=8,
                        affinity_verified_checker_threads=1, peak_pss_kb=32, peak_rss_kb=64)
        trial = dict(trial_id=trial_id, block_id=self.block["block_id"], block_attempt=number, phase="development",
                     arm="P8", case=self.case, case_id="tiny", order=1, seed=17, deadline_ms=250,
                     model="workload/tiny.vrp", previous=None, cpu_mask=list(range(8)), worker_seeds=worker_seeds(17),
                     launch_order=list(range(8)), status="feasible", proof=None, reason=None,
                     elapsed_ms=40, shutdown_overrun_ms=0, best_cost=12, first_verified_ms=28, best_verified_ms=28,
                     best_route_path=str(route_name), best_route_sha256=event["route_sha256"],
                     check_log_path=str(log_name), verified=[event], workers=workers,
                     parent_killed=False, parent_killed_processes=0, resource=resource,
                     checker={"checks": 1, "verified_checks": 1, "pending_peak": 1})
        ledger = dict(event="block_begin", block_id=self.block["block_id"], block_attempt=number, arms=["P8"],
                      trial_ids=[trial_id])
        return trial, event, ledger

    def rewrite_trial(self):
        self.journal([self.trial], [self.entry, dict(self.entry, event="block_end")])
        self.write(self.trial["check_log_path"], self.event)


class AuditTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.data = Evidence(self.root)

    def test_checked_route(self):
        result = audit(read_run(self.root))
        self.assertEqual((result["scored_routes"], result["rechecked_routes"]), (1, 1))

    def test_rejects_hash_preserving_stale_records(self):
        self.root.joinpath(self.data.trial["workers"][0]["stream_path"]).write_bytes(b"incumbent iteration=0\n")
        with self.assertRaisesRegex(ValueError, "missing complete records"):
            audit(read_run(self.root))

    def test_rejects_late_score(self):
        self.data.event.update(verified_ms=250, check_decided_ms=250)
        self.data.trial.update(elapsed_ms=251, shutdown_overrun_ms=1, first_verified_ms=250, best_verified_ms=250)
        self.data.rewrite_trial()
        with self.assertRaisesRegex(ValueError, "accepted late route"):
            audit(read_run(self.root))

    def test_rejects_invalid_route_even_when_all_recorded_hashes_match(self):
        invalid = ROUTE.replace(b"2 9", b"2 2")
        self.root.joinpath(self.data.event["route_path"]).write_bytes(invalid)
        self.data.event["route_sha256"] = hashlib.sha256(invalid).hexdigest()
        self.data.trial["best_route_sha256"] = self.data.event["route_sha256"]
        self.data.rewrite_trial()
        with self.assertRaisesRegex(ValueError, "customer served more than once"):
            audit(read_run(self.root))

    def test_fatal_exit_cannot_retain_scored_record(self):
        self.data.trial["workers"][0]["exit_code"] = 5
        self.data.rewrite_trial()
        with self.assertRaisesRegex(ValueError, "solver error did not invalidate"):
            audit(read_run(self.root))

    def test_missing_trial_in_completed_block(self):
        self.data.journal([], [self.data.entry, dict(self.data.entry, event="block_end")])
        with self.assertRaisesRegex(ValueError, "completed block has missing trials"):
            read_run(self.root, allow_incomplete=True)

    def test_interrupted_attempt_is_retained_but_excluded_from_pairs(self):
        old, begin = self.data.trial, self.data.entry
        self.data.journal([old], [begin])
        with self.assertRaisesRegex(ValueError, "incomplete campaign"):
            read_run(self.root)
        self.assertEqual(read_run(self.root, allow_incomplete=True).complete_trials, [])
        new, _, next_begin = self.data.attempt(2)
        resume = {"event": "resume", "previous_interrupted": [{"block_id": begin["block_id"], "block_attempt": 1}]}
        self.data.journal([old, new], [begin, resume, next_begin, dict(next_begin, event="block_end")])
        run = read_run(self.root)
        self.assertEqual(run.all_trials, [old, new])
        self.assertEqual(run.complete_trials, [new])
        self.assertEqual(audit(run)["rechecked_routes"], 2)

    def test_rejects_unsound_proof(self):
        worker = self.data.trial["workers"][0]
        worker.update(exit_code=4, proof="TotalDemand { demand: 5, fleet_capacity: 4 }")
        self.root.joinpath(worker["stderr_path"]).write_text(f"proof={worker['proof']}\n")
        self.data.rewrite_trial()
        with self.assertRaisesRegex(ValueError, "invalid infeasibility proof"):
            audit(read_run(self.root))


if __name__ == "__main__":
    unittest.main()
