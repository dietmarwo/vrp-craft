import json
from pathlib import Path
import tempfile
import unittest

from import_days import build, validate_index

PROJECT=Path(__file__).resolve().parents[2]


def row(date="2025-04-04"):
    return dict(case_id="west-"+date,partition="train",fleet_policy="at-most",fleet=4,
                family="west",date=date,series="west-week14",base_day=date,stratum="recurring",
                instance="today.vrp",dispatch_cutoff=date+"T07:00:00+01:00",input_as_of=date+"T06:50:00+01:00")


class HistoricalManifestTest(unittest.TestCase):
    def test_import_pinned_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            (root/"today.vrp").write_bytes((PROJECT/"vendor/ails-java/data/E-n22-k4.vrp").read_bytes())
            source=root/"days.json"
            source.write_text(json.dumps(dict(schema=1,timezone="Europe/Berlin",cost_unit="metres",days=[row()])))
            build(source,"train",root/"out")
            out=json.loads((root/"out/manifest.json").read_text())
            self.assertFalse(out["synthetic"])
            self.assertEqual(out["days"][0]["customers"],21)

    def test_historical_previous_route_checked_against_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            data=("NAME : tiny\nTYPE : CVRP\nDIMENSION : 3\nEDGE_WEIGHT_TYPE : EUC_2D\n"
                  "CAPACITY : 9\nNODE_COORD_SECTION\n10 0 0\n11 1 0\n12 2 0\n"
                  "DEMAND_SECTION\n10 0\n11 1\n12 2\nDEPOT_SECTION\n10\n-1\nEOF\n")
            (root/"today.vrp").write_text(data)
            (root/"yesterday.vrp").write_text(data)
            (root/"prior.routes").write_text("AILS-ROUTES 1 external-ids\nroute 1 11 12\ncost 4\n")
            r=row()
            r.update(previous="prior.routes",previous_case_id="yesterday",previous_date="2025-04-03",
                     previous_available_at="2025-04-03T16:00:00+01:00",previous_instance="yesterday.vrp",
                     previous_fleet=4,previous_fleet_policy="at-most")
            source=root/"days.json"
            source.write_text(json.dumps(dict(schema=1,timezone="Europe/Berlin",cost_unit="metres",days=[r])))
            build(source,"train",root/"out")
            out=json.loads((root/"out/manifest.json").read_text())
            self.assertEqual(out["history"][0]["case_id"],r["previous_case_id"])
            self.assertEqual(out["history"][0]["sha256"],out["days"][0]["previous_sha256"])
            (root/"prior.routes").write_text("AILS-ROUTES 1 external-ids\nroute 1 11 12\ncost 1\n")
            with self.assertRaises(ValueError):
                build(source,"train",root/"invalid")

    def test_reject_post_dispatch_and_split_leakage(self):
        a,b=row(),row("2025-04-05")
        b.update(partition="selection",base_day=a["base_day"])
        index=dict(schema=1,timezone="Europe/Berlin",cost_unit="metres",days=[a,b])
        with self.assertRaises(ValueError):
            validate_index(index)
        b["base_day"]=b["date"]
        b["previous"]="prior.routes"
        b["previous_date"]="2025-04-04"
        b["previous_available_at"]="2025-04-06T15:00:00+01:00"
        with self.assertRaises(ValueError):
            validate_index(index)


if __name__=="__main__":
    unittest.main()
