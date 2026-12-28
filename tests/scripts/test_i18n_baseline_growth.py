"""Legacy records stay out of the i18n drift baseline.

The baseline is a ratchet that --update-baseline re-records wholesale, so a
branch that merges main and refreshes it records every legacy.<hash> literal
it touched. These fixtures pin the two guards: the static growth check fails
on an added legacy entry (and on nothing else), and --update-baseline leaves
new legacy entries out while keeping the ones the base already recorded.
"""

import unittest

from scripts import check_i18n_baseline_growth as growth
from scripts import check_i18n_drift as drift


def baseline(**buckets):
    return {"format": 1, "locales": {"zh-CN": {k: list(v) for k, v in buckets.items()}}}


MAIN = baseline(missing=["command.cat.option.help"], extra=["legacy.00000000000000aa"])


class GrowthCheckTests(unittest.TestCase):
    def test_own_new_keys_may_be_recorded(self):
        new = baseline(missing=["command.cat.option.help", "command.xxd.error.cannot_seek"],
                       placeholder_mismatch=["command.xxd.error.cannot_open"],
                       extra=["legacy.00000000000000aa"])
        self.assertEqual(growth.added_legacy(MAIN, new), [])

    def test_an_added_legacy_entry_fails_in_any_bucket(self):
        for bucket in ("extra", "missing"):
            new = baseline(missing=["command.cat.option.help"],
                           extra=["legacy.00000000000000aa"])
            new["locales"]["zh-CN"].setdefault(bucket, []).append("legacy.00000000000000bb")
            self.assertEqual(growth.added_legacy(MAIN, new),
                             [("zh-CN", bucket, "legacy.00000000000000bb")])

    def test_shrinking_is_fine(self):
        self.assertEqual(growth.added_legacy(MAIN, baseline()), [])

    def test_a_legacy_entry_already_on_main_is_not_growth(self):
        self.assertEqual(growth.added_legacy(MAIN, MAIN), [])


class UpdateBaselineTests(unittest.TestCase):
    def test_new_legacy_entries_are_left_out_and_old_ones_kept(self):
        previous = MAIN["locales"]
        current = {"zh-CN": {
            "missing": ["command.cat.option.help", "command.file.usage"],
            "extra": ["legacy.00000000000000aa", "legacy.00000000000000cc"],
        }}
        dropped = drift.keep_out_new_legacy(previous, current)
        self.assertEqual(dropped, [("zh-CN", "extra", "legacy.00000000000000cc")])
        self.assertEqual(current["zh-CN"]["extra"], ["legacy.00000000000000aa"])
        self.assertEqual(current["zh-CN"]["missing"],
                         ["command.cat.option.help", "command.file.usage"])

    def test_a_bucket_left_empty_is_removed(self):
        current = {"zh-CN": {"extra": ["legacy.00000000000000dd"]}}
        drift.keep_out_new_legacy({}, current)
        self.assertEqual(current, {"zh-CN": {}})


if __name__ == "__main__":
    unittest.main()
