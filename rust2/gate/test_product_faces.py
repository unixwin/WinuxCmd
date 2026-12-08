"""Regression tests for the product dashboard; synthetic captures, not port evidence."""

import csv
import tempfile
import unittest
from pathlib import Path

from product_faces import summarize


class ProductFacesTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        self.path = Path(self.scratch.name) / "faces.tsv"
        self.ledger = [{"cmd": "x", "id": "x01", "mode": "strict", "note": ""}]

    def write(self, product="green", p_rc="0", g_rc="0", out="yes", mode="strict"):
        self.ledger[0]["mode"] = mode
        with self.path.open("w", newline="", encoding="utf-8") as stream:
            csv.writer(stream, delimiter="\t").writerow(
                ["x", "x01", mode, "green", product, "0", p_rc, g_rc, out, ""])

    def test_green(self):
        self.write()
        label, errors = summarize(self.path, self.ledger, required=True)
        self.assertIn("product: 1/1", label)
        self.assertEqual(errors, [])

    def test_green_label_cannot_hide_different_bytes_or_status(self):
        for overrides in ({"out": "no"}, {"p_rc": "1"}, {"p_rc": "MISSING"}):
            self.write(**overrides)
            self.assertTrue(summarize(self.path, self.ledger, required=True)[1])

    def test_red_cannot_be_hidden_by_equal_fields(self):
        self.write(product="red", mode="exit")
        self.assertTrue(summarize(self.path, self.ledger)[1])

    def test_posix_product_failure_is_never_pending(self):
        self.write(product="red", out="no", mode="posix")
        self.ledger[0]["note"] = "posix-pending"
        self.assertTrue(summarize(self.path, self.ledger)[1])

    def test_legacy_artifact_is_not_run(self):
        self.assertEqual(summarize(self.path, self.ledger), ("product: not run", []))
        self.assertTrue(summarize(self.path, self.ledger, required=True)[1])

    def test_disabled_or_missing_product_is_not_run(self):
        self.write(product="not-run")
        label, errors = summarize(self.path, self.ledger, required=True)
        self.assertIn("product: not run", label)
        self.assertTrue(errors)

    def test_missing_or_duplicate_row_is_an_error(self):
        self.write()
        self.assertTrue(summarize(self.path, self.ledger * 2)[1])
        with self.path.open("a", encoding="utf-8") as stream:
            stream.write(self.path.read_text(encoding="utf-8"))
        self.assertTrue(summarize(self.path, self.ledger)[1])

    def test_skips_require_driver_evidence(self):
        self.write(product="skipped")
        self.assertTrue(summarize(self.path, self.ledger)[1])
        self.ledger[0]["note"] = "skipped(no-symlink-privilege)"
        label, errors = summarize(self.path, self.ledger, required=True)
        self.assertIn("skipped=1", label)
        self.assertIn("product: not run", label)
        self.assertEqual(errors, [])

    def test_gnu_row_cannot_be_excluded(self):
        self.write(product="excluded")
        self.assertTrue(summarize(self.path, self.ledger)[1])

    def test_win_row_has_no_gnu_contract(self):
        self.write(mode="win", product="excluded")
        label, errors = summarize(self.path, self.ledger, required=True)
        self.assertIn("product: not run", label)
        self.assertIn("excluded=1", label)
        self.assertEqual(errors, [])

    def test_statuses_must_match_original_ledger(self):
        self.write()
        self.ledger[0]["c_rc"] = "1"
        self.assertTrue(summarize(self.path, self.ledger)[1])

    def test_malformed_row_is_red(self):
        self.path.write_text("x\tx01\tstrict\n", encoding="utf-8")
        self.assertTrue(summarize(self.path, self.ledger)[1])

    def test_exit_ignores_stdout_but_not_status(self):
        self.write(mode="exit", out="no")
        self.assertEqual(summarize(self.path, self.ledger)[1], [])
        self.write(mode="exit", p_rc="1")
        self.assertTrue(summarize(self.path, self.ledger)[1])


if __name__ == "__main__":
    unittest.main()
