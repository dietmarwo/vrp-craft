import csv
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import report


def trial(arm, cost=None, **overrides):
    row = dict(trial_id=arm, arm=arm, day="d1", case_id="case", group="tight",
               start="cold", exact=False, seed=1, deadline_ms=1000, threads=1,
               repeat=0, first_ms=120.0 if cost is not None else None,
               first_cost=cost, cost=cost, invalid=0, late=0,
               status="feasible" if cost is not None else "no_feasible",
               exit=0 if cost is not None else 3, iterations=4,
               best_ms=120.0 if cost is not None else None, improved_ms=None,
               packing_passes=0, peak_rss_kb=2048, cpu_s=.8, elapsed_ms=990.0)
    row.update(overrides)
    return row


class ReportTests(unittest.TestCase):
    def test_pairs_use_seed_repeat_fleet_start_case_and_day(self):
        rows = [
            trial("C", 110, trial_id="rescue", reference_cost=100),
            trial("B", trial_id="baseline-miss"),
            trial("A", 100, trial_id="original"),
            trial("C", trial_id="loss", seed=2),
            trial("B", 100, trial_id="baseline-plan", seed=2),
            trial("A", 100, trial_id="original2", seed=2),
            trial("C", 95, trial_id="unpaired", repeat=1),
            trial("B", 100, trial_id="other-day", day="d2", repeat=1),
            trial("B", 100, trial_id="other-case", case_id="alternate", repeat=1),
            trial("B", 100, trial_id="warm", start="warm", repeat=1),
            trial("B", 100, trial_id="exact", exact=True, repeat=1),
            trial("B", 100, trial_id="eight", threads=8, repeat=1),
            trial("B", 100, trial_id="late", deadline_ms=5000, repeat=1),
        ]
        primary, coverage, *_rest, diagnostics = report.analyze(rows)
        self.assertEqual(primary[0][1:8], (2, 1, 0, 1, 1, 0, "0"))
        self.assertEqual(next(row for row in coverage if row[1] == "C vs B" and row[2])[-4:],
                         (0, 1, 1, 0))
        c_vs_b = [row for row in diagnostics if row.get("comparator") == "B"]
        self.assertEqual([(r["kind"], r["trial_id"]) for r in c_vs_b],
                         [("rescue", "rescue"), ("coverage_loss", "loss")])
        self.assertEqual(c_vs_b[0]["reference_saving_pct"], -10.0)

    def test_common_successes_zero_cost_and_three_arm_sensitivity(self):
        rows = [
            trial("A", 0), trial("B", 0), trial("C", 1, first_cost=2),
            trial("A", seed=2), trial("B", 100, seed=2), trial("C", 110, seed=2),
        ]
        _primary, _coverage, _arms, _misses, costs, *_other = report.analyze(rows)
        pair = [row for row in costs if row[1] == "C vs B" and row[3] == "final"]
        self.assertEqual(pair[0][4:11], (2, "0/0/2", "55.5 / 50", "-10 / -10", "10",
                                       "1 / -1 / 1", "Review"))
        self.assertEqual(pair[1][4:11], (1, "0/0/1", "1 / 0", "— / —", "—",
                                       "1 / -1 / 1", "—"))

    def test_primary_weights_days_then_seeds(self):
        pairs = []
        for rep in range(10):
            pairs.append((trial("C", 100, repeat=rep), trial("B", repeat=rep)))
        pairs.append((trial("C", seed=2), trial("B", 100, seed=2)))
        pairs.append((trial("C", 100, day="d2"), trial("B", day="d2")))
        self.assertEqual(report.coverage_interval(pairs), (2, 50, 0, 100))

    def test_censored_latency_retains_end_of_deadline_misses(self):
        rows = [trial("P0", 100), trial("P0"), trial("P0", 100)]
        self.assertEqual(report.latency([120.0, None, 140.0], rows), (1, 420, 130, 139))

    def test_publication_preserves_external_cutoff_and_normal_exit_observation(self):
        rows = [
            trial("P0", 95, first_cost=100, improved_ms=1000, normal_exit_available=False),
            trial("P1", 90, first_cost=100, improved_ms=700, normal_exit_available=True),
            trial("P2", 90, first_cost=100, improved_ms=800, normal_exit_available=True),
            trial("P3", 90, first_cost=100, improved_ms=850, normal_exit_available=True),
        ]
        *_leading, publication, paired, diagnostics = report.analyze(rows)
        self.assertEqual(publication[0][2], "0/1 (0%)")
        self.assertEqual([row[-1] for row in paired], ["300", "200", "150"])
        self.assertEqual([r["kind"] for r in diagnostics], ["improvement_rescue"] * 3)
        self.assertEqual(report.arm_line("timing", "P0", rows[:1])[3], 0)

    def test_impossible_controls_are_excluded_from_feasible_day_misses(self):
        rows = [
            *(trial(arm) for arm in report.PACKING),
            trial("A", group="impossible", status="proven_infeasible", exit=4,
                  expected_proof=True),
            trial("B", group="impossible", status="proven_infeasible", exit=4,
                  expected_proof=False),
            trial("C", group="impossible", status="no_feasible", invalid=1),
        ]
        markdown, diagnostics = report.render(rows)
        self.assertIn("1/1 | 1/1", markdown)
        self.assertEqual({(row["kind"], row["group"]) for row in diagnostics},
                         {("all_arms_missed", "tight"), ("unexpected_proof", "impossible"),
                          ("invalid_output", "impossible")})

    def test_command_writes_reports_and_rejects_duplicate_trial(self):
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            ledger = directory / "trials.jsonl"
            rows = [trial("A"), trial("B"), trial("C", 100)]
            ledger.write_text("".join(json.dumps(row) + "\n" for row in rows), encoding="utf-8")
            subprocess.run([sys.executable, report.__file__, folder], check=True)
            self.assertIn("Primary packing comparison", (directory / "report.md").read_text())
            with (directory / "regressions.csv").open(encoding="utf-8", newline="") as handle:
                self.assertEqual([row["kind"] for row in csv.DictReader(handle)], ["rescue", "rescue"])
            with ledger.open("a", encoding="utf-8") as handle:
                handle.write(json.dumps(rows[0]) + "\n")
            with self.assertRaisesRegex(ValueError, "trials.jsonl:4: duplicate trial ID"):
                report.read_trials(ledger)

    def test_refuses_scoring_a_late_first_plan(self):
        with tempfile.TemporaryDirectory() as folder:
            ledger = Path(folder) / "trials.jsonl"
            ledger.write_text(json.dumps(trial("C", 100, first_ms=1000)) + "\n")
            with self.assertRaisesRegex(ValueError, "requires a timely external verification"):
                report.read_trials(ledger)


if __name__ == "__main__":
    unittest.main()
