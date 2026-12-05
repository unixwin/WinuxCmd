#!/usr/bin/env python3
"""Shadow-stderr report: what a stderr-gating rule would cost (#1488 gate).

Reads the artifacts `gate/run-gate.sh` writes (a `<shard>/ledger.tsv` plus
`<shard>/shadow-stderr.tsv`) and prints, per shard and per command, how many
rows differ on stderr, split into three buckets:

  quote   ASCII ' vs GNU's U+2018/U+2019 — same words, different glyph
  empty   an empty operand quoted '' on one side, bare on the other
  content a real wording/format difference

Nothing here gates. The shadow comparison itself never changes a verdict; this
script only reads its output.

Usage:
  python3 gate/shadow-report.py [--appendix] [<shard> ...]

Shards default to engines-text, text-lines, text-fields (the ones the
2026-12-05 measurement ran). Artifacts are read from
`rust2/target/gate-<shard>/`; override the root with GATE_TARGET.
"""
import os
import sys
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))
TARGET = os.environ.get("GATE_TARGET",
                        os.path.join(os.path.dirname(HERE), "target"))
CURLY = "\u2018\u2019\u201c\u201d\u0060\u00b4"
DEFAULT_SHARDS = ["engines-text", "text-lines", "text-fields"]


def read(path):
    with open(path, "rb") as fh:
        return fh.read()


def de_curly(b):
    s = b.decode("utf-8", "replace")
    for ch in CURLY:
        s = s.replace(ch, "'")
    return s


def de_quote_all(s):
    for ch in "'\"":
        s = s.replace(ch, "")
    return s


def bucket(rb, gb):
    if de_curly(rb) == de_curly(gb):
        return "quote"
    if de_quote_all(de_curly(rb)) == de_quote_all(de_curly(gb)):
        return "empty"
    return "content"


def esc(b, cap=80):
    s = b.decode("utf-8", "replace").replace("\r", "\\r").replace("\n", "\\n")
    return s[:cap].replace("|", "\\|")


def load(shard):
    art = os.path.join(TARGET, "gate-" + shard)
    led = os.path.join(art, "ledger.tsv")
    if not os.path.isfile(led):
        return art, []
    shadow = {}
    tsv = os.path.join(art, "shadow-stderr.tsv")
    if os.path.isfile(tsv):
        for line in open(tsv, "r", encoding="utf-8"):
            if line.startswith("#") or not line.strip():
                continue
            f = line.rstrip("\n").split("\t")
            if len(f) >= 9:
                shadow[f[1]] = f
    rows = []
    for line in open(led, "r", encoding="utf-8"):
        f = line.rstrip("\n").split("|")
        if len(f) < 3:
            continue
        rp = os.path.join(art, "scratch", f[1] + ".rust", ".err")
        gp = os.path.join(art, "gnu", f[1], ".err")
        rb = read(rp) if os.path.isfile(rp) else b""
        gb = read(gp) if os.path.isfile(gp) else b""
        rows.append({
            "cmd": f[0], "id": f[1], "mode": f[2],
            "rb": rb, "gb": gb,
            "has_err": bool(rb.strip() or gb.strip()),
            "shadow": shadow.get(f[1]),
        })
    return art, rows


def main(argv):
    want_appendix = "--appendix" in argv
    shards = [a for a in argv[1:] if not a.startswith("-")] or DEFAULT_SHARDS

    per = {}
    tot = Counter()
    print("| shard | rows | rows w/ stderr | differing |")
    print("|---|---|---|---|")
    loaded = []
    for shard in shards:
        art, rows = load(shard)
        loaded.append((shard, art, rows))
        n = len(rows)
        e = sum(1 for r in rows if r["has_err"])
        d = sum(1 for r in rows if r["shadow"])
        print("| %s | %d | %d | **%d** |" % (shard, n, e, d))
        tot["rows"] += n
        tot["err"] += e
        tot["diff"] += d
        for r in rows:
            c = per.setdefault(r["cmd"], Counter())
            c["rows"] += 1
            if r["has_err"]:
                c["err"] += 1
            if r["shadow"]:
                c["diff"] += 1
                c[bucket(r["rb"], r["gb"])] += 1
    print("| **total** | **%d** | **%d** | **%d** |"
          % (tot["rows"], tot["err"], tot["diff"]))
    if tot["rows"]:
        print("\n%.1f%% of rows, %.1f%% of stderr-bearing rows"
              % (100.0 * tot["diff"] / tot["rows"],
                 100.0 * tot["diff"] / max(1, tot["err"])))

    print("\n| command | rows | rows w/ stderr | differing |"
          " quote-glyph | empty-quote | content |")
    print("|---|---|---|---|---|---|---|")
    cats = Counter()
    for cmd in sorted(per, key=lambda c: (-per[c]["diff"], c)):
        c = per[cmd]
        if c["diff"] == 0:
            continue
        print("| %s | %d | %d | %d | %d | %d | %d |"
              % (cmd, c["rows"], c["err"], c["diff"], c["quote"], c["empty"],
                 c["content"]))
        for k in ("diff", "quote", "empty", "content"):
            cats[k] += c[k]
    print("| **total** | **%d** | **%d** | **%d** | **%d** | **%d** | **%d** |"
          % (tot["rows"], tot["err"], cats["diff"], cats["quote"],
             cats["empty"], cats["content"]))

    zero = [c for c in per if per[c]["diff"] == 0]
    if zero:
        print("\nzero-diff commands: " + "; ".join(
            "%s (%d rows, %d with stderr)"
            % (c, per[c]["rows"], per[c]["err"])
            for c in sorted(zero, key=lambda c: -per[c]["rows"])))

    content = [(r, shard) for shard, _, rows in loaded for r in rows
               if r["shadow"] and bucket(r["rb"], r["gb"]) == "content"]
    if content:
        print("\n=== bucket C: real content deltas ===")
        for r, shard in content:
            print("%s/%s [%s %s]" % (r["cmd"], r["id"], r["mode"],
                                     r["shadow"][3]))
            print("   R: %s" % esc(r["rb"], 200))
            print("   G: %s" % esc(r["gb"], 200))

    if want_appendix:
        print("\n| shard | command | case | mode | class | off |"
              " rust (<=80B) | gnu (<=80B) |")
        print("|---|---|---|---|---|---|---|---|")
        for shard, _, rows in loaded:
            for r in rows:
                if not r["shadow"]:
                    continue
                print("| %s | %s | %s | %s | %s | %s | `%s` | `%s` |"
                      % (shard, r["cmd"], r["id"], r["mode"],
                         bucket(r["rb"], r["gb"]), r["shadow"][6],
                         esc(r["rb"]), esc(r["gb"])))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
