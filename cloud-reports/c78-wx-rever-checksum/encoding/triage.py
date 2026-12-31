"""Index observed mismatches and replay their reduced witnesses twice.

This is a reviewed mapping for this run. Stop on unclassified differences or a
reduction that loses the original status pair or differing channels.
"""

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory

from corpus import BAD, REPLACEMENT, DIGESTS, GNU, EXTRA, Probe, battery
from run import build, compact, compare


def classify(case):
    app, label = case.app, case.label
    if app in DIGESTS + ("cksum",):
        if label in ("check-nonutf8", "check-alias", "check-alias-status"):
            # Use one valid, unterminated record. BLAKE2b can verify a one-byte digest.
            tiny = hashlib.blake2b(b"", digest_size=1).hexdigest().encode()
            if app == "cksum":
                line = b"BLAKE2b-8(\xff)=" + tiny
            else:
                value = tiny if app == "b2sum" else hashlib.new(app[:-3]).hexdigest().encode()
                line = value + b" \xff"
            files = {BAD: b""} if label == "check-nonutf8" else {BAD: b"x", REPLACEMENT: b""}
            return "P1", Probe(app, label, case.args, line, files)
        if label in ("file-backslash", "file-trailing", "collision", "emit-bs", "emit-cr",
                     "emit-lf", "emit-binary", "emit-text", "emit-tag", "untagged"):
            name = {"emit-cr": "\r", "emit-lf": "\n"}.get(label, "\\")
            # Keep a non-default record format when it is what the row exercises.
            args = ("-amd5",) if app == "cksum" else ()
            if app != "cksum" and label == "emit-tag":
                args += ("--tag",)
            if label == "emit-binary":
                args += ("-b",)
            if label == "untagged":
                args += ("--untagged",)
            key = "emit-" + name.encode().hex() + "".join(args)
            return "P2", Probe(app, key, args + (name,), files={name: b""})
    if app == "cksum":
        if label in ("check-escaped", "check-tagged-bs"):
            line = b"\\BLAKE2b-8(\\\\)=2e"
            return "P3", Probe(app, "escaped", ("-c",), line, {"\\": b""})
        if label in ("sysv-raw", "bsd-raw"):
            return "P4", Probe(app, label, ("-a" + case.args[1], "--raw"))
        if label in ("sm3-raw", "sm3-default", "sm3-base64"):
            return "P5", Probe(app, "sm3", ("-asm3",))
        if label == "check-invalid":
            return "P6", Probe(app, "empty-list", ("-c",))
        if label == "check-strict":
            return "P6", Probe(app, "warn", ("-cw",), b"?")
        if label == "check-literal":
            return "V1", None
        if label.startswith("crc32b-"):
            return "V3", None
    if app == "basenc" and label in ("missing", "missing-bs"):
        name = "\\" if label.endswith("-bs") else "x"
        return "P7", Probe(app, label, ("--base64", name))
    if case.id == "hexdump/count":
        return "P8", Probe(app, "skip", ("-s1",), b"x")
    if case.id == "b2sum/bits-520":
        return "V2", None
    if app in ("base32", "base64") and label in (
            "decode-unpadded", "decode-nonzero-bits", "decode-nul"):
        return "V4", None
    if case.id == "basenc/lower":
        return "V5", None
    raise RuntimeError(f"Unclassified difference in {case.id}")


def agrees(row, key):
    if key not in row:
        return "-"
    return "ref" if row[key] == row["ref"] else "wx" if row[key] == row["wx"] else "other"


def replay(case, host, paths):
    diff, observed = compare(case, host, *paths)
    return dict(id=case.id, args=case.args, stdin=case.stdin.hex(),
                inputs={os.fsencode(k).hex(): v.hex() for k, v in case.files.items()},
                diff=diff, **{k: compact(v, True) for k, v in observed.items()})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--refs", type=Path, required=True)
    parser.add_argument("--results", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    paths = [args.refs.resolve() / d / "usr/bin" for d in ("oracle", "old", "pinned")]
    rows = [json.loads(s) for s in args.results.read_text().splitlines()]
    cases = {c.id: c for c in battery()}
    assert list(cases) == [r["id"] for r in rows]
    tally, counts, minima = Counter(), Counter(), {}
    table = ["id\tverdict\tgroup\tdiff\tref_rc\twx_rc\told_like\tpinned_like\tminimum"]
    with TemporaryDirectory() as tmp:
        host = build(Path(tmp))
        for row in rows:
            case = cases[row["id"]]
            if not row["diff"]:
                tally[case.app, "MATCH"] += 1
                continue
            group, minimum = classify(case)
            old, pinned = agrees(row, "old"), agrees(row, "pinned")
            if minimum is None:
                verdict = "VERSION-SUSPECT"
                assert "wx" in (old, pinned), case.id
            else:
                verdict = "PRODUCT"
                assert pinned == "ref" and old != "wx", case.id
                if minimum.id not in minima:
                    minima[minimum.id] = replay(minimum, host, paths)
                witness = minima[minimum.id]
                assert witness["diff"] == row["diff"], case.id
                assert agrees(witness, "pinned") == "ref", case.id
                assert all(witness[k][0] == row[k][0] for k in ("ref", "wx")), case.id
            counts[group] += 1
            tally[case.app, verdict] += 1
            table.append("\t".join([case.id, verdict, group, ",".join(row["diff"]),
                                    str(row["ref"][0]), str(row["wx"][0]), old, pinned,
                                    minimum.id if minimum else "-"]))
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "differences.tsv").write_text("\n".join(table) + "\n")
    with (args.out / "minimal.jsonl").open("w") as f:
        for w in minima.values():
            print(json.dumps(w, separators=(",", ":")), file=f)
    print("applet total match product version-suspect")
    for app in GNU + EXTRA:
        nums = [tally[app, k] for k in ("MATCH", "PRODUCT", "VERSION-SUSPECT")]
        print(app, sum(nums), *nums)
    print("groups", sorted(counts.items()), "unique reductions", len(minima))


if __name__ == "__main__":
    main()
