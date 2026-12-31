"""Check the reviewed groups against the actual evidence. Unmapped deltas fail."""

import collections
import json
import sys

from cases import APPLETS, corpus
from run import diff


def reviewed():
    groups = {}

    def group(app, finding, witness, variants="", scope="applet"):
        for name in [witness, *variants.split()]:
            key = f"{app}.{name}"
            assert key not in groups, key
            groups[key] = (scope, finding, f"{app}.{witness}")

    masks = "000 002 022 027 077".split()
    for app in ("cp", "mv"):
        variants = "high ff nested target basename backup overwrite verbose symlink no-replace update-skip"
        variants += "".join(" mode-" + m for m in masks)
        variants += " recursive preserve" if app == "cp" else " directory"
        group(app, "source lookup", "empty", variants, "host")
        group(app, "same file", "same", scope="host")
        group(app, "directory lookup", "short-target", "two", "host")
        group(app, "update option", "parser-fail", "update", "version")
    group("cp", "missing target reason", "target-dir", scope="host")
    group("cp", "parents destination", "short-parents", "parents", "host")
    group("rm", "lookup", "file", "bytes verbose empty-dir tree link backslash space dash nested", "host")
    group("rm", "force no-op", "short-force", "force", "host")
    group("rm", "prompt", "short-ask", "ask-6e ask-79 ask-ff", "host")
    group("rm", "directory reason", "dir", scope="host")
    group("rm", "trailing slash reason", "slash", scope="host")
    group("ln", "hard link", "hard", "hard-high hard-target", "host")
    group("ln", "generated destination", "one", "in-dir", "host")
    group("ln", "replace", "short-force", "replace", "host")
    targets = "backslash end double mixed drive ff high dot".split()
    group("ln", "symbolic link", "symbolic-plain",
          "sym-dest sym-verbose " + " ".join("symbolic-" + t for t in targets), "host")
    group("ln", "symbolic destination", "short-dir", "sym-dir", "host")

    group("install", "basename", "short-base", "basename")
    group("install", "extra directory", "dir-bs", "bs-parent")
    group("install", "parent collision", "name-conflict", "create-bs")
    group("install", "preserve mtime", "short-preserve", "preserve", "host")
    group("install", "parent mode -D", "short-parent", " ".join("parents-" + m for m in masks if m != "022"))
    group("install", "parent mode -d", "d-mask-000", "d-mask-002 d-mask-027 d-mask-077")
    group("mkdir", "mode without owner write", "short-mode", "mode-00 mode-01 mode-02 mode-03")
    group("mkdir", "owner writable mode", "short-owner",
          "mode-04 mode-05 mode-06 mode-07 mode-08 mode-09 mode-10 mode-12 mode-13 mode-14 mode-15 mode-16")
    group("mkdir", "parents leaf mode", "leaf-022", "leaf-000 leaf-002 leaf-077")
    for app in ("mkdir", "rmdir"):
        group(app, "verbose C quoting", "utf8")
        group(app, "lossy name", "ff-only", "ff p-ff length-85")
        group(app, "expanded name too long", "length-86", "high p-high")
        group(app, "name collision", "pair")
    group("rmdir", "wrong parent", "p-backslash", "p-double p-mixed")
    group("rmdir", "sibling removed", "sibling-bs")
    group("touch", "create", "create-022", "create-000 create-002 create-027 create-077 backslash", "host")
    group("touch", "existing", "short-existing", "existing", "host")
    group("touch", "time update", "short-epoch", "epoch atime mtime link", "host")
    group("touch", "silent no-op", "short-fixed", "no-create", "host")
    group("touch", "reference", "short-ref", "reference", "host")
    group("touch", "local time", "short-utc", "utc", "host")
    group("touch", "missing link", "missing-link", scope="host")
    group("stat", "metadata", "short",
          "name size mode symbol type hex time links width quoted escape dir backslash link follow ff quiet-format", "host")

    for app in ("realpath", "readlink"):
        group(app, "canonical separator", "short-slash",
              "normal-backslash exist-backslash lex-backslash normal-link-bs exist-link-bs one-end"
              + (" relative" if app == "realpath" else ""))
        group(app, "canonical name", "short-ff", "normal-ff lex-ff")
        group(app, "canonical target", "short-link", "normal-link-high exist-link-high")
        group(app, "existing name", "exist-ff")
        group(app, "wrong name selected", "pair")
        group(app, "directory check", "normal-regular-slash")
        group(app, "terminal backslash", "normal-end", "exist-end")
        group(app, "doubled cwd", "normal-dangling")
        group(app, "trimmed backslash", "lex-end")
        group(app, "unresolved link", "lex-dangling", "lex-symlink lex-link-bs lex-link-high")
    for finding, witness, shapes in [
        ("stored separator", "raw-solo", "backslash double end solo mixed"),
        ("drive rewrite", "short-drive", "drive"),
        ("stored byte", "raw-ff", "high 80 ff broken"),
    ]:
        names = [f"{flag}-{shape}" for flag in ("raw", "zero", "no-lf") for shape in shapes.split()]
        group("readlink", finding, witness, " ".join(n for n in names if n != witness))
    group("readlink", "both rewrites", "multi")
    group("readlink", "operand byte", "ff-name")

    for app in ("install", "dd"):
        for tag in ("from-raw", "into-raw", "from-pair", "into-pair"):
            group(app, "filename " + tag, tag)
    for app in ("shred", "truncate"):
        group(app, "operand byte", "raw-raw")
        group(app, "wrong file changed", "raw-pair")
    group("dd", "record separator", "record-ff", "conv-ascii record-letter record-nul record-many record-80")
    group("dd", "record space", "record-space", "record-tail")
    group("dd", "file record separator", "record-out")
    return groups


def classify(rows):
    groups = reviewed()
    results = {}
    for c, row in zip(corpus(), rows, strict=True):
        assert c.id == row["id"]
        g = row["gnu"]
        w = g if row["wx"] == "gnu" else row["wx"]
        o = g if row["legacy"] == "gnu" else row["legacy"]
        assert diff(g, w) == row["diff"] and diff(g, o) == row["legacy_diff"]
        if not row["diff"]:
            results[c.id] = ("MATCH", "-", "-", "-")
            continue
        scope, finding, witness = groups.pop(c.id)
        verdict = "VERSION-SUSPECT" if scope == "version" else "PRODUCT"
        if scope == "version":
            assert row["legacy_diff"] and "--update=none-fail" in c.args
        elif row["legacy_diff"]:
            # 9.1 rejects the option. The observed failure is a source
            # lookup failure, also reproduced without --update.
            assert c.name == "update-skip" and b"cannot stat" in bytes.fromhex(w["stderr"])
        results[c.id] = (verdict, scope, finding, witness)
    assert not groups, groups
    for verdict, scope, finding, witness in results.values():
        if verdict != "MATCH":
            assert results[witness] == (verdict, scope, finding, witness)
    return results


if __name__ == "__main__":
    with open(sys.argv[1]) as f:
        rows = list(map(json.loads, f))
    results = classify(rows)
    counts = collections.Counter()
    print("id", "verdict", "scope", "finding", "witness", "differences", "9.7_vs_9.1", sep="\t")
    for r in rows:
        v, s, finding, witness = results[r["id"]]
        app = r["id"].split(".")[0]
        counts[app, v, s] += 1
        print(r["id"], v, s, finding, witness, ",".join(r["diff"]) or "-",
              ",".join(r["legacy_diff"]) or "-", sep="\t")
    for app in APPLETS:
        print(app, *(counts[app, v, s] for v, s in [
            ("MATCH", "-"), ("PRODUCT", "applet"), ("PRODUCT", "host"), ("VERSION-SUSPECT", "version")
        ]), file=sys.stderr)
