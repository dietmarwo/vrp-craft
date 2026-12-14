import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from cases import DEVELOPMENT, TIMING, create_workload, digest, slack_bounds, validate_manifest


# The three size cells exercise the qualification design on tiny test-only days.
TINY_SIZES = ((12, 3), (15, 4), (18, 5))


class CaseTests(unittest.TestCase):
    def test_qualification_shape_and_reproducibility(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            paths = [create_workload(root / name, "qualification", seed, sizes=TINY_SIZES)
                     for name, seed in (("first", 19), ("second", 19), ("different", 20))]
            first, second, different = [validate_manifest(path, sizes=TINY_SIZES) for path in paths]
            self.assertEqual(first, second)
            self.assertEqual(paths[0].read_bytes(), paths[1].read_bytes())
            self.assertNotEqual(first["cases"][0]["sha256"], different["cases"][0]["sha256"])
            self.assertEqual(len(first["cases"]), 152)
            self.assertEqual(len({row["day"] for row in first["cases"]}), 64)
            warm = [row for row in first["cases"] if row["start"] == "warm"]
            self.assertEqual(len(warm), 24)
            self.assertTrue(all(row["witness"] != row["previous"] for row in warm))
            self.assertTrue(all(row["witness_sha256"] != row["previous_sha256"] for row in warm))
            self.assertEqual(sum(row["group"] == "impossible" for row in first["cases"]), 8)

    def test_mutated_prior_rejected_even_if_hash_and_bytes_match(self):
        with TemporaryDirectory() as tmp:
            path = create_workload(Path(tmp), "qualification", 19, sizes=TINY_SIZES)
            manifest = json.loads(path.read_text())
            warm = next(row for row in manifest["cases"] if row.get("history_kind") == "unchanged")
            prior = path.parent / warm["previous"]
            prior.write_bytes((path.parent / warm["witness"]).read_bytes())
            with self.assertRaisesRegex(ValueError, "hash mismatch"):
                validate_manifest(path, sizes=TINY_SIZES)
            for row in manifest["cases"]:
                if row["previous"] == warm["previous"]:
                    row["previous_sha256"] = digest(prior)
            path.write_text(json.dumps(manifest))
            with self.assertRaisesRegex(ValueError, "duplicate the hidden witness"):
                validate_manifest(path, sizes=TINY_SIZES)

    def test_public_and_timing_imports(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for mode, group, names in (("development", "public", DEVELOPMENT), ("timing", "timing", TIMING)):
                with self.subTest(mode=mode):
                    manifest = validate_manifest(create_workload(root / mode, mode, 19))
                    cases = manifest["cases"]
                    self.assertEqual(tuple(row["day"] for row in cases), names)
                    self.assertEqual([row["k"] for row in cases], [int(name.rsplit("-k", 1)[1]) for name in names])
                    self.assertTrue(all(row["group"] == group and row["start"] == "cold"
                                        and not row["exact"] for row in cases))

    def test_archived_development_histories(self):
        with TemporaryDirectory() as tmp:
            path = create_workload(Path(tmp), "development", 19, recurring=True)
            rows = validate_manifest(path)["cases"]
            self.assertEqual(len(rows), 8)
            self.assertEqual({row.get("history_kind") for row in rows if row["start"] == "warm"},
                             {"unchanged", "perturbed"})
            self.assertEqual({row["exact"] for row in rows if row["start"] == "warm"}, {False, True})

    def test_slack_bounds_round_inward(self):
        self.assertEqual(slack_bounds(19_201, "near-full"), (0, 19))
        self.assertEqual(slack_bounds(19_201, "tight"), (97, 384))
        self.assertEqual(slack_bounds(19_201, "loose"), (2881, 4800))


if __name__ == "__main__":
    unittest.main()
