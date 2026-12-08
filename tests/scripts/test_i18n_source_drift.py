"""The source_changed bucket closes a hole the structural buckets cannot see.

A translation is written from one English sentence. If the sentence is later
rewritten without touching its placeholders, the key exists on both sides, the
placeholder sets match and no option token moved, so catalog_drift reports
nothing - the gate stays green while the product shows text the code no longer
says. The expected source text therefore has to be anchored on this side, and
these fixtures pin that anchor: a truncated hash per key, a failure when a
recorded key's source no longer hashes the same, and a failure when a source
key was never recorded at all.
"""

import json
import tempfile
import unittest
from pathlib import Path

from scripts import check_i18n_drift as drift
from scripts import i18n_batch as batch


def catalog(messages):
    return {"schema": 1, "locale": "en-US", "messages": dict(messages)}


OLD = catalog({
    "command.sample.description": "Remove each FILE.",
    "command.sample.option.force": "ignore missing files",
})

# Same key, same placeholders, one word changed: exactly the rewrite the
# structural buckets are blind to.
NEW = catalog({
    "command.sample.description": "Delete each FILE.",
    "command.sample.option.force": "ignore missing files",
})

TRANSLATED = catalog({
    "command.sample.description": "删除每个 FILE。",
    "command.sample.option.force": "忽略缺失的文件",
})


class SourceChangedTests(unittest.TestCase):
    def setUp(self):
        self.recorded = drift.source_hash_index(OLD)

    def test_structural_buckets_are_green_on_a_rewritten_source(self):
        # This is the defect: the old gate has nothing to compare the English
        # sentence against and reports no drift.
        self.assertEqual(drift.catalog_drift(batch, NEW, TRANSLATED), {})

    def test_the_new_bucket_catches_the_same_rewrite(self):
        changed, unrecorded = drift.source_drift(NEW, self.recorded)
        self.assertEqual(unrecorded, [])
        self.assertEqual(len(changed), 1, changed)
        report = changed[0]
        self.assertIn("command.sample.description", report)
        self.assertIn(self.recorded["command.sample.description"], report)
        self.assertIn(drift.source_hash("Delete each FILE."), report)
        self.assertIn("Delete each FILE.", report)

    def test_unchanged_source_passes(self):
        self.assertEqual(drift.source_drift(OLD, self.recorded), ([], []))

    def test_recording_again_accepts_the_change(self):
        with tempfile.TemporaryDirectory(prefix="winux-i18n-hashes-") as name:
            path = Path(name) / "i18n-source-hashes.json"
            self.assertEqual(drift.write_source_hashes(path, NEW), 2)
            payload = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(payload["hash"], f"sha256-{drift.HASH_LENGTH}")
            self.assertIn("source_changed", payload["note"])
            self.assertEqual(drift.source_drift(NEW, payload["keys"]), ([], []))

    def test_an_unrecorded_source_key_fails_the_gate(self):
        changed, unrecorded = drift.source_drift(NEW, {})
        self.assertEqual(changed, [])
        self.assertEqual(unrecorded, ["command.sample.description",
                                      "command.sample.option.force"])

    def test_long_text_is_reported_by_hash_without_a_quote(self):
        long_old = catalog({"command.sample.description": "a " * 100})
        long_new = catalog({"command.sample.description": "b " * 100})
        changed, _ = drift.source_drift(long_new, drift.source_hash_index(long_old))
        self.assertEqual(len(changed), 1)
        self.assertNotIn('"', changed[0])
        self.assertIn("recorded ", changed[0])


if __name__ == "__main__":
    unittest.main()
