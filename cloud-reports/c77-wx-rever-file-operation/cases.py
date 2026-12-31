"""Named fixtures. Use bytes for file data, link text, stdin or non-UTF-8 argv."""

import os
from dataclasses import dataclass

from driver import APPLETS

HIGH = bytes(range(128, 256))
MIX = b"\x00A" + HIGH + b"\tZ\r\n\x00"
SLASH = r"a\b"
MASKS = (0o000, 0o002, 0o022, 0o027, 0o077)


def file(name="a", data=b"", mode=0o644):
    return os.fsdecode(name), "f", mode, data


def directory(name="d", mode=0o755):
    return os.fsdecode(name), "d", mode, b""


def link(target="a", name="l"):
    return os.fsdecode(name), "l", 0o777, os.fsencode(target)


@dataclass(frozen=True)
class Case:
    app: str
    name: str
    args: tuple
    nodes: tuple
    stdin: bytes
    mask: int
    times: bool

    @property
    def id(self):
        return self.app + "." + self.name


def corpus():
    cases = []

    def add(app, tag, args, *nodes, stdin=b"", mask=0o022, times=False):
        assert app in APPLETS
        cases.append(Case(app, tag, tuple(map(os.fsdecode, args)), nodes, stdin, mask, times))

    # Parser and missing-operand controls. dd with no arguments reads stdin.
    for app in APPLETS:
        if app != "dd":
            add(app, "bare", [])
    a = file()
    d = directory()
    data = file("a", MIX)
    for app in ("cp", "mv", "install"):
        add(app, "one", ["a"], a)
        add(app, "missing", ["x", "b"])
        add(app, "empty", ["a", "b"], a)
        add(app, "high", ["a", "b"], data)
        add(app, "ff", ["a", "b"], file("a", b"\xff"))
        add(app, "nested", ["a", "d"], data, d)
        add(app, "target", ["a", SLASH], data)
        add(app, "basename", [SLASH, "d"], file(SLASH, MIX), d)
        add(app, "backup", ["-b", "-S", r"\old", "a", "b"], data, file("b", b"old"))
        add(app, "overwrite", ["a", "b"], data, file("b", b"x", 0o600))
        add(app, "same", ["a", "a"], a)
        add(app, "verbose", ["-v", "a", "b"], a)
        add(app, "two", ["-t", "d", "a", "b"], data, file("b", b"\xfe"), d)
        for mask in MASKS:
            add(app, f"mode-{mask:03o}", ["a", "b"], file("a", HIGH, 0o751), mask=mask)
    for app in ("cp", "mv"):
        add(app, "symlink", ["l", "b"], file(SLASH, MIX), link(SLASH))
        add(app, "no-replace", ["-n", "a", "b"], data, file("b"))
        add(app, "update", ["--update=none-fail", "a", "b"], data, file("b"))
        add(app, "update-skip", ["--update=none", "a", "b"], data, file("b"))
        add(app, "target-dir", ["-t", "x", "a"], a)
    add("cp", "recursive", ["-R", "d", "b"], d, file("d/a", HIGH))
    add("cp", "preserve", ["-p", "a", "b"], file("a", HIGH, 0o600), times=True)
    add("cp", "parents", ["--parents", SLASH, "d"], file(SLASH, HIGH), d)
    add("mv", "directory", ["d", "b"], d, file("d/a", HIGH))

    for tag, opts, name, nodes in [
        ("file", [], "a", [a]), ("bytes", [], "a", [data]),
        ("verbose", ["-v"], "a", [data]), ("force", ["-f"], "a", [data]),
        ("missing", [], "x", []), ("force-missing", ["-f"], "x", []),
        ("dir", [], "d", [d]), ("empty-dir", ["-d"], "d", [d]),
        ("tree", ["-r"], "d", [d, file("d/a", HIGH)]),
        ("link", [], "l", [link(SLASH)]), ("backslash", [], SLASH, [file(SLASH, HIGH)]),
        ("space", [], "a b", [file("a b")]), ("dash", ["--"], "-a", [file("-a")]),
        ("slash", [], "a/", [a]), ("nested", [], "d/a", [d, file("d/a")]),
    ]:
        add("rm", tag, opts + [name], *nodes)
    for reply in (b"n\n", b"y\n", b"\xff\n"):
        add("rm", "ask-" + reply[:1].hex(), ["-i", "a"], data, stdin=reply)

    add("ln", "missing", ["x", "b"])
    add("ln", "hard", ["a", "b"], a)
    add("ln", "dir", ["d", "b"], d)
    add("ln", "hard-high", ["a", "b"], data)
    add("ln", "hard-target", ["a", SLASH], data)
    add("ln", "one", ["a"], a)
    add("ln", "collision", ["a", "b"], a, file("b"))
    add("ln", "replace", ["-f", "a", "b"], data, file("b"))
    add("ln", "in-dir", ["a", "d"], data, d)
    for tag, target in [("plain", "a"), ("backslash", SLASH), ("end", "a\\"),
                        ("double", r"a\\b"), ("mixed", r"d/a\b"), ("drive", r"C:\f"),
                        ("ff", b"\xff"), ("high", HIGH), ("dot", "../a")]:
        add("ln", "symbolic-" + tag, ["-s", target, "l"])
    add("ln", "sym-verbose", ["-sv", SLASH, "l"])
    add("ln", "sym-dest", ["-s", "a", SLASH])
    add("ln", "sym-dir", ["-s", SLASH, "d"], d)

    modes = ("000", "400", "444", "500", "600", "640", "644", "664", "700",
             "710", "750", "755", "770", "777", "1755", "2750", "u=rwx,g=r,o=", "a=rx")
    for i, mode in enumerate(modes):
        for app, args, nodes in [
            ("install", ["a", "b"], [data]), ("install", ["-d", "b"], []),
            ("mkdir", ["b"], []),
        ]:
            kind = "dir" if "-d" in args else "mode"
            add(app, f"{kind}-{i:02}", ["-m", mode] + args, *nodes)
    for mask in MASKS:
        tag = f"{mask:03o}"
        add("install", "parents-" + tag, ["-D", "a", "d/b"], data, mask=mask)
        add("install", "d-mask-" + tag, ["-d", "d/e"], mask=mask)
        add("mkdir", "default-" + tag, ["d"], mask=mask)
        add("mkdir", "parents-" + tag, ["-p", "d/e"], mask=mask)
        add("mkdir", "leaf-" + tag, ["-p", "-m", "750", "d/e"], mask=mask)
        add("touch", "create-" + tag, ["a"], mask=mask)
        add("truncate", "create-" + tag, ["-s", "2", "a"], mask=mask)
        add("dd", "create-" + tag, ["of=a", "status=none"], stdin=HIGH, mask=mask)
    add("install", "dir-bs", ["-d", SLASH])
    add("install", "create-bs", ["-D", "a", SLASH + "/b"], data)
    add("install", "compare", ["-C", "a", "b"], data, file("b", MIX, 0o755))
    add("install", "preserve", ["-p", "a", "b"], data, times=True)
    add("install", "invalid", ["-m", "888", "a", "b"], data)
    for tag, name in [("plain", "x"), ("space", "a b"), ("double", r"a\\b"),
                      ("backslash", SLASH), ("end", "a\\"), ("mixed", r"d/a\b"),
                      ("utf8", "é"), ("ff", b"\xff"), ("high", HIGH)]:
        nodes = [d] if tag == "mixed" else []
        add("mkdir", tag, ["-v", name], *nodes)
        add("mkdir", "p-" + tag, ["-p", name], *nodes)
        add("rmdir", tag, ["-v", name], *nodes, directory(name))
        add("rmdir", "p-" + tag, ["-p", name], *nodes, directory(name))
    add("mkdir", "invalid", ["-m", "888", "x"])
    add("mkdir", "exists", ["d"], d)
    add("mkdir", "p-exists", ["-p", "d"], d)
    add("mkdir", "through-file", ["-p", "a/x"], a)
    add("mkdir", "multi", ["a", "b"], a)
    add("rmdir", "plain-dir", ["d"], d)
    add("rmdir", "missing", ["x"])
    add("rmdir", "through-file", ["a/x"], a)
    add("rmdir", "file", ["a"], data)
    add("rmdir", "link", ["l"], d, link("d"))
    add("rmdir", "nonempty", ["d"], d, file("d/a", HIGH))
    add("rmdir", "ignore", ["--ignore-fail-on-non-empty", "d"], d, file("d/a", HIGH))
    add("rmdir", "parents", ["-pv", "d/e"], d, directory("d/e"))
    add("rmdir", "sibling", ["-p", "d/e"], d, directory("d/e"), file("d/f", HIGH))

    add("touch", "backslash", [SLASH])
    add("touch", "existing", ["a"], data)
    add("touch", "missing", ["-c", "a"])
    add("touch", "missing-link", ["-h", "l"])
    add("touch", "bad", ["-t", "bogus", "a"])
    add("touch", "reference", ["-r", "a", "b"], data, times=True)
    add("touch", "link", ["-h", "-d", "@1", "l"], link(SLASH), times=True)
    for tag, opts in [("epoch", ["-d", "@1"]), ("utc", ["-t", "202010101010.10"]),
                      ("atime", ["-a", "-d", "@1"]), ("mtime", ["-m", "-d", "@1"]),
                      ("no-create", ["-c", "-d", "@1"])]:
        add("touch", tag, opts + ["a"], data, times=True)

    for tag, fmt in [("name", "%n"), ("size", "%s"), ("mode", "%a"), ("symbol", "%A"),
                     ("type", "%F"), ("hex", "%f"), ("time", "%Y"), ("links", "%h"),
                     ("width", "%04a"), ("quoted", "%N")]:
        add("stat", tag, ["-c", fmt, "a"], data)
    add("stat", "escape", ["--printf", r"\x80\xff\000%n", "a"], a)
    add("stat", "missing", ["-c", "%s", "x"])
    add("stat", "dir", ["-c", "%a", "d"], d)
    add("stat", "backslash", ["-c", "%n", SLASH], file(SLASH, HIGH))
    add("stat", "link", ["-c", "%N", "l"], link(SLASH))
    add("stat", "follow", ["-Lc", "%s", "l"], link(SLASH), file(SLASH, HIGH))
    add("stat", "ff", ["-c", "%n", b"\xff"], file(b"\xff"))
    add("stat", "quiet-format", ["--printf=", "a"], a)

    for tag, target in [("plain", "a"), ("nested", "d/a"), ("dot", "./a"),
                        ("space", "a b"), ("utf8", "é"), ("backslash", SLASH),
                        ("double", r"a\\b"), ("end", "a\\"), ("solo", "\\"),
                        ("drive", r"C:\x"), ("mixed", r"d/a\b"), ("high", HIGH),
                        ("80", b"\x80"), ("ff", b"\xff"), ("broken", b"A\xc2\n")]:
        for label, flags in [("raw", []), ("zero", ["-z"]), ("no-lf", ["-n"])]:
            add("readlink", label + "-" + tag, flags + ["l"], link(target))
    add("readlink", "multi", ["-z", "l", "k"], link(SLASH), link(b"\xff", "k"))
    add("readlink", "regular", ["a"], data)
    add("readlink", "missing", ["-v", "x"])
    add("readlink", "ff-name", [b"\xff"], link("a", b"\xff"))
    for app, default in [("realpath", []), ("readlink", ["-f"])]:
        for label, flags in [("normal", default), ("exist", ["-e"]), ("lex", ["-m"])]:
            for tag, name, nodes in [
                ("plain", "a", [data]), ("dir", "d", [d]), ("missing", "x", []),
                ("parent", "x/y", []), ("regular-slash", "a/", [a]),
                ("dot", "d/../a", [d, a]), ("backslash", SLASH, [file(SLASH)]),
                ("end", "a\\", [file("a\\")]), ("ff", b"\xff", [file(b"\xff")]),
                ("symlink", "l", [a, link()]), ("dangling", "l", [link()]),
                ("link-bs", "l", [file(SLASH), link(SLASH)]),
                ("link-high", "l", [file(HIGH), link(HIGH)]),
            ]:
                add(app, label + "-" + tag, flags + [name], *nodes)
    add("realpath", "relative", ["--relative-to=.", SLASH], file(SLASH))
    add("realpath", "rel-dir", ["--relative-to=d", "a"], d, a)
    add("realpath", "strip", ["-s", "l"], link(SLASH))
    add("realpath", "quiet", ["-eq", "x"])
    add("realpath", "multi", ["-z", "a", "b"], a, file("b"))
    add("realpath", "empty", [""])

    # All shred runs are deterministic on disposable regular files.
    for size in (0, 1, 2, 7, 16, 127, 128, 129, 255, 511, 512, 513):
        payload = (HIGH * 5)[:size]
        for tag, opts in [("zero", ["-z", "-x"]), ("keep", ["-x"]), ("remove", ["-u"])]:
            add("shred", f"{tag}-{size}", ["-n", "0"] + opts + ["a"], file("a", payload))
    add("shred", "target", ["-n0", "-zx", SLASH], file(SLASH, HIGH))
    add("shred", "missing", ["-n0", "x"])
    add("shred", "prefix", ["-n0", "-zx", "-s", "1", "a"], data)
    add("shred", "link", ["-n0", "-zx", "l"], link(SLASH), file(SLASH, HIGH))

    for size in ("0", "1", "2", "127", "128", "129", "135", "256", "-1", "-128",
                 "-200", "+1", "+16", "<64", ">64", "<256", ">256", "/10", "%10", "1b"):
        add("truncate", "size-" + size, ["-s", size, "a"], file("a", HIGH))
    add("truncate", "target", ["-s", "1", SLASH])
    add("truncate", "target-existing", ["-s", "1", SLASH], file(SLASH, HIGH))
    add("truncate", "link", ["-s", "2", "l"], file(SLASH, HIGH), link(SLASH))
    add("truncate", "reference", ["-r", "a", "b"], data)
    add("truncate", "no-create", ["-c", "-s", "3", "x"])
    add("truncate", "ff", ["-s", "2", "a"], file("a", b"\xff"))
    add("truncate", "both", ["-s", "1", "a", "b"], data)
    add("truncate", "missing", ["-r", "x", "b"])

    def dd(tag, args, *nodes, stdin=MIX):
        add("dd", tag, args + ["status=none"], *nodes, stdin=stdin)

    for label, blob in [("80", b"\x80"), ("ff", b"\xff"), ("high", HIGH),
                        ("all", bytes(range(256))), ("mixed", MIX), ("empty", b"")]:
        dd("stdin-" + label, [], stdin=blob)
        dd("file-" + label, ["if=a"], file("a", blob), stdin=b"")
        dd("output-" + label, ["of=b"], stdin=blob)
    for n in (1, 2, 3, 7, 16, 31, 63, 64, 127, 128, 129, 512):
        dd(f"block-{n}", [f"bs={n}"])
        dd(f"skip-{n}", [f"bs={n}", "skip=1", "count=1"], stdin=HIGH)
        dd(f"pad-{n}", [f"ibs={n}", "obs=5", "conv=sync"])
        dd(f"seek-{n}", ["of=b", "bs=1", f"seek={n}", "count=3"], stdin=HIGH)
    for conv in ("lcase", "ucase", "swab", "ascii", "ebcdic", "ibm", "sparse",
                 "noerror", "sync", "block", "unblock", "swab,ucase"):
        dd("conv-" + conv, ["conv=" + conv, "cbs=7", "bs=9"])
    dd("target", ["of=" + SLASH], stdin=HIGH)
    dd("if-bs", ["if=" + SLASH], file(SLASH, HIGH), stdin=b"")
    dd("link", ["of=l"], file(SLASH), link(SLASH))
    dd("both", ["if=a", "of=b", "bs=3"], data, stdin=b"")
    dd("notrunc", ["of=b", "conv=notrunc"], file("b", HIGH), stdin=b"\xff")
    dd("append", ["of=b", "oflag=append", "conv=notrunc"], file("b", HIGH), stdin=b"\xff")
    dd("missing", ["if=x"], stdin=b"")
    dd("zero-count", ["of=b", "count=0"])
    dd("fullblock", ["bs=7", "iflag=fullblock"])
    dd("count-bytes", ["bs=3", "count=7", "iflag=count_bytes"])
    add("dd", "records", ["status=noxfer", "bs=3"], stdin=HIGH)

    assert len(set(c.id for c in cases)) == len(cases)
    assert len(set((c.app, c.args, c.nodes, c.stdin, c.mask, c.times) for c in cases)) == len(cases)
    return cases
