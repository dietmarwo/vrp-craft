from types import SimpleNamespace
import unittest
from unittest.mock import patch

from choose import select


def fixture():
    rows = [dict(trial_id="fixture", status="no_plan", best_cost=None, first_verified_ms=None, deadline_ms=250)] * 960
    return SimpleNamespace(settings={"phase": "selection", "arms": ["I8", "D8", "H8"]},
                           missing_blocks=set(), workload={"seeds": list(range(42001, 42006))},
                           complete_trials=rows, all_trials=rows)


def comparison(name, saving, lost=0, rescued=0):
    return dict(workload="public-x", stratum="all", deadline_ms=1000, reference="I8",
                candidate=name, pairs=40, cases=8, candidate_only=rescued, reference_only=lost,
                complete_instance_losses=0, joint=40-lost-rescued, percent_mean=saving)


class Selection(unittest.TestCase):
    def test_prefer_coverage_then_cost_then_simplicity(self):
        for d, h, choice in [
            (comparison("D8", 0), comparison("H8", -0.2), "I8"),
            (comparison("D8", 0.1), comparison("H8", 0.1), "D8"),
            (comparison("D8", 0.5, 1), comparison("H8", 0.1), "H8"),
            (comparison("D8", 0.5), comparison("H8", 0, rescued=1), "H8"),
        ]:
            with patch("choose.compare", return_value=([d, h], [], [], [])):
                self.assertEqual(select(fixture())["finalist"], choice)

    def test_forbid_confirmation_or_partial_data(self):
        run = fixture()
        run.settings["phase"] = "qualification"
        with self.assertRaises(ValueError):
            select(run)
        run = fixture()
        run.missing_blocks.add("missing")
        with self.assertRaises(ValueError):
            select(run)


if __name__ == "__main__":
    unittest.main()
