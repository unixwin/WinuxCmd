#!/usr/bin/env python3
"""Inverse coverage guard: every shipped rust2 command is scored or exempt.

The existing guard in matrix-summary.py starts from the case tables that exist
and asks whether a shard claims each one. A command that ships with **no table
at all** is invisible to it - absence is not a violation there, it is a blind
spot. On 2026-12-06 that blind spot covered 25 green, mergeable PRs whose own
command had no table, no shard and no corpus, plus 14 more with a corpus but no
table.

This script inverts the question: start from the command set the product
actually ships (`WINUXCMD_RUST2_COMMANDS` in CMakeLists.txt) and require every
name to be either

  * referenced by a case table (`rust2/gate/cases/<name>.tsv`), or
  * listed in `rust2/gate/coverage-exemptions.tsv` with a reason.

Anything else fails, naming the command. The exemption list is reviewable, is
printed with its size on every run, and is expected to shrink.

Exit codes: 0 clean, 1 a shipped command is neither scored nor exempt,
2 the inputs could not be read (treated as a failure, not a skip).
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

GATE = Path(__file__).resolve().parent
REPO = GATE.parent.parent
CMAKELISTS = REPO / "CMakeLists.txt"
CASES = GATE / "cases"
EXEMPTIONS = GATE / "coverage-exemptions.tsv"

SET_RE = re.compile(r'set\(WINUXCMD_RUST2_COMMANDS[ \t\r\n]*"([^"]*)"')


def shipped_commands() -> list[str]:
    text = CMAKELISTS.read_text(encoding="utf-8", errors="replace")
    names = SET_RE.findall(text)
    if len(names) != 1:
        raise SystemExit(
            "expected exactly one WINUXCMD_RUST2_COMMANDS list literal, found %d"
            % len(names)
        )
    cmds = [c for c in names[0].split(";") if c]
    if len(cmds) != len(set(cmds)):
        dupes = sorted({c for c in cmds if cmds.count(c) > 1})
        raise SystemExit("duplicate command(s) in the union: %s" % ", ".join(dupes))
    return cmds


def scored_commands() -> set[str]:
    return {p.stem for p in CASES.glob("*.tsv")}


def exemptions() -> dict[str, str]:
    if not EXEMPTIONS.exists():
        return {}
    out: dict[str, str] = {}
    for lineno, raw in enumerate(EXEMPTIONS.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) < 2 or not parts[1].strip():
            raise SystemExit(
                "%s:%d: expected '<command>\\t<reason>'" % (EXEMPTIONS.name, lineno)
            )
        cmd, reason = parts[0].strip(), parts[1].strip()
        if cmd in out:
            raise SystemExit("%s:%d: duplicate exemption for %s"
                             % (EXEMPTIONS.name, lineno, cmd))
        out[cmd] = reason
    return out


def main() -> int:
    try:
        shipped = shipped_commands()
        scored = scored_commands()
        exempt = exemptions()
    except (OSError, SystemExit) as exc:
        print("coverage check could not run: %s" % exc, file=sys.stderr)
        return 2

    missing = [c for c in shipped if c not in scored and c not in exempt]
    stale = sorted(c for c in exempt if c not in shipped)
    redundant = sorted(c for c in exempt if c in scored)

    print("shipped rust2 commands: %d" % len(shipped))
    print("scored by a case table: %d" % len([c for c in shipped if c in scored]))
    print("exempt with a reason:   %d" % len([c for c in shipped if c in exempt]))
    if exempt:
        print("exemption list (must shrink):")
        for cmd in sorted(exempt):
            print("  %-12s %s" % (cmd, exempt[cmd]))
    for cmd in redundant:
        print("note: %s is both exempt and scored; drop the exemption" % cmd)
    for cmd in stale:
        print("note: %s is exempt but not a shipped rust2 command" % cmd)

    if missing:
        print("")
        print("**UNMEASURED rust2 commands (no case table, no exemption):** "
              + ", ".join(missing))
        print("Each one ships without the gate ever scoring it. Add a table, or "
              "add an exemption with a reason.", file=sys.stderr)
        return 1

    print("coverage OK: every shipped rust2 command is scored or exempt")
    return 0


if __name__ == "__main__":
    sys.exit(main())
