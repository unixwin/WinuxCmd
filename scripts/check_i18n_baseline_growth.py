#!/usr/bin/env python3
"""Keep legacy.<hash> records out of the i18n drift baseline.

scripts/i18n-drift-baseline.json is a ratchet: check_i18n_drift.py fails a
change only when drift grows beyond it, and --update-baseline re-records
whatever drift a run measures. That makes the baseline easy to grow by
accident: a branch that merges main and re-runs --update-baseline records
every key it touched, including legacy.<hash> records that a port absorbed
or retired.

The captain's ruling on the baseline (2026-12-08, narrowed 2026-12-23):

* A change MAY record its own new command.* keys (missing or
  placeholder_mismatch) while their catalog batch is pending. The PR body
  discloses each one.
* A change MUST NOT add legacy.<hash> entries in any bucket. A retired or
  absorbed legacy literal is removed from the catalog through a
  winuxcmd-i18n PR, never recorded here.

This static check compares the baseline in a change with the base
revision's and fails on any legacy.<hash> entry the change adds. Shrinking
is always fine (resolved drift).
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

LEGACY_PREFIX = "legacy."


def entries(payload: dict) -> set[tuple[str, str, str]]:
    """(locale, bucket, item) for every recorded drift item."""
    out = set()
    for locale, buckets in payload.get("locales", {}).items():
        for bucket, items in buckets.items():
            for item in items:
                out.add((locale, bucket, str(item)))
    return out


def is_legacy(item: str) -> bool:
    return item.startswith(LEGACY_PREFIX)


def added_legacy(old: dict, new: dict) -> list[tuple[str, str, str]]:
    """legacy.<hash> entries present in new and absent from old."""
    return sorted(e for e in entries(new) - entries(old) if is_legacy(e[2]))


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print("usage: check_i18n_baseline_growth.py OLD_BASELINE NEW_BASELINE")
        return 2
    old = json.loads(Path(argv[1]).read_text(encoding="utf-8"))
    new = json.loads(Path(argv[2]).read_text(encoding="utf-8"))
    added = added_legacy(old, new)
    grown = len(entries(new) - entries(old))
    if added:
        for locale, bucket, item in added:
            print(f"{locale}: legacy entry added to the drift baseline ({bucket}): {item}")
        print(f"{len(added)} legacy.<hash> entr{'y' if len(added) == 1 else 'ies'} added to "
              "scripts/i18n-drift-baseline.json. Legacy records never go into the "
              "baseline: drop them from the file (take the base revision's lines) "
              "and retire the keys through a winuxcmd-i18n PR.")
        return 1
    print(f"i18n baseline growth OK: {grown} new entr{'y' if grown == 1 else 'ies'}, "
          "none legacy.<hash>")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
