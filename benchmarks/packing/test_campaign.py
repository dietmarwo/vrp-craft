import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from campaign import verify, summarize, pr, schedule
from problem import Problem


class CampaignTests(unittest.TestCase):
    def test_external_cutoff_and_improvement(self):
        events = [dict(received_ns=ns - 4, verified_ns=ns, valid=valid, cost=cost) for ns,valid,cost in
                  [(100, True, 20), (120, False, 10), (999999, True, 17), (1000000, True, 5)]]
        row = summarize(events, 1)
        self.assertEqual((row["cost"],row["first_cost"],row["late"],row["invalid"]), (17,20,1,1))
        self.assertEqual(row["improved_ms"], 0.999999)
        self.assertIsNone(summarize(events[-1:],1)["cost"])

    def test_repeated_customer_and_objective(self):
        model = Problem((10,25,900),((0,1,2),(1,0,3),(2,3,0)),(0,3,1),4,1,True)
        plan = b"AILS-ROUTES 1 external-ids\nroute 1 25 900\ncost 6\n"
        verify(model, plan, 6)
        for bad in [plan.replace(b'900', b'25'), plan.replace(b'900', b'10'),
                    plan.replace(b'900',b'1000'), plan.replace(b'route 1',b'route 0')]:
            with self.assertRaises(ValueError):
                verify(model, bad, 6)
        with self.assertRaises(ValueError):
            verify(model, plan.replace(b'cost 6',b'cost 7'),7)

    def test_journal_and_split_record(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "events"
            reader = pr.IncumbentReader(path)
            path.write_bytes(b"incumbent iteration=0\nAILS-ROUTES 1 external-ids\nroute 1 2\nco")
            self.assertFalse(list(reader.read()))
            self.assertTrue(reader.partial)
            with path.open("ab") as f:
                f.write(b"st 5\n")
            self.assertEqual(list(reader.read())[0][1],5)
            self.assertFalse(reader.partial)
            reader.close()
            path.write_bytes(b'{"trial_id":0}\n{"tria')
            self.assertEqual(pr.journal(path, recover=True), [{"trial_id":0}])

    def test_grouped_schedule(self):
        cases = [dict(id="case",day="day",start="cold",group="tight",exact=False)]
        args = (cases, "ABC", [1,2,3], [1000,5000], [1,8], 1, 42)
        trials = schedule(*args)
        self.assertEqual(trials,schedule(*args))
        self.assertEqual(len(trials),36)
        for i in range(0,len(trials),3):
            block=trials[i:i+3]
            self.assertEqual({r["arm"] for r in block},set("ABC"))
            self.assertEqual(len({(r["seed"],r["threads"],r["deadline_ms"]) for r in block}),1)
