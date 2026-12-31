"""Audit the saved evidence and optionally replay original or minimized IDs."""
import argparse
import hashlib
import json
import re
from collections import Counter
from pathlib import Path

from cases import probes
from classify import PRODUCT, VERSION, deletions, reduce_case, verdict
from harness import GNU, UTIL
from run import compare, measure, render

HERE = Path(__file__).resolve().parent


def records(name):
    return [json.loads(line) for line in (HERE / name).read_text().splitlines()]


def audit():
    rows = records("results.jsonl")
    reduced = records("minimized.jsonl")
    index = {r["probe"]["id"]: r for r in rows + reduced}
    assert len(index) == len(rows) + len(reduced)
    assert [r["probe"] for r in rows] == list(probes())
    assert {r["witness"] for r in rows if r["diff"]} == {r["probe"]["id"] for r in reduced}
    raw = hashlib.sha256()
    for r in rows + reduced:
        p = r["probe"]
        assert r["verdict"] == verdict(r)
        assert r["diff"] == compare(r["ref"], r["wx"])
        assert ("gnu91" in r) == (p["argv"][0] in GNU)
        if "deletion_checks" in r:
            assert r["deletion_checks"] == len(list(deletions(p)))
            continue
        raw.update((render({k: v for k, v in r.items() if k not in
                            ("verdict", "group", "witness")}) + "\n").encode())
        if r["diff"]:
            m = index[r["witness"]]
            assert m["group"] == r["group"] and m["verdict"] == r["verdict"]
            assert reduce_case(p) == (m["group"], m["probe"])
    meta = json.loads((HERE / "versions.json").read_text())
    assert meta["raw_runs_sha256"] == [raw.hexdigest()] * 2

    print("applet probes match product version-suspect single-byte-diffs")
    for app in GNU + UTIL:
        subset = [r for r in rows if r["probe"]["argv"][0] == app]
        high = {r["probe"]["id"].split("-")[-1]: r for r in subset
                if re.fullmatch(r".+/byte-[0-9a-f]{2}", r["probe"]["id"])}
        assert set(high) == {f"{n:02x}" for n in range(128, 256)}
        for byte, r in high.items():
            assert bytes.fromhex(byte) in bytes.fromhex(r["probe"]["stdin"])
        totals = Counter(r["verdict"] for r in subset)
        print(app, len(subset), totals["MATCH"], totals[PRODUCT], totals[VERSION],
              sum(bool(r["diff"]) for r in high.values()))
    print("verdicts", Counter(r["verdict"] for r in rows))
    print("differences", Counter(k for r in rows for k in r["diff"]))
    print("witnesses", len(reduced), "deletions", sum(r["deletion_checks"] for r in reduced))
    return index


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, help="scratch directory for replay")
    parser.add_argument("ids", nargs="*")
    args = parser.parse_args()
    recorded = audit()
    if args.ids and not args.work:
        parser.error("replay requires --work")
    for key in args.ids:
        original = recorded[key]
        actual = measure(original["probe"], args.work.resolve())
        print(render(actual))
        assert all(original[k] == v for k, v in actual.items()), key
