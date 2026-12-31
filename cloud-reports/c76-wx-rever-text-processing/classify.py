"""Map each recorded difference to a small, independently executed witness.

These are reductions of this specific corpus, not predictions for other builds.
The full observations must repeat exactly before assigning verdicts.
"""
import argparse
import json
import re
from collections import Counter
from pathlib import Path

from cases import case, probes
from harness import GNU, UTIL
from run import compare, measure, render

PRODUCT = "PRODUCT"
VERSION = "VERSION-SUSPECT"


def verdict(row):
    if not row["diff"]:
        return "MATCH"
    if "gnu91" in row and row["ref"] != row["gnu91"]:
        assert row["wx"] == row["gnu91"]
        return VERSION
    return PRODUCT


def reduce_case(p):
    app, tag = p["id"].split("/")
    locale = p["locale"]
    binary = re.fullmatch(r"byte-([a-f0-9]{2})", tag)
    suffix = binary[1] if binary else "ff"
    high = bytes.fromhex(suffix)
    two = ["-"] if app in ("join", "comm") else []

    def mini(group, args=(), data=b"", files=None, detail="", **kw):
        name = "min-" + group + ("-" + detail if detail else "")
        return group, case(app, name, args, data, files, locale=locale, **kw)

    if tag in ("path-start", "path-drive", "path-tail"):
        # \f is the shortest drive-shaped operand. Remove all payload
        # except what is needed for a successful but visibly wrong read.
        args = (["-b1"] if app == "cut" else []) + [r"\f"] + two
        fs = {r"\f": b""}
        if tag == "path-start":
            return mini("drive-missing", args, files=fs)
        fs["F:\\"] = b"a a" if app == "tsort" else b"a"
        return mini("drive-read", args, b"a" if app == "join" else b"", fs)
    if tag.startswith("one-"):
        return mini("usage-escape", ["\\"])
    if tag in ("path-absent", "path-end-absent"):
        return mini("trailing" if app == "pr" else "quoting", ["\\"] + two)
    if tag in ("path-denied", "path-denied-control"):
        name = "f" if tag.endswith("control") else "\\"
        reason = "denied" if app in ("join", "column") else "denied-quoting"
        return mini(reason, [name] + two, files={name: b""}, modes={name: "0000"},
                    detail="plain" if name == "f" else "literal")
    if (app, tag) in {("fold", "opt-07"), ("nl", "opt-07"), ("pr", "opt-07"),
                       ("ptx", "opt-08")}:
        return mini("locale-quotes", p["argv"][-1:])
    if app == "nl":
        assert tag == "opt-02"
        return mini("regex", ["-bp."], b"\xff")
    if app == "tac":
        assert tag == "opt-07"
        return mini("regex-error", ["-rs["])
    if app == "ptx":
        if tag in ("opt-00", "opt-01"):
            return mini("traditional", ["-G"], bytes.fromhex(p["stdin"]), detail=p["stdin"])
        assert p["argv"][1] == "-G"
        target = p["argv"][-1]
        link = bool(p["links"])
        name = "s" if link else ("\\" if "\\" in target else "o")
        actual = "\\" if link else name
        kw = {"links": {"s": actual}} if link else {}
        args = ["-G", "-", name]
        kind = "link" if link else ("literal" if actual == "\\" else "plain")
        if target not in p["files"] and tag != "symlink-existing":
            return mini("create", args, detail=kind + "-" + p["umask"],
                        mask=int(p["umask"], 8), **kw)
        mode = p["modes"].get(target, "0644")
        readonly = mode == "0400"
        return mini("readonly" if readonly else "overwrite", args,
                    files={actual: b"" if readonly else b"a"}, modes={actual: mode},
                    detail=kind + "-" + mode, **kw)
    if app == "join":
        def pair(group, left, right, opts=(), detail=""):
            return mini(group, [*opts, "-", "r"], left, {"r": right}, detail=detail)

        if tag in ("check-0", "nul-lf"):
            return pair("nul-lf", b"a\n", b"a", ["-z"])
        if tag == "blank":
            return pair("blank", b"\n", b"\n")
        if tag == "pair-00":
            return pair("false-match", b"\xff", b"\x80")
        if tag == "check-1":
            return pair("order", b"z\nb\xff", b"", ["--check-order"])
        if binary:
            return pair("key", high, high, detail=suffix)
        if tag in ("opt-01", "opt-04"):
            second = tag == "opt-04"
            return pair("unpaired", b"" if second else b"\xff", b"\x80" if second else b"",
                        ["-v2" if second else "-a1"], "right" if second else "left")
        # Drop projection, separator, path and extra records. Keep a
        # matched field on the same side and a byte from the original.
        side = "right" if tag in ("pair-02", "path-both") else "left"
        raw = bytes.fromhex(p["files"]["r"] if tag == "pair-02" else p["stdin"])
        b = next((bytes([c]) for c in raw if c >= 128), b"\xff")
        left, right = b"a " + b, b"a"
        if side == "right":
            left, right = right, left
        return pair("field", left, right, detail=f"{side}-{b.hex()}-{locale}")
    if app == "tsort":
        inputs = {
            "opt-00": ("collapse", b"\x80 \xff"),
            "opt-01": ("hidden-cycle", b"\xff \xfe \xfe \xff"),
            "byte-cycle": ("hidden-cycle", b"\x80 \xff \xff \x80"),
            "byte-chain": ("false-cycle", b"\x80 b b \xff"),
            "opt-02": ("cycle-text", b"a \xff \xff a"),
            "opt-07": ("whitespace", b"a\vb"),
            "opt-08": ("whitespace", b"a\rb"),
            "opt-09": ("whitespace", "a\u00a0b".encode()),
            "crlf": ("crlf", b"k x\r"),
            "nul": ("nul", b"k \0"),
            "ff-nul": ("nul-byte", b"\xff \0"),
            "opt-10": ("self", b"\xff \xff"),
        }
        if tag in inputs:
            group, data = inputs[tag]
            return mini(group, data=data, detail=tag if group in ("hidden-cycle", "whitespace") else "")
        if binary:
            return mini("node", data=high + b" a", detail=suffix)
        data = bytes.fromhex(p["stdin"] or next(iter(p["files"].values())))
        b = next(bytes([c]) for c in data if c >= 128)
        return mini("node", data=b"k " + b, detail=f"rhs-{b.hex()}-{locale}")
    if app == "rev":
        if tag == "utf8-C":
            return mini("rev-valid", data=b"\xc3\xa9")
        raw = bytes.fromhex(p["stdin"] or next(iter(p["files"].values())))
        b = next(bytes([c]) for c in raw if c >= 128)
        return mini("rev-invalid", data=b, detail=f"{b.hex()}-{locale}")
    if app in ("col", "column"):
        if binary:
            return mini("incomplete", data=high, detail=suffix)
        if tag == "utf8-C":
            return mini("c-locale", data=b"\xc3\xa9")
        assert tag in ("nul", "ff-nul")
        return mini("nul", data=b"\0")
    raise ValueError(p["id"])


def deletions(p):
    """One byte of input at a time, then whole non-program argv elements."""
    for i in range(0, len(p["stdin"]), 2):
        yield dict(p, stdin=p["stdin"][:i] + p["stdin"][i+2:])
    for path, data in p["files"].items():
        for i in range(0, len(data), 2):
            yield dict(p, files={**p["files"], path: data[:i] + data[i+2:]})
    for i in range(1, len(p["argv"])):
        yield dict(p, argv=p["argv"][:i] + p["argv"][i+1:])


def signature(row, group):
    # For the C-locale valid UTF-8 controls, a truncated sequence would
    # change the phenomenon (it has separate single-byte probes).
    valid = None
    if group in ("rev-valid", "c-locale"):
        try:
            bytes.fromhex(row["probe"]["stdin"]).decode()
            valid = True
        except UnicodeDecodeError:
            valid = False
    # Removing the second file can expose a *different* discrepancy
    # in the missing-operand usage error instead of the open failure.
    usage = b"missing operand" in bytes.fromhex(row["ref"]["stderr"])
    return (verdict(row), row["ref"]["status"], row["wx"]["status"], row["diff"], valid, usage)


def analyze(first, repeat, work, dest):
    assert first.read_bytes() == repeat.read_bytes(), "unstable run"
    rows = [json.loads(line) for line in first.read_text().splitlines()]
    assert [r["probe"] for r in rows] == list(probes())
    witnesses = {}
    for r in rows:
        p = r["probe"]
        assert r["diff"] == compare(r["ref"], r["wx"])
        assert ("gnu91" in r) == (p["argv"][0] in GNU)
        r["verdict"] = verdict(r)
        if r["diff"]:
            group, q = reduce_case(p)
            r["group"] = group
            r["witness"] = q["id"]
            info = (q, group, r["verdict"], r["ref"]["status"], r["wx"]["status"])
            assert witnesses.setdefault(q["id"], info) == info
    reduced = []
    for q, group, label, ref_status, wx_status in witnesses.values():
        row = measure(q, work)
        assert row == measure(q, work), q
        assert (verdict(row), row["ref"]["status"], row["wx"]["status"]) == (
            label, ref_status, wx_status), q
        count = 0
        for smaller in deletions(q):
            trial = measure(smaller, work)
            assert signature(trial, group) != signature(row, group), (q, trial)
            count += 1
        reduced.append(dict(row, verdict=label, group=group, deletion_checks=count))
    dest.mkdir(exist_ok=True, parents=True)
    for name, data in [("results", rows), ("minimized", reduced)]:
        with (dest / f"{name}.jsonl").open("w") as out:
            for row in data:
                print(render(row), file=out)
        print(name, Counter(r["verdict"] for r in data))
    print("deletion checks", sum(r["deletion_checks"] for r in reduced))
    for app in GNU + UTIL:
        records = [r for r in rows if r["probe"]["argv"][0] == app]
        print(app, len(records), Counter(r.get("group", "MATCH") for r in records))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("first", "repeat", "work", "dest"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    analyze(args.first, args.repeat, args.work.resolve(), args.dest)
