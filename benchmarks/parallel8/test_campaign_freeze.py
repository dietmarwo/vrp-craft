import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import campaign


class FrozenComparison(unittest.TestCase):
    def setUp(self):
        sandbox = tempfile.TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name)
        (self.root / "bin").mkdir()
        manifest = self.root / "inputs/qualification/manifest.json"
        manifest.parent.mkdir(parents=True)
        manifest.write_text("{}")
        self.manifest = manifest
        bins = campaign.binaries(self.root)
        for name, path in bins.items():
            path.write_text(name)
        sources = {"src/main.rs": "native", "tests/replay.rs": "replay"}
        mock = patch.object(campaign, "sources", return_value=sources)
        mock.start()
        self.addCleanup(mock.stop)
        campaign.write_new(self.root / "build.json", {
            "reference_revision": campaign.PIN, "solver_sources": {"src/main.rs": "native"},
            "binary_sha256": {name: campaign.sha(path) for name, path in bins.items()}})
        self.frozen = campaign.protocol(self.root, "I8", "0-7", "independent")
        campaign.write_new(self.root / "freeze.json", self.frozen)

    def test_schedule_and_exclusive_seal(self):
        protocol = campaign.verify(self.root)
        self.assertEqual(protocol["arms"], ["P8", "I8"])
        self.assertEqual(protocol["planned_trials"], 2160)
        alternate = campaign.protocol(self.root, "D8", "0-7", "independent")
        self.assertEqual(alternate["protocol"]["planned_trials"], 3240)
        with self.assertRaises(FileExistsError):
            campaign.write_new(self.root / "freeze.json", alternate)

    def test_artifact_mutation(self):
        self.manifest.write_text('{"mutated": true}')
        with self.assertRaisesRegex(ValueError, "freeze mismatch"):
            campaign.verify(self.root)
        self.manifest.write_text("{}")
        (self.root / "bin/native").write_bytes(b"replacement")
        with self.assertRaisesRegex(ValueError, "binary native"):
            campaign.verify(self.root)

    def test_reject_unbuilt_code(self):
        with patch.object(campaign, "sources", return_value={"src/main.rs": "changed"}):
            with self.assertRaisesRegex(ValueError, "solver source"):
                campaign.verify(self.root)

    def test_reject_protocol_change(self):
        path = self.root / "freeze.json"
        self.frozen["protocol"]["seeds"] = [99]
        path.write_text(json.dumps(self.frozen))
        with self.assertRaisesRegex(ValueError, "freeze mismatch"):
            campaign.verify(self.root)


if __name__ == "__main__":
    unittest.main()
