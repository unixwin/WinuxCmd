"""Verify recorded deltas, map each to a reduction, and print report counts."""
import argparse
import json
from collections import Counter
from pathlib import Path

from cases import cases
from driver import APPLETS
from minima import groups, minima

HERE = Path(__file__).resolve().parent


def read(name, inputs):
    rows = [json.loads(line) for line in (HERE / name).read_text().splitlines()]
    assert [r["id"] for r in rows] == [c.id for c in inputs]
    assert len({r["id"] for r in rows}) == len(rows)
    for r in rows:
        ref = r["system"]
        wx = r.get("wx", ref)
        assert r["diff"] == [k for k in ref if ref[k] != wx[k]]
        assert ("wx" in r) == bool(r["diff"])
        if "gnu91" in r:
            assert r["gnu91"] != ref and not r["id"].startswith("namei.")
    return {r["id"]: r for r in rows}


def label(row):
    if not row["diff"]:
        return "MATCH"
    if row["wx"] == row.get("gnu91"):
        return "VERSION-SUSPECT"
    # Manually reviewed, including pathchk's different wording in 9.1 and
    # the util-linux reference. Each PRODUCT must have a matching reduction.
    return "PRODUCT"


def ledger(full, reduced):
    header = "probe\tverdict\twitness\tdiff\tsystem_rc\twx_rc\tgnu91_vs_system"
    lines = [header]
    seen = set()
    for c, ids in groups():
        witness = reduced[c.id]
        assert witness["diff"] and ids
        for key in ids:
            row = full[key]
            assert key not in seen and key.split(".")[0] == c.app
            seen.add(key)
            assert row["diff"] == witness["diff"], key
            assert label(row) == label(witness), key
            for ref in ("system", "wx"):
                assert row[ref]["rc"] == witness[ref]["rc"], key
            earlier = "n/a" if c.app == "namei" else "different" if "gnu91" in row else "same"
            lines.append("\t".join([key, label(row), c.id, ",".join(row["diff"]),
                                    str(row["system"]["rc"]), str(row["wx"]["rc"]), earlier]))
    assert seen == {key for key, r in full.items() if r["diff"]}
    return "\n".join(lines) + "\n"


def counts(rows):
    totals = Counter(label(r) for r in rows)
    return [len(rows), totals["MATCH"], totals["PRODUCT"], totals["VERSION-SUSPECT"]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="regenerate verdicts.tsv")
    args = parser.parse_args()
    inputs = cases()
    full = read("results.jsonl", inputs)
    reduced = read("minima.jsonl", minima())
    table = ledger(full, reduced)
    path = HERE / "verdicts.tsv"
    if args.write:
        path.write_text(table)
    assert path.read_text() == table
    print("applet / total / match / product / version-suspect")
    for app in APPLETS:
        print(app, *counts([full[c.id] for c in inputs if c.app == app]))
    print("corpus", *counts(full.values()))
    print("reductions", *counts(reduced.values()))
    print("different fields", Counter(k for r in full.values() for k in r["diff"]))
    print("GNU 9.1 vs 9.7", [r["id"] for r in full.values() if "gnu91" in r])
    for app in ("head", "tail", "uniq", "sort"):
        ids = {f"{app}.byte{b:02x}" for b in range(128, 256)}
        print(app, "isolated bytes", *counts([full[key] for key in ids]))
    for group in ("new-", "old-", "mask", "symlink", "readonly", "existing"):
        rows = [full[c.id] for c in inputs if c.id.split(".")[1].startswith(group)]
        print(group, *counts(rows))
    for c in inputs:
        if c.app == "sort":
            assert any(a.startswith(("-s", "-k", "--stable")) for a in c.args if isinstance(a, str))
        if c.app in ("uniq", "sort") and c.id.split(".")[1].startswith(("new-", "old-", "mask")):
            r = full[c.id]
            assert {k: v[:2] for k, v in r["system"]["files"].items()} == {
                k: v[:2] for k, v in r.get("wx", r["system"])["files"].items()
            }


if __name__ == "__main__":
    main()
