import csv
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest

from audit import read_run
from report import compare, interval, pair_metrics, qualify, report, worker_rows
from test_audit import Evidence


def trial(case, arm, seed, cost, *, status=None, series=None, group="public-x"):
    return dict(trial_id=f"{case}-{arm}-{seed}", block_id=f"{case}-{seed}", seed=seed, arm=arm,
                deadline_ms=1000, best_cost=cost, first_verified_ms=10 if cost is not None else None,
                status=status or ("feasible" if cost is not None else "no_plan"),
                case=dict(id=case, series=series, group=group, stratum="100-249", fleet="at-most", start="cold"))


class PairedTests(unittest.TestCase):
    def test_interrupted_counter_does_not_crash_report(self):
        record = trial("x", "P8", 7, 123)
        record["workers"] = [dict(parent_killed=True, log_fields={"iterations": "10", "repairs": ""},
                                  stream_worker=0, seed=7, exit_code=-9, cpu_seconds=1)]
        worker, = worker_rows(None, record)
        self.assertEqual(worker["process_exit_code"], -9)
        self.assertNotIn("repairs", worker)
        self.assertNotIn("iterations", worker)


    def test_gives_each_instance_one_vote_and_accounts_for_failures(self):
        group = [(trial("a", "I8", seed, 90), trial("a", "P8", seed, 100)) for seed in range(5)]
        group += [(trial("b", "I8", 0, 80), trial("b", "P8", 0, 100)),
                  (trial("b", "I8", 1, None), trial("b", "P8", 1, 100)),
                  (trial("b", "I8", 2, 100), trial("b", "P8", 2, None)),
                  (trial("b", "I8", 3, None, status="fatal"), trial("b", "P8", 3, 100)),
                  (trial("b", "I8", 4, None), trial("b", "P8", 4, None))]
        row, _, _, losses = pair_metrics(group)
        self.assertEqual(row["percent_mean"], 15)
        self.assertEqual((row["joint"], row["candidate_only"], row["reference_only"], row["both_failed"], row["invalid"]),
                         (6, 1, 1, 1, 1))
        self.assertEqual(row["feasibility_mean"], 0)
        self.assertEqual([loss["seed"] for loss in losses], [1])

    def test_identifies_zero_reference_and_clusters_days_by_series(self):
        group = [(trial("a", "D8", 1, 3, series="s"), trial("a", "I8", 1, 0, series="s")),
                 (trial("b", "D8", 1, 10, series="s"), trial("b", "I8", 1, 10, series="s"))]
        result, _, series, _ = pair_metrics(group)
        self.assertEqual((result["zero_reference"], result["absolute_zero_mean"], result["percent_mean"]), (1, -3, 0))
        self.assertEqual(len(series), 1)
        self.assertEqual(result["feasibility_lo"], None)
        self.assertEqual(interval({"a": [1], "b": [3]}), (1, 3))

    def test_does_not_pool_k_and_k_plus_one(self):
        candidates = [trial("a", "F8", 1, 80), trial("a", "I8", 1, 100),
                      trial("b", "F8", 1, 70, group="public-x-k-plus-one"),
                      trial("b", "I8", 1, 100, group="public-x-k-plus-one")]
        rows = {r["workload"]: r for r in compare(candidates)[0] if r["stratum"] == "all"}
        self.assertEqual(rows["public-x"]["percent_mean"], 20)
        self.assertEqual(rows["public-x-k-plus-one"]["percent_mean"], 30)

    def test_support_gate_on_full_population_with_insufficient_pairs(self):
        trials = []
        for case in range(24):
            for seed in range(5):
                for arm, cost in [("P8", 100), ("I8", 95)]:
                    trials.append(trial(case, arm, seed, cost if case < 17 else None))
        paired, _, _, _ = compare(trials)
        run = SimpleNamespace(settings={"phase": "qualification", "arms": ["P8", "I8"]},
                              all_trials=trials, missing_blocks=set())
        gates = qualify(run, paired, [], "I8", True)
        self.assertEqual(gates["I8_vs_P8"]["cost_support"], "inconclusive")
        self.assertFalse(gates["I8_vs_P8"]["qualifies"])

    def test_latency_uses_only_ordinary_recurring_stratum(self):
        run = SimpleNamespace(settings={"phase": "qualification", "arms": ["P8", "I8", "D8"]},
                              all_trials=[], missing_blocks=set())
        metrics = [dict(workload="synthetic", stratum=stratum, fleet="exact", start="warm", deadline_ms=250,
                        arm=arm, capped_first_ms_p95=value)
                   for stratum, a, b in [("recurring", 40, 50), ("all", 250, 250)]
                   for arm, value in [("I8", a), ("D8", b)]]
        latency = qualify(run, [], metrics, "D8", True)["D8_vs_I8"]["latency"]
        self.assertEqual(len(latency), 1)
        self.assertEqual(latency[0]["gate"], "fail")

    def test_reporting_only_completed_attempts(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            data = Evidence(root)
            data.journal([data.trial], [data.entry])
            path = report(read_run(root, allow_incomplete=True), root / "report")
            self.assertIn("0 of 1 paired blocks are complete", path.read_text())
            data.rewrite_trial()
            report(read_run(root), root / "report")
            with (root / "report/summary.csv").open() as stream:
                rows = list(csv.DictReader(stream))
            self.assertEqual({r["feasible"] for r in rows}, {"1"})


if __name__ == "__main__":
    unittest.main()
