import unittest

from report import block_interval, compare, summary


def trial(arm, episode, day, seed, cost, available=True):
    return dict(case_id=f"{episode}-{day}", date=day, series=episode, stratum="recurring",
                fleet_policy="exactly", deadline_ms="1000", seed=seed, arm=arm, start="warm",
                available=available, verified_cost=cost, first_feasible_ms=4 if cost is not None else "",
                first_improvement_ms="", wall_ms=1000, peak_rss_kib=43)


class PairedDispatchTest(unittest.TestCase):
    def test_denominators_dependence_and_unavailable(self):
        rows = []
        values = [("a","d1",1,90,100,True), ("a","d1",2,100,None,True),
                  ("b","d1",1,None,100,True), ("b","d2",1,None,None,True),
                  ("b","d2",2,104,None,False)]
        for ep, day, seed, c, r, enabled in values:
            rows.extend([trial("designed",ep,day,seed,c),trial("tuned",ep,day,seed,r,enabled)])
        records, _ = compare(rows, "designed")
        row = next(r for r in records if r["fleet_policy"]=="all")
        self.assertEqual((row["both"],row["candidate_only"],row["reference_only"],
                          row["neither"],row["unavailable"]),(1,1,1,1,1))
        self.assertEqual(row["percent_mean"],10)
        self.assertIsNone(row["percent_lo"])
        self.assertAlmostEqual(row["feasibility_mean"],-50/3)
        s = next(r for r in summary(rows) if r["arm"]=="tuned")
        self.assertEqual((s["feasible"],s["censored"],s["unavailable"]),(2,2,1))

    def test_zero_reference_absolute_effect_survives(self):
        pairs, _ = compare([trial("designed","a","d",2,2),trial("reuse","a","d",2,0)],"designed")
        self.assertEqual(pairs[0]["zero_reference"],1)
        self.assertIsNone(pairs[0]["percent_mean"])
        self.assertEqual(pairs[0]["absolute_mean"],-2)

    def test_series_bootstrap(self):
        self.assertEqual(block_interval({"a":[10,10],"b":[20]}),(10,20))
        self.assertEqual(block_interval({"a":[5]}),(None,None))


if __name__=="__main__":
    unittest.main()
