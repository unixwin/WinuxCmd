"""Regression tests for the product dashboard; synthetic captures, not port evidence."""

import csv
import importlib.util
import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from unittest.mock import patch
from pathlib import Path

from product_faces import load_baseline, summarize


class ProductFacesTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        self.path = Path(self.scratch.name) / "faces.tsv"
        self.ledger = [{"cmd": "x", "id": "x01", "mode": "strict", "note": ""}]

    def write(self, product="green", p_rc="0", g_rc="0", out="yes", mode="strict",
              reason="stdout/status mismatch"):
        self.ledger[0]["mode"] = mode
        with self.path.open("w", newline="", encoding="utf-8") as stream:
            csv.writer(stream, delimiter="\t").writerow(
                ["x", "x01", mode, "green", product, "0", p_rc, g_rc, out, reason])

    def baseline(self, **overrides):
        row = dict(corpus="cases", command="x", id="x01", mode="strict", reason="Known help interception.")
        row.update(overrides)
        path = Path(self.scratch.name) / "baseline.json"
        path.write_text(json.dumps({"format": 1, "rows": [row]}), encoding="utf-8")
        return path

    def test_known_red_is_not_counted_as_pass(self):
        self.write(product="red", out="no")
        details = []
        label, errors = summarize(self.path, self.ledger, required=True,
                                  baseline=self.baseline(), details=details)
        self.assertEqual(errors, [])
        self.assertIn("product: 0/1; known-red=1", label)
        self.assertIn("Known help interception.", details[0])

    def test_removing_baseline_row_is_new_red(self):
        self.write(product="red", out="no")
        baseline = self.baseline(id="another-row", command="another-command")
        label, errors = summarize(self.path, self.ledger, baseline=baseline)
        self.assertIn("new-red=1", label)
        self.assertIn("NEW product RED", errors[0])

    def test_resolved_baseline_must_shrink(self):
        self.write()
        label, errors = summarize(self.path, self.ledger, baseline=self.baseline())
        self.assertIn("resolved=1", label)
        self.assertIn("remove it from the baseline", errors[0])

    def test_baseline_cannot_exempt_missing_product(self):
        baseline = self.baseline()
        self.write(product="not-run")
        self.assertTrue(summarize(self.path, self.ledger, required=True, baseline=baseline)[1])
        self.path.unlink()
        self.assertTrue(summarize(self.path, self.ledger, required=True, baseline=baseline)[1])

    def test_baseline_cannot_exempt_bad_evidence(self):
        baseline = self.baseline()
        for overrides in ({"p_rc": "MISSING"}, {"g_rc": "MISSING"},
                          {"reason": "incomplete capture"}, {"reason": "landing leak"},
                          {"product": "excluded"}):
            args = dict(product="red", out="no")
            args.update(overrides)
            self.write(**args)
            self.assertTrue(summarize(self.path, self.ledger, baseline=baseline)[1])

    def test_baseline_is_scoped_by_corpus_and_command(self):
        self.write()
        self.assertEqual(summarize(self.path, self.ledger, baseline=self.baseline(command="other"))[1], [])
        self.assertEqual(summarize(self.path, self.ledger, baseline=self.baseline(corpus="cases-posix"))[1], [])

    def test_mode_change_or_missing_row_does_not_hide_debt(self):
        self.write(mode="win", product="excluded")
        self.assertTrue(summarize(self.path, self.ledger, required=True, baseline=self.baseline())[1])
        self.write()
        self.assertTrue(summarize(self.path, self.ledger, required=True,
                                  baseline=self.baseline(id="removed-row"))[1])

    def test_malformed_or_missing_baseline_fails_closed(self):
        self.write()
        path = self.baseline(reason="")
        self.assertTrue(summarize(self.path, self.ledger, baseline=path)[1])
        path.unlink()
        self.assertTrue(summarize(self.path, self.ledger, baseline=path)[1])

    def test_duplicate_baseline_row_is_rejected(self):
        path = self.baseline()
        doc = json.loads(path.read_text(encoding="utf-8"))
        doc["rows"] *= 2
        path.write_text(json.dumps(doc), encoding="utf-8")
        with self.assertRaises(ValueError):
            load_baseline(path)

    def test_skipped_baseline_is_unverified_not_resolved(self):
        self.write(product="skipped")
        self.ledger[0]["note"] = "skipped(no-symlink-privilege)"
        details = []
        _, errors = summarize(self.path, self.ledger, required=True,
                              baseline=self.baseline(), details=details)
        self.assertEqual(errors, [])
        self.assertIn("BASELINE UNVERIFIED", details[0])

    def test_matrix_ratchet_and_require_product(self):
        spec = importlib.util.spec_from_file_location(
            "matrix_summary", Path(__file__).with_name("matrix-summary.py"))
        matrix = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(matrix)
        root = Path(self.scratch.name) / "artifacts"
        shard = root / "x-shard"
        shard.mkdir(parents=True)
        self.path = shard / "faces.tsv"
        (shard / "ledger.tsv").write_text(
            "x|x01|strict|rc(r/g/c)=0/0/0|out(r=g:yes r=c:no)|\n", encoding="utf-8")
        self.write(product="red", out="no")
        baseline = self.baseline()
        args = ["matrix-summary.py", str(root), "--require-product",
                "--product-baseline", str(baseline)]
        def run():
            output = io.StringIO()
            with patch.object(matrix, "table_stems", side_effect=lambda d: {"x"} if d == "cases" else set()):
                with redirect_stdout(output):
                    rc = matrix.main(args)
            return rc, output.getvalue()
        rc, text = run()
        self.assertEqual(rc, 0)
        self.assertIn("product: 0/1; known-red=1", text)
        self.assertIn("KNOWN PRODUCT RED x/x01: Known help interception.", text)
        self.assertIn("## VERDICT: GREEN", text)
        self.write()
        rc, text = run()
        self.assertEqual(rc, 1)
        self.assertIn("RESOLVED product baseline row", text)
        self.write(product="not-run")
        self.assertEqual(run()[0], 1)
        self.path.unlink()
        rc, text = run()
        self.assertEqual(rc, 1)
        self.assertIn("no faces.tsv artifact", text)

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
